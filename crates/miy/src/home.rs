//! The portal home's summary cards (M5, docs/CORE-PERMISSIONS.md "플랫폼 → 앱
//! 호출"). For each app the person may use in this portal's environment that
//! declares `platformEndpoints.homeCard`, a read-only platform → app call. An
//! app that does not answer only marks its own card unavailable.
use crate::{
    State,
    api_contract::{HomeCard, HomeCardItem, HomeCardPage, RecentWorkItem, RecentWorkPage},
    auth::Principal,
    http::{ApiError, ApiResult},
    platform_calls::{self, Endpoint, Failure},
    policy,
};
use axum::{Json, extract::State as S};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::Row;
use uuid::Uuid;

/// Cards one home page waits for.
const MAX_CARDS: usize = 12;
const MAX_ITEMS: usize = 5;

pub(crate) fn text(value: &Value, max: usize) -> Option<String> {
    let value = value.as_str()?.trim();
    (!value.is_empty() && !value.chars().any(char::is_control))
        .then(|| value.chars().take(max).collect())
}

pub(crate) fn app_path(value: &Value) -> Option<String> {
    let path = value.as_str()?;
    (path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= 1024
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && url::Url::parse(&format!("https://miy.invalid/app{path}"))
            .is_ok_and(|url| url.path().starts_with("/app/")))
    .then(|| path.to_owned())
}

/// Keep only what the card contract allows; the portal renders text only.
fn card(value: &Value) -> (Option<String>, Option<u32>, Vec<HomeCardItem>) {
    let items = value["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    Some(HomeCardItem {
                        title: text(&item["title"], 120)?,
                        subtitle: text(&item["subtitle"], 160),
                        path: app_path(&item["path"]),
                        at: item["at"]
                            .as_str()
                            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                            .map(|at| at.with_timezone(&Utc)),
                    })
                })
                .take(MAX_ITEMS)
                .collect()
        })
        .unwrap_or_default();
    let count = value["count"]
        .as_u64()
        .and_then(|count| u32::try_from(count).ok());
    (text(&value["title"], 80), count, items)
}

pub async fn cards(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
) -> ApiResult<Json<HomeCardPage>> {
    crate::delegations::unrestricted(&p)?;
    let env = p
        .browser_purpose
        .and_then(|purpose| purpose.environment())
        .ok_or_else(ApiError::forbidden)?;
    let rows = sqlx::query(&format!(
        "SELECT i.id,i.app_id,a.name FROM installations i JOIN releases r ON r.id=i.release_id \
         JOIN apps a ON a.id=i.app_id \
         WHERE i.environment=$2 AND i.runtime_status<>'removed' \
         AND jsonb_typeof(r.manifest->'platformEndpoints'->'homeCard')='string' \
         AND {} ORDER BY a.name,i.app_id LIMIT $3",
        policy::may_use_sql("$1", "i.app_id", "i.environment")
    ))
    .bind(&p.id)
    .bind(env)
    .bind(MAX_CARDS as i64)
    .fetch_all(&s.pool)
    .await?;
    // The person's display settings, so an app can say "today" in their zone.
    let (time_zone, locale): (String, String) = sqlx::query_as(
        "SELECT COALESCE((SELECT time_zone FROM user_preferences WHERE user_id=$1),'Asia/Seoul'),\
         COALESCE((SELECT locale FROM user_preferences WHERE user_id=$1),'ko-KR')",
    )
    .bind(&p.id)
    .fetch_one(&s.pool)
    .await?;
    let body = serde_json::json!({ "timeZone": time_zone, "locale": locale });
    let answers = futures_util::future::join_all(rows.iter().map(|row| {
        let id: Uuid = row.get("id");
        let (s, p, body) = (&s, &p, &body);
        async move { platform_calls::call(s, p, id, Endpoint::HomeCard, body).await }
    }))
    .await;
    let cards = rows
        .iter()
        .zip(answers)
        .filter_map(|(row, answer)| {
            let base = |status: &str, title, count, items| HomeCard {
                installation_id: row.get("id"),
                app_id: row.get("app_id"),
                app_name: row.get("name"),
                status: status.to_owned(),
                title,
                count,
                items,
            };
            match answer {
                Ok(value) if value["items"].is_array() => {
                    let (title, count, items) = card(&value);
                    Some(base("ok", title, count, items))
                }
                // Lost access between the list and the call: no card at all.
                Err(Failure::Denied | Failure::NotDeclared) => None,
                Ok(_) | Err(Failure::Unavailable) => {
                    Some(base("unavailable", None, None, Vec::new()))
                }
            }
        })
        .collect();
    Ok(Json(HomeCardPage { cards }))
}

