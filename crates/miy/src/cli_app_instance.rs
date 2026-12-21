//! Keep portable manifest keys distinct from immutable server targets.
use crate::{
    app_cli::{self, Session},
    cli_config,
    cli_error::{Category, CliError},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{io::ErrorKind, path::Path};
use uuid::Uuid;

const FILE: &str = ".miy/app-instance.json";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Binding {
    pub origin: String,
    pub app_id: String,
    pub app_key: String,
    pub app_instance_id: Uuid,
}

fn mismatch() -> CliError {
    CliError::new(
        Category::Conflict,
        "app_instance_mismatch",
        "The server, project and selected app must identify the same app instance. Use a separate checkout to work on another instance.",
    )
}
fn invalid() -> CliError {
    CliError::new(
        Category::Network,
        "invalid_app_identity",
        "The server must return the immutable app instance UUID, app key and storage ID.",
    )
}
impl Binding {
    fn from_response(origin: &str, item: &Value, id_field: &str) -> Result<Self> {
        let key = item["appKey"]
            .as_str()
            .filter(|v| crate::contract::valid_id(v))
            .ok_or_else(invalid)?;
        let id = item[id_field]
            .as_str()
            .filter(|v| crate::contract::valid_id(v))
            .ok_or_else(invalid)?;
        let uuid = item["appInstanceId"]
            .as_str()
            .and_then(|v| v.parse::<Uuid>().ok())
            .filter(|v| !v.is_nil())
            .ok_or_else(invalid)?;
        Ok(Self {
            origin: origin.into(),
            app_id: id.into(),
            app_key: key.into(),
            app_instance_id: uuid,
        })
    }
    // An owner-scoped key alone cannot identify the checkout of a specific generation.
    fn identifies_checkout(&self, saved: Option<&Self>, manifest_key: &str) -> bool {
        self.app_key == manifest_key
            && saved.map_or_else(|| self.app_id == self.app_key, |binding| binding == self)
    }

    pub(crate) fn checkout_manifest(
        &self,
        detail: &crate::api_contract::AppDetail,
    ) -> Result<Option<crate::contract::Manifest>> {
        let matches = |id: &str, key: Option<&str>, instance: Option<Uuid>| {
            id == self.app_id
                && key == Some(self.app_key.as_str())
                && instance == Some(self.app_instance_id)
        };
        let app = &detail.app;
        ensure!(
            matches(&app.id, app.app_key.as_deref(), app.app_instance_id)
                && detail.installations.iter().all(|i| matches(
                    &i.app_id,
                    i.app_key.as_deref(),
                    i.app_instance_id
                )),
            invalid()
        );
        let saved = local(Path::new("."))?;
        Ok(app_cli::manifest()
            .ok()
            .filter(|m| self.identifies_checkout(saved.as_ref(), &m.id)))
    }

    fn matches(&self, selector: &str) -> bool {
        selector == self.app_key || selector == self.app_id
    }
}

pub(crate) fn local(root: &Path) -> Result<Option<Binding>> {
    crate::cli_guidance::safe_target(root, FILE)?;
    match std::fs::read(root.join(FILE)) {
        Ok(bytes) => {
            let binding: Binding = serde_json::from_slice(&bytes).map_err(|_| mismatch())?;
            ensure!(
                !binding.app_instance_id.is_nil()
                    && crate::contract::valid_id(&binding.app_id)
                    && crate::contract::valid_id(&binding.app_key),
                mismatch()
            );
            Ok(Some(binding))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
pub(crate) fn store(root: &Path, target: &Binding, previous: Option<Uuid>) -> Result<()> {
    let _lock = crate::cli_guidance::operation(root)?;
    if let Some(saved) = local(root)? {
        if saved == *target {
            return Ok(());
        }
        ensure!(
            Some(saved.app_instance_id) == previous
                && saved.origin == target.origin
                && saved.app_key == target.app_key,
            mismatch()
        );
    }
    crate::platform::write_private(&root.join(FILE), &serde_json::to_vec_pretty(target)?)
}

struct Selection {
    key: Option<String>,
    uuid: Option<Uuid>,
    saved: Option<Binding>,
}
fn selection(s: &Session, required_key: Option<&str>) -> Result<Selection> {
    let opts = cli_config::options();
    let saved = local(Path::new("."))?;
    let key = opts.app.clone().or_else(|| required_key.map(str::to_owned));
    if let Some(key) = &key {
        ensure!(
            crate::contract::valid_id(key),
            CliError::new(
                Category::Usage,
                "invalid_app_id",
                "Use a valid app key or --app-instance UUID."
            )
        );
    }
    let saved =
        saved.filter(|b| required_key.is_some() || key.as_ref().is_none_or(|key| b.matches(key)));
    if let Some(b) = &saved {
        ensure!(
            b.origin == s.origin
                && opts.app_instance.is_none_or(|u| u == b.app_instance_id)
                && required_key.is_none_or(|k| k == b.app_key),
            mismatch()
        );
    }
    let uuid = opts
        .app_instance
        .or_else(|| saved.as_ref().map(|b| b.app_instance_id));
    let key = if key.is_none() && uuid.is_none() {
        Some(app_cli::manifest()?.id)
    } else {
        key
    };
    Ok(Selection { key, uuid, saved })
}
async fn resolve(
    s: &Session,
    required_key: Option<&str>,
    development: bool,
) -> Result<(Binding, Value)> {
    let selected = selection(s, required_key)?;
    let (endpoint, detail) = match selected.uuid {
        Some(uuid) if !development => (format!("/api/v1/app-instances/{uuid}"), true),
        Some(uuid) => (
            format!("/api/v1/app-instances/{uuid}/development-context"),
            false,
        ),
        None => (
            format!(
                "/api/v1/app-keys/{}/development-context",
                selected.key.as_deref().expect("key or UUID")
            ),
            false,
        ),
    };
    let body = match app_cli::api(s, &endpoint, None).await {
        Ok(body) => body,
        Err(error) if crate::cli_error::classify(&error).category == Category::NotFound => {
            crate::cli_remote::require_features(s, &["app.instances.v1"]).await?;
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    let item = if detail {
        &body["app"]
    } else {
        &body["target"]
    };
    let target = Binding::from_response(&s.origin, item, if detail { "id" } else { "appId" })?;
    ensure!(
        selected.uuid.is_none_or(|id| id == target.app_instance_id)
            && required_key.is_none_or(|k| k == target.app_key)
            && selected.key.as_deref().is_none_or(|k| target.matches(k))
            && selected.saved.as_ref().is_none_or(|b| b == &target),
        mismatch()
    );
    if !development
        && required_key.is_some()
        && selected.uuid.is_none()
        && target.app_id != target.app_key
    {
        return Err(CliError::new(
            Category::Conflict,
            "app_instance_binding_required",
            "Bind this checkout to the intended app UUID before using it as project source.",
        )
        .with_recovery(
            "miy",
            &[
                "--app-instance",
                &target.app_instance_id.to_string(),
                "app",
                "bind",
            ],
        )
        .into());
    }
    Ok((target, body))
}
pub(crate) async fn selected(s: &Session) -> Result<Binding> {
    Ok(resolve(s, None, false).await?.0)
}
pub(crate) async fn from_storage(s: &Session, storage_id: &str) -> Result<Binding> {
    ensure!(crate::contract::valid_id(storage_id), invalid());
    let detail = app_cli::api(s, &format!("/api/v1/apps/{storage_id}"), None).await?;
    let binding = Binding::from_response(&s.origin, &detail["app"], "id")?;
    ensure!(binding.app_id == storage_id, mismatch());
    Ok(binding)
}
pub(crate) async fn requested(s: &Session) -> Result<Option<Binding>> {
    if cli_config::options().app.is_some()
        || cli_config::options().app_instance.is_some()
        || local(Path::new("."))?.is_some()
    {
        return Ok(Some(selected(s).await?));
    }
    Ok(None)
}
pub(crate) async fn require_history_target(s: &Session, storage_id: &str) -> Result<()> {
    if let Some(target) = requested(s).await? {
        ensure!(
            target.app_id == storage_id,
            CliError::new(
                Category::Conflict,
                "resume_target_mismatch",
                "The selected app instance differs from the saved operation."
            )
        );
    }
    Ok(())
}
pub(crate) async fn project(s: &Session, key: &str) -> Result<Binding> {
    Ok(resolve(s, Some(key), false).await?.0)
}
pub(crate) async fn context() -> Result<Value> {
    let s = app_cli::session()?;
    let manifest = if cli_config::options().app.is_none() && Path::new("manifest.json").exists() {
        Some(app_cli::manifest()?)
    } else {
        None
    };
    let (target, mut value) = resolve(&s, manifest.as_ref().map(|m| m.id.as_str()), true).await?;
    if let Some(manifest) = manifest.as_ref() {
        value["projectFingerprint"] = json!(crate::agent_tools::project_fingerprint()?);
        value["platformAccess"] =
            crate::cli_app_permissions::report(&manifest.requested_permissions, &value);
    }
    let can_build = value["actions"]["build"] == true;
    let mut local_build = crate::cli_build::local_build_status(&s, &target, can_build).await;
    if can_build
        && (local_build["status"] != "matchesCheckout"
            || local_build["serverVerification"] == "unavailable")
        && value["latestBuild"]["status"] == "succeeded"
        && let Some(job) = value["latestBuild"]["id"]
            .as_str()
            .and_then(|id| id.parse::<Uuid>().ok())
        && let Ok(head) = app_cli::output("git", &["rev-parse", "HEAD"])
        && value["latestBuild"]["sourceCommit"] == head
    {
        local_build["recovery"] = json!({"executable":"miy","args":["--app-instance",target.app_instance_id,"job","resume",job,"--environment","dev"]});
    }
    value["localBuild"] = local_build;
    Ok(value)
}
/// A default scaffold is offline and must not inherit the enclosing project's
/// binding. An explicit instance is an instruction to verify a dev target.
pub(crate) async fn initial_binding(key: &str) -> Result<Option<Binding>> {
    let opts = cli_config::options();
    if opts.app_instance.is_none() {
        ensure!(opts.app.as_deref().is_none_or(|v| v == key), mismatch());
        return Ok(None);
    }
    Ok(Some(development_binding(key).await?))
}

async fn development_binding(key: &str) -> Result<Binding> {
    let (target, context) = resolve(&app_cli::session()?, Some(key), true).await?;
    ensure!(
        context["target"]["environment"] == "dev" && context["actions"]["read"] == true,
        mismatch()
    );
    Ok(target)
}

pub(crate) async fn bind() -> Result<Value> {
    ensure!(
        cli_config::options().app_instance.is_some(),
        CliError::new(
            Category::Usage,
            "app_instance_required",
            "Pass --app-instance with the UUID listed by miy app list."
        )
    );
    let key = app_cli::manifest()?.id;
    let target = development_binding(&key).await?;
    store(Path::new("."), &target, None)?;
    Ok(json!(target))
}
pub(crate) async fn register(
    previous: Option<Uuid>,
    visibility: Option<crate::api_contract::DevVisibility>,
) -> Result<Value> {
    let m = app_cli::manifest()?;
    let s = app_cli::session()?;
    let saved = local(Path::new("."))?;
    if previous.is_some() {
        ensure!(
            cli_config::options().app_instance.is_none()
                && saved
                    .as_ref()
                    .is_none_or(|b| Some(b.app_instance_id) == previous
                        && b.origin == s.origin
                        && b.app_key == m.id),
            mismatch()
        );
    }
    if previous.is_none() && (saved.is_some() || cli_config::options().app_instance.is_some()) {
        let (target, snapshot) = resolve(&s, Some(&m.id), true).await?;
        store(Path::new("."), &target, None)?;
        if snapshot["target"]["ownerSubject"]
            .as_str()
            .is_some_and(|owner| Some(owner) == s.user_id.as_deref())
        {
            let registrations = app_cli::api(
                &s,
                &format!("/api/v1/app-registrations?appId={}&limit=1", target.app_id),
                None,
            )
            .await?;
            if let Some(existing) = registrations["registrations"]
                .as_array()
                .and_then(|rows| rows.first())
            {
                ensure!(
                    Binding::from_response(&s.origin, existing, "appId")? == target,
                    mismatch()
                );
                if let Some(choice) = visibility {
                    ensure!(
                        existing["devVisibility"] == json!(choice),
                        CliError::new(
                            Category::Conflict,
                            "app_dev_visibility_conflict",
                            "This app already has a different dev audience. To change it, open My apps → App settings in the console."
                        )
                    );
                }
                return Ok(existing.clone());
            }
        }
        ensure!(
            visibility.is_none(),
            CliError::new(
                Category::Conflict,
                "app_already_bound",
                "This checkout is bound to an existing app."
            )
        );
        let mut bound = snapshot["target"].clone();
        bound["status"] = json!("bound");
        return Ok(bound);
    }
    ensure!(
        cli_config::options()
            .app
            .as_ref()
            .is_none_or(|k| *k == m.id),
        mismatch()
    );
    let visibility = if visibility.is_none() && cli_config::interactive() {
        use std::io::Write;
        loop {
            eprint!(
                "Who can test the dev app? Enter private (you, system administrators, deployment managers and existing authorized users) or shared (all signed-in staff): "
            );
            std::io::stderr().flush()?;
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer)?;
            match answer.trim() {
                "private" => break Some(crate::api_contract::DevVisibility::Private),
                "shared" => break Some(crate::api_contract::DevVisibility::Shared),
                "" => {
                    return Err(CliError::new(
                        Category::Interrupted,
                        "registration_cancelled",
                        "Registration cancelled.",
                    )
                    .into());
                }
                _ => continue,
            }
        }
    } else {
        visibility
    };
    let reply = app_cli::api(
        &s,
        "/api/v1/app-registrations",
        Some(serde_json::to_value(
            crate::api_contract::OwnerAppRegistration {
                app_key: m.id.clone(),
                name: m.name,
                previous_app_instance_id: previous,
                dev_visibility: visibility,
            },
        )?),
    )
    .await?;
    if reply["status"] != "approved" {
        return Ok(reply);
    }
    let target = Binding::from_response(&s.origin, &reply, "appId")?;
    ensure!(target.app_key == m.id, mismatch());
    store(Path::new("."), &target, previous)?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(origin: &str) -> Binding {
        let id = Uuid::new_v4();
        Binding::from_response(
            origin,
            &json!({"appKey":"inventory","appId":format!("i-{}",id.simple()),"appInstanceId":id}),
            "appId",
        )
        .unwrap()
    }
    #[test]
    fn local_history_requires_the_matching_project_and_instance() {
        let app = target("https://root.example");
        let peer = target(&app.origin);
        assert!(app.identifies_checkout(Some(&app), "inventory"));
        assert!(!app.identifies_checkout(Some(&app), "other"));
        assert!(!app.identifies_checkout(Some(&peer), "inventory"));
        assert!(!app.identifies_checkout(None, "inventory"));
        let mut other_server = app.clone();
        other_server.origin = "https://other.example".into();
        assert!(!app.identifies_checkout(Some(&other_server), "inventory"));
        let canonical = Binding {
            app_id: app.app_key.clone(),
            ..app.clone()
        };
        assert!(canonical.identifies_checkout(None, "inventory"));
        assert!(!canonical.identifies_checkout(Some(&app), "inventory"));
    }

    #[test]
    fn same_named_checkouts_remain_bound_to_their_own_generation() {
        let project = tempfile::tempdir().unwrap();
        let first = target("https://root.example");
        let second = target(&first.origin);
        store(project.path(), &first, None).unwrap();
        store(project.path(), &first, None).unwrap();
        assert!(store(project.path(), &second, None).is_err());
        assert!(store(project.path(), &second, Some(Uuid::new_v4())).is_err());
        assert!(
            store(
                project.path(),
                &target("https://other.example"),
                Some(first.app_instance_id)
            )
            .is_err()
        );
        assert_eq!(local(project.path()).unwrap(), Some(first.clone()));
        store(project.path(), &second, Some(first.app_instance_id)).unwrap();
        assert_eq!(local(project.path()).unwrap(), Some(second));
        assert!(store(project.path(), &first, None).is_err());
    }
    #[test]
    fn registration_request_ids_cannot_be_substituted_for_storage_ids() {
        let item = json!({"id":"deadbeef","appKey":"inventory","appInstanceId":Uuid::new_v4()});
        assert!(Binding::from_response("https://server", &item, "appId").is_err());
    }
}
