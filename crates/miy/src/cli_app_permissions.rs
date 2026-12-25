//! Read-only developer diagnostics. Authorization is always checked by Core on use.
use crate::{app_cli, cli_app_instance::Binding, contract};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    installation_id: Uuid,
    release_id: Uuid,
    requested_permissions: BTreeSet<String>,
    effective_permissions: BTreeSet<String>,
    unreviewed_permissions: BTreeSet<String>,
}

fn external(permission: &str) -> bool {
    permission != "database" && contract::valid_permission(permission)
}

fn unknown() -> Value {
    json!({"status":"unknown","approved":false,
        "next":["Refresh app dev-context and check permissions get --environment dev for the current development release."]})
}

pub(crate) fn report(requested: &[String], context: &Value) -> Value {
    let local: BTreeSet<_> = requested.iter().filter(|p| external(p)).collect();
    if local.is_empty() {
        return json!({"status":"not_required","approved":true,"next":[]});
    }
    let installed = match context.get("installation") {
        Some(Value::Null) if context["permissionReview"].is_null() => {
            let next = if local.iter().all(|p| contract::frame_feature(p).is_some()) {
                "Preview can start. Deploy the declared browser features to dev with authorization. Browser consent still applies."
            } else {
                "Preview can start. Build and deploy the requested permissions to dev with authorization, then ask an administrator to review the non-browser permissions."
            };
            return json!({"status":"dev_deployment_required","approved":false,"needsDeployment":local, "next":[next]});
        }
        Some(v) if v.is_object() => v,
        _ => return unknown(),
    };
    let Ok(review) = serde_json::from_value::<Review>(context["permissionReview"].clone()) else {
        return unknown();
    };
    if review.installation_id.is_nil()
        || review.release_id.is_nil()
        || installed["installationId"] != review.installation_id.to_string()
        || installed["releaseId"] != review.release_id.to_string()
        || !review
            .effective_permissions
            .is_subset(&review.requested_permissions)
        || !review
            .unreviewed_permissions
            .is_subset(&review.requested_permissions)
        || !review
            .effective_permissions
            .is_disjoint(&review.unreviewed_permissions)
    {
        return unknown();
    }
    let mut deploy = Vec::new();
    let mut review_needed = Vec::new();
    let mut denied = Vec::new();
    for permission in local {
        if !review.requested_permissions.contains(permission) {
            deploy.push(permission);
        } else if review.unreviewed_permissions.contains(permission) {
            review_needed.push(permission);
        } else if !review.effective_permissions.contains(permission) {
            denied.push(permission);
        }
    }
    let mut next = Vec::new();
    if !deploy.is_empty() {
        next.push("Include the new requests in an authorized dev deployment. Browser features are automatic unless explicitly blocked. Other external permissions require review.");
    }
    if !review_needed.is_empty() || !denied.is_empty() {
        next.push("Check permissions get --environment dev. An administrator reviews external access for the current dev installation and release.");
    }
    let status = if !deploy.is_empty() {
        "dev_deployment_required"
    } else if !review_needed.is_empty() {
        "review_required"
    } else if !denied.is_empty() {
        "not_approved"
    } else {
        "approved"
    };
    json!({"status":status,"approved":next.is_empty(),"needsDeployment":deploy,
        "pendingReview":review_needed,"notApproved":denied,"next":next})
}

/// A preview can be useful before its first deployment. An unavailable review
/// must neither grant access nor prevent the user from running local code.
pub(crate) async fn preview_notice(
    session: &app_cli::Session,
    target: &Binding,
    installation: Uuid,
    manifest: &contract::Manifest,
) {
    if !manifest.requested_permissions.iter().any(|p| external(p)) {
        return;
    }
    let path = format!(
        "/api/v1/app-instances/{}/development-context",
        target.app_instance_id
    );
    let access = match app_cli::api(session, &path, None).await {
        Ok(value)
            if value["target"]["appInstanceId"] == target.app_instance_id.to_string()
                && value["target"]["appId"] == target.app_id
                && value["target"]["environment"] == "dev"
                && (value["installation"].is_null()
                    || value["installation"]["installationId"] == installation.to_string()) =>
        {
            report(&manifest.requested_permissions, &value)
        }
        _ => unknown(),
    };
    if access["approved"] != true {
        eprintln!(
            "{}",
            json!({"notice":"preview_platform_permissions","platformAccess":access})
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Value {
        let id = Uuid::new_v4();
        let release = Uuid::new_v4();
        json!({
            "installation":{"installationId":id,"releaseId":release},
            "permissionReview":{"installationId":id,"releaseId":release,
                "requestedPermissions":["platform:files:read","platform:directory:read","platform:stewards:claim"],
                "effectivePermissions":["platform:files:read"],
                "unreviewedPermissions":["platform:directory:read"],
                "history":["PRIVATE-SENTINEL"]}
        })
    }

    #[test]
    fn distinguishes_first_deployment_new_requests_pending_and_denied_access() {
        let read = "platform:files:read".to_owned();
        let directory = "platform:directory:read".to_owned();
        let steward = "platform:stewards:claim".to_owned();
        let write = "platform:files:write".to_owned();
        let empty = json!({"installation":null});
        assert_eq!(
            report(&["database".to_owned()], &empty)["status"],
            "not_required"
        );
        assert_eq!(
            report(std::slice::from_ref(&read), &empty)["status"],
            "dev_deployment_required"
        );
        let mic = "frame:microphone".to_owned();
        let first = report(std::slice::from_ref(&mic), &empty);
        assert!(!first["next"].to_string().contains("administrator"));
        let mut ctx = context();
        ctx["permissionReview"]["requestedPermissions"]
            .as_array_mut()
            .unwrap()
            .push(json!(mic));
        assert_eq!(
            report(std::slice::from_ref(&mic), &ctx)["status"],
            "not_approved"
        );
        ctx["permissionReview"]["effectivePermissions"]
            .as_array_mut()
            .unwrap()
            .push(json!(mic));
        assert_eq!(
            report(std::slice::from_ref(&mic), &ctx)["status"],
            "approved"
        );
        assert_eq!(
            report(std::slice::from_ref(&read), &ctx)["status"],
            "approved"
        );
        assert_eq!(
            report(std::slice::from_ref(&directory), &ctx)["status"],
            "review_required"
        );
        assert_eq!(
            report(std::slice::from_ref(&steward), &ctx)["status"],
            "not_approved"
        );
        let mixed = report(
            &[
                read,
                directory.clone(),
                steward.clone(),
                write.clone(),
                write.clone(),
            ],
            &ctx,
        );
        assert_eq!(mixed["approved"], false);
        assert_eq!(mixed["needsDeployment"], json!([write]));
        assert_eq!(mixed["pendingReview"], json!([directory]));
        assert_eq!(mixed["notApproved"], json!([steward]));
        assert!(!mixed.to_string().contains("PRIVATE-SENTINEL"));
    }

    #[test]
    fn absent_stale_and_inconsistent_reviews_cannot_report_approval() {
        let requested = ["platform:files:read".to_owned()];
        for key in ["releaseId", "installationId"] {
            let mut ctx = context();
            ctx["permissionReview"][key] = json!(Uuid::new_v4());
            assert_eq!(report(&requested, &ctx), unknown());
        }
        let mut ctx = context();
        ctx["permissionReview"]["unreviewedPermissions"] = json!(requested);
        assert_eq!(report(&requested, &ctx), unknown());
        ctx["permissionReview"] = Value::Null;
        assert_eq!(report(&requested, &ctx), unknown());
        assert_eq!(report(&requested, &Value::Null), unknown());
    }
}