/// Recents are independent of the summary-card catalog limit. Only the two
/// verified official providers return item-level visit history.
pub async fn recent(
    S(s): S<State>,
    axum::Extension(p): axum::Extension<Principal>,
) -> ApiResult<Json<RecentWorkPage>> {
    crate::delegations::unrestricted(&p)?;
    let env = p
        .browser_purpose
        .and_then(|purpose| purpose.environment())
        .ok_or_else(ApiError::forbidden)?;
    let allowed = policy::may_use_sql("$1", "i.app_id", "i.environment");
    let recent = policy::may_open_sql(&p, env);
    let apps: Vec<Uuid> = sqlx::query_scalar(&format!(
        "SELECT i.id FROM recent_app_opens v JOIN installations i ON i.id=v.installation_id
        WHERE v.user_id=$1 AND i.environment=$2 AND i.runtime_status<>'removed' AND {recent}
        ORDER BY v.opened_at DESC,i.id LIMIT 6"
    ))
    .bind(&p.id)
    .bind(env)
    .fetch_all(&s.pool)
    .await?;
    let providers: Vec<(Uuid,String)> = sqlx::query_as(&format!("SELECT i.id,i.app_id FROM installations i
        JOIN official_apps o ON o.app_id=i.app_id JOIN releases r ON r.id=i.release_id
        WHERE r.official_version=r.version AND i.environment=$2 AND i.app_id IN ('docs','pms') AND i.runtime_status='running' AND {allowed}
        ORDER BY i.id")).bind(&p.id).bind(env).fetch_all(&s.pool).await?;
    let body = serde_json::json!({"recentWork":true});
    let answers = futures_util::future::join_all(
        providers
            .iter()
            .map(|(id, _)| platform_calls::call(&s, &p, *id, Endpoint::HomeCard, &body)),
    )
    .await;
    let responses: Vec<_> = providers
        .into_iter()
        .zip(answers)
        .filter_map(|((id, app), answer)| Some((id, app, answer.ok()?)))
        .collect();
    // The docs card is its visit history; PMS answers with a separate list.
    let covered_home_cards = responses
        .iter()
        .filter(|(_, app, _)| app == "docs")
        .map(|(id, _, _)| *id)
        .collect();
    Ok(Json(RecentWorkPage {
        apps,
        items: recent_items(responses),
        covered_home_cards,
    }))
}

fn recent_items(responses: impl IntoIterator<Item = (Uuid, String, Value)>) -> Vec<RecentWorkItem> {
    let mut items = Vec::new();
    for (id, app, value) in responses {
        // Older PMS releases return due tasks and have no visit-history field.
        let entries = if app == "docs" {
            &value["items"]
        } else {
            &value["recentWork"]
        };
        for entry in entries.as_array().into_iter().flatten().take(6) {
            if let (Some(title), Some(path), Some(at)) = (
                text(&entry["title"], 120),
                app_path(&entry["path"]),
                entry["at"]
                    .as_str()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok()),
            ) {
                items.push(RecentWorkItem {
                    at: at.with_timezone(&Utc),
                    installation_id: id,
                    title,
                    path,
                });
            }
        }
    }
    items.sort_by(|a, b| {
        b.at.cmp(&a.at)
            .then(a.installation_id.cmp(&b.installation_id))
            .then(a.path.cmp(&b.path))
    });
    items.truncate(6);
    items
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn recent_visits_merge_across_apps_and_preserve_page_and_task_links() {
        let docs = uuid::Uuid::from_u128(1);
        let pms = uuid::Uuid::from_u128(2);
        let visit = |path: &str, day: u8| {
            json!({
                "title": path, "path": path, "at": format!("2026-12-{day:02}T10:00:00Z")
            })
        };
        let entries = super::recent_items([
            (
                docs,
                "docs".into(),
                json!({"items": [
                    visit("/docs/d?page=p", 7), visit("https://outside.example/", 9),
                    visit("/d2", 5), visit("/d3", 4), visit("/d4", 3)
                ]}),
            ),
            (
                pms,
                "pms".into(),
                json!({"recentWork": [
                    visit("/tasks/t", 8), visit("/spaces/s", 6), visit("/old", 1)
                ]}),
            ),
            (pms, "pms".into(), json!({"items": [visit("/assigned", 9)]})),
        ]);
        let paths: Vec<_> = entries
            .iter()
            .map(|entry| (entry.installation_id, entry.path.as_str()))
            .collect();
        assert_eq!(
            paths,
            [
                (pms, "/tasks/t"),
                (docs, "/docs/d?page=p"),
                (pms, "/spaces/s"),
                (docs, "/d2"),
                (docs, "/d3"),
                (docs, "/d4"),
            ]
        );
    }

    #[test]
    fn cards_keep_only_bounded_text_and_app_paths() {
        let (title, count, items) = super::card(&json!({
            "title": "오늘 일정", "count": 3,
            "items": [
                {"title": "주간 회의", "subtitle": "10:00", "path": "/events/1", "at": "2026-11-22T01:00:00Z"},
                {"title": "", "path": "/x"},
                {"title": "외부 링크", "path": "https://evil.example"},
                {"title": "a"}, {"title": "b"}, {"title": "c"}, {"title": "d"}
            ]
        }));
        assert_eq!(title.as_deref(), Some("오늘 일정"));
        assert_eq!(count, Some(3));
        assert_eq!(items.len(), 5);
        assert_eq!(items[0].path.as_deref(), Some("/events/1"));
        assert!(items[0].at.is_some());
        assert_eq!(items[1].title, "외부 링크");
        assert_eq!(items[1].path, None);
    }
}
