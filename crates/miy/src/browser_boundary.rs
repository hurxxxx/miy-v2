//! Fixed-listener routing for the two browser trust domains.
//! Non-browser CLI credentials keep the published portal API address.
use crate::auth::BrowserPurpose;
use axum::http::Method;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// Resolved before dispatch. Only the resolved app route can grant access.
    ResolveApp,
    IdentityServer,
    Public,
    Shared,
    Portal,
    PortalBrowser,
    ProductionPortalBrowser,
    Console,
    NonBrowser,
    /// App code and data: CLI, delegation and backend continuation bearers on the
    /// published portal address only. Browsers use app frames (`app_frames`).
    PortalBearer,
    // Let MCP issue its published 401 + resource_metadata challenge before the
    // client has a bearer. The MCP guard never authenticates browser cookies.
    BearerChallenge,
    Business,
}

/// Matched route templates, not user-supplied app IDs or forwarded headers.
/// Unknown/new routes are denied until deliberately classified.
pub fn access(route: &str, method: &Method) -> Option<Access> {
    let read = matches!(*method, Method::GET | Method::HEAD);
    let route = route.strip_prefix("/api/v1").unwrap_or(route);
    Some(match route {
        "/app-instances/{uuid}" | "/app-instances/{uuid}/{*rest}" => Access::ResolveApp,
        "/cli/agent-setup" | "/cli/release-notes" if read => Access::Public,
        "/support/reports" | "/support/reports/result" if *method == Method::POST => Access::Public,
        "/support/reports" | "/support/reports/{id}" => Access::Console,
        // The two anonymous account-link calls also require the console's own
        // page as Origin in their handlers; the portals never serve them.
        "/auth/backchannel" | "/auth/codex/bind" | "/auth/codex/check" => Access::IdentityServer,
        "/me/activity"
        | "/business-admin"
        | "/business-admin/installations/{installation}/releases/{release}/operations"
        | "/business-admin/connections"
        | "/business-admin/connections/{id}" => Access::Console,
        "/me/business" | "/me/business/{id}" => Access::ProductionPortalBrowser,
        "/me/business/downloads/{ticket}" => Access::PortalBrowser,
        "/catalog/search" => Access::NonBrowser,
        "/.well-known/oauth-protected-resource/mcp/business"
        | "/.well-known/oauth-protected-resource/api/v1/business" => Access::Portal,
        "/mcp/business"
        | "/business/{tool}"
        | "/business/openapi.json"
        | "/business/invoke/{connection}/{operation}"
        | "/business/files/{ticket}"
        | "/business/uploads/{connection}" => Access::Business,
        "/signup-requests"
        | "/signup-requests/{id}/reject"
        | "/account-links"
        | "/account-links/inspect"
        | "/account-links/complete"
        | "/account-links/{id}/revoke" => Access::Console,
        "/api/health"
        | "/capabilities"
        | "/cli/install"
        | "/cli/install.sh"
        | "/cli/install.ps1"
        | "/auth/login"
        | "/auth/password"
        | "/auth/options"
        | "/auth/development"
        | "/auth/callback"
        | "/auth/logout"
        | "/auth/switch"
        | "/auth/cli/device"
        | "/auth/cli/token"
        | "/auth/cli/revoke"
        | "/auth/cli/start"
        | "/auth/cli/exchange"
        | "/.well-known/oauth-protected-resource"
        | "/.well-known/oauth-protected-resource/mcp"
        | "/cli/authorize/{id}"
        | "/cli/device/{id}" => Access::Public,
        // Each surface reads and changes only the signed-in person's own record.
        "/me" | "/me/preferences" | "/me/sessions" | "/me/sessions/{id}" => Access::Shared,
        "/me/workspaces" | "/me/materials" | "/me/materials/{id}/{part}" | "/me/tutorial/{key}"
            if read =>
        {
            Access::ProductionPortalBrowser
        }
        "/me/inspections/{id}/{release}" if *method == Method::POST => Access::PortalBrowser,
        "/me/inspections/{id}/{release}/files/{file}" if read => Access::PortalBrowser,
        // A portal's own inbox; the environment follows the session's purpose.
        "/live"
        | "/me/recent-work"
        | "/home/cards"
        | "/search"
        | "/notifications"
        | "/notifications/unread-count"
        | "/notifications/read-all"
        | "/notifications/{id}/read" => Access::Portal,
        "/notifications/settings" => Access::Shared,
        // The portals read the arrangement; only the console changes it.
        "/launcher/categories" if read => Access::Shared,
        "/launcher/categories" | "/launcher/categories/layout" | "/launcher/categories/{id}" => {
            Access::Console
        }
        "/installations" if read => Access::Portal,
        // Business app UIs run in their own frame origins (app_frames). A portal
        // session can manage its own frames; it never reaches app code or data.
        "/app-frames" | "/app-frames/{id}/renew" | "/app-frames/{id}" => Access::Portal,
        "/preview/browser/{id}/authorize"
        | "/preview/apps/{app}/platform/directory"
        | "/preview/apps/{app}/connections/{target}/api/{*path}" => Access::Portal,
        // CLI, delegation and backend continuation bearers keep the published address.
        "/artifacts/{hash}/ui/{*path}"
        | "/preview/apps/{app}/browser/start"
        | "/preview/apps/{app}/browser/exchange"
        | "/preview/apps/{app}/browser/viewer"
        | "/preview/apps/{app}/browser/context"
        | "/preview/apps/{app}/context"
        | "/apps/{app}/releases/{release}/source"
        | "/installations/{id}/api/{*path}"
        | "/installations/{id}/platform/directory"
        | "/installations/{id}/files/{*path}"
        | "/installations/{id}/platform/files"
        | "/installations/{id}/platform/files/by-request/{request}"
        | "/installations/{id}/platform/files/{file}"
        | "/installations/{id}/platform/files/{file}/content"
        | "/installations/{id}/platform/files/{file}/attach"
        | "/installations/{id}/platform/files/{file}/detach"
        | "/installations/{id}/platform/files/{file}/parts"
        | "/installations/{id}/platform/files/{file}/complete"
        | "/installations/{id}/platform/files/{file}/download"
        | "/installations/{id}/platform/steward-assignment"
        | "/installations/{id}/platform/steward-assignment/applied"
        | "/installations/{id}/platform/notifications"
        | "/installations/{id}/platform/notifications/retract"
        | "/installations/{id}/platform/notifications/read"
        | "/installations/{id}/platform/notifications/by-request/{request}"
        | "/preview/apps/{app}/platform/file-access/{action}"
        | "/preview/apps/{app}/platform/files"
        | "/preview/apps/{app}/platform/files/{*path}"
        | "/installations/{id}/connections/{target}/api/{*path}" => Access::PortalBearer,
        "/dev-sessions/{id}/database" => Access::NonBrowser,
        "/apps/{app}/dev-sessions"
        | "/dev-sessions/{id}"
        | "/dev-sessions/{id}/heartbeat"
        | "/apps/{app}/dev-sessions/by-request/{request}"
        | "/components"
        | "/components/{name}/{version}"
        | "/delegations"
        | "/delegations/{id}"
        | "/installations/{id}/permissions"
        | "/installations/{id}/file-quota"
        | "/installations/{id}/steward-assignment"
        | "/cli-authorizations/{id}/approve"
        | "/cli/logout"
        | "/cli/devices/{id}"
        | "/cli/devices/{id}/decision"
        | "/cli/sessions"
        | "/cli/sessions/{id}"
        | "/cli/legacy-sessions"
        | "/cli/legacy-sessions/{id}"
        | "/apps/{app}/test-acceptance"
        | "/apps/{app}/promotion-requests"
        | "/apps/{app}/promotion-requests/{id}/resolve"
        | "/apps/{app}/builds"
        | "/builds/{id}"
        | "/builds/{id}/logs"
        | "/apps/{app}/build-requests/{request}"
        | "/apps"
        | "/apps/{app}"
        | "/apps/{app}/development-context"
        | "/app-keys/{key}/development-context"
        | "/apps/{app}/name"
        | "/app-registrations"
        | "/app-registrations/{id}/decision"
        | "/users"
        | "/users/directory"
        | "/users/{id}"
        | "/users/{id}/state"
        | "/users/{id}/sign-in-as"
        | "/apps/{app}/releases"
        | "/installations"
        | "/grants"
        | "/audit"
        | "/admin/overview"
        | "/admin/apps/{app}/official-release"
        | "/admin/databases"
        | "/admin/databases/preflight"
        | "/admin/databases/jobs"
        | "/admin/databases/jobs/{id}"
        | "/groups"
        | "/groups/{id}"
        | "/groups/{id}/parent"
        | "/groups/{id}/members"
        | "/users/{id}/primary-group"
        | "/group-grants"
        | "/apps/{app}/access"
        | "/app-instances/{id}/developer-settings"
        | "/apps/{app}/admission"
        | "/apps/{app}/control"
        | "/contracts"
        | "/contracts/validate"
        | "/catalog"
        | "/openapi.json"
        | "/database/prepare"
        | "/jobs/{id}"
        | "/apps/{app}/runtime"
        | "/apps/{app}/runtime/preflight"
        | "/apps/{app}/logs"
        | "/runtime/logs/{id}"
        | "/runtime/jobs"
        | "/runtime/installations"
        | "/runtime/jobs/{id}"
        | "/runtime/jobs/{id}/events"
        | "/dev/jobs"
        | "/dev/jobs/{id}/cancel"
        | "/runtime/jobs/{id}/retry" => Access::Console,
        value if value == "/mcp" || value.starts_with("/mcp/") => Access::BearerChallenge,
        value
            if value == "/cli/downloads"
                || value.starts_with("/cli/downloads/")
                || value == "/cli/installers"
                || value.starts_with("/cli/installers/") =>
        {
            Access::Public
        }
        _ => return None,
    })
}

pub fn allowed(
    access: Access,
    purpose: BrowserPurpose,
    bearer: bool,
    origin_present: bool,
) -> bool {
    // The dev portal runs unapproved dev app code. It serves only browser sign-in,
    // the shared identity read and dev app use; CLI and MCP bearers keep using the
    // published portal address, so every principal there is a dev-portal session.
    if purpose == BrowserPurpose::DevPortal {
        return !bearer
            && matches!(
                access,
                Access::Public | Access::Shared | Access::Portal | Access::PortalBrowser
            );
    }
    match access {
        Access::ResolveApp => false,
        Access::IdentityServer => purpose == BrowserPurpose::Console && !bearer && !origin_present,
        Access::Public | Access::Shared => true,
        // The console never serves application-controlled active responses,
        // even when a client sends a bearer instead of browser credentials.
        Access::Portal => purpose == BrowserPurpose::Portal,
        Access::PortalBrowser => purpose == BrowserPurpose::Portal && !bearer,
        Access::ProductionPortalBrowser => purpose == BrowserPurpose::Portal && !bearer,
        Access::Console => purpose == BrowserPurpose::Console || (bearer && !origin_present),
        Access::NonBrowser => bearer && !origin_present,
        // The console never serves application-controlled responses, bearer or not.
        Access::PortalBearer => purpose == BrowserPurpose::Portal && bearer && !origin_present,
        Access::BearerChallenge => !origin_present,
        Access::Business => purpose == BrowserPurpose::Portal && !origin_present,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_declared_core_route_has_a_policy_and_unknown_routes_are_denied() {
        for source in [include_str!("http.rs"), include_str!("cli_install.rs")] {
            for tail in source.split(".route(").skip(1) {
                if let Some(literal) = tail.trim_start().strip_prefix('"') {
                    let route = literal.split('"').next().unwrap();
                    let method = if route == "/me/inspections/{id}/{release}" {
                        Method::POST
                    } else {
                        Method::GET
                    };
                    assert!(access(route, &method).is_some(), "unclassified {route}");
                }
            }
        }
        assert_eq!(
            access("/api/v1/cli/agent-setup", &Method::GET),
            Some(Access::Public)
        );
        assert_eq!(access("/api/v1/cli/agent-setup", &Method::POST), None);
        assert_eq!(access("/api/v1/new-management-route", &Method::GET), None);
    }

    #[test]
    fn inspection_is_portal_cookie_only() {
        for (path, method) in [
            ("/api/v1/me/inspections/{id}/{release}", Method::POST),
            (
                "/api/v1/me/inspections/{id}/{release}/files/{file}",
                Method::GET,
            ),
        ] {
            assert_eq!(access(path, &method), Some(Access::PortalBrowser));
            assert!(access(path, &Method::DELETE).is_none());
            for purpose in [
                BrowserPurpose::DevPortal,
                BrowserPurpose::Portal,
                BrowserPurpose::Console,
            ] {
                let access = access(path, &method).unwrap();
                assert_eq!(allowed(access, purpose, false, true), purpose.portal());
                for origin in [false, true] {
                    assert!(!allowed(access, purpose, true, origin));
                }
            }
        }
    }

    #[test]
    fn browser_purpose_cannot_be_replaced_by_origin_or_a_bearer_header() {
        for route in [
            "/api/v1/users",
            "/api/v1/cli/devices/{id}/decision",
            "/api/v1/cli-authorizations/{id}/approve",
            "/api/v1/delegations",
        ] {
            let rule = access(route, &Method::POST).unwrap();
            assert!(!allowed(rule, BrowserPurpose::Portal, false, true));
            assert!(!allowed(rule, BrowserPurpose::Portal, true, true));
            assert!(allowed(rule, BrowserPurpose::Console, false, true));
            assert!(allowed(rule, BrowserPurpose::Portal, true, false));
        }
        for bearer in [true, false] {
            assert!(!allowed(
                Access::Portal,
                BrowserPurpose::Console,
                bearer,
                false
            ));
        }
        assert_eq!(
            access("/api/v1/installations", &Method::GET),
            Some(Access::Portal)
        );
        assert_eq!(
            access("/api/v1/installations", &Method::POST),
            Some(Access::Console)
        );
    }

    #[test]
    fn the_dev_portal_serves_only_browser_app_use_and_never_bearer_or_management() {
        for (access, expected) in [
            (Access::Public, true),
            (Access::Shared, true),
            (Access::Portal, true),
            (Access::Console, false),
            (Access::NonBrowser, false),
            (Access::PortalBearer, false),
            (Access::BearerChallenge, false),
        ] {
            for origin_present in [false, true] {
                assert_eq!(
                    allowed(access, BrowserPurpose::DevPortal, false, origin_present),
                    expected
                );
                // CLI/MCP bearers keep using the published portal address.
                assert!(!allowed(
                    access,
                    BrowserPurpose::DevPortal,
                    true,
                    origin_present
                ));
            }
        }
        assert!(allowed(Access::Portal, BrowserPurpose::Portal, false, true));
        assert!(!allowed(
            Access::Portal,
            BrowserPurpose::Console,
            false,
            true
        ));
    }

    #[test]
    fn portal_sessions_launch_frames_but_never_reach_app_code_or_data() {
        for route in [
            "/artifacts/{hash}/ui/{*path}",
            "/api/v1/apps/{app}/releases/{release}/source",
            "/api/v1/installations/{id}/api/{*path}",
            "/api/v1/installations/{id}/platform/directory",
            "/api/v1/installations/{id}/files/{*path}",
            "/api/v1/installations/{id}/platform/files",
            "/api/v1/installations/{id}/platform/files/{file}/content",
            "/api/v1/preview/apps/{app}/context",
            "/api/v1/preview/apps/{app}/platform/file-access/{action}",
            "/api/v1/preview/apps/{app}/platform/files",
            "/api/v1/preview/apps/{app}/platform/files/{*path}",
            "/api/v1/installations/{id}/connections/{target}/api/{*path}",
        ] {
            let rule = access(route, &Method::GET).unwrap();
            for purpose in [
                BrowserPurpose::Portal,
                BrowserPurpose::DevPortal,
                BrowserPurpose::Console,
            ] {
                assert!(!allowed(rule, purpose, false, false), "{route}");
                assert!(!allowed(rule, purpose, false, true), "{route}");
                assert!(!allowed(rule, purpose, true, true), "{route}");
            }
            // CLI, delegation and backend continuation bearers keep the portal address.
            assert!(
                allowed(rule, BrowserPurpose::Portal, true, false),
                "{route}"
            );
            assert!(
                !allowed(rule, BrowserPurpose::DevPortal, true, false),
                "{route}"
            );
            // The console never serves app code or data, even to a bearer.
            assert!(
                !allowed(rule, BrowserPurpose::Console, true, false),
                "{route}"
            );
        }
        for (route, method) in [
            ("/api/v1/app-frames", Method::POST),
            ("/api/v1/app-frames/{id}/renew", Method::POST),
            ("/api/v1/app-frames/{id}", Method::GET),
            ("/api/v1/app-frames/{id}", Method::DELETE),
        ] {
            let rule = access(route, &method).unwrap();
            assert!(allowed(rule, BrowserPurpose::Portal, false, true));
            assert!(allowed(rule, BrowserPurpose::DevPortal, false, true));
            assert!(!allowed(rule, BrowserPurpose::Console, false, true));
        }
    }
}
