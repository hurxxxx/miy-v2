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
        "/me/activity" => Access::Console,
        "/mcp/business/oauth-metadata"
        | "/.well-known/oauth-protected-resource/mcp/business"
        | "/.well-known/oauth-protected-resource/api/v1/business" => Access::Portal,
        "/mcp/business" | "/business/{tool}" => Access::Business,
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
        | "/auth/cli/authorize"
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
        "/me/memberships" if read => Access::Shared,
        "/me/workspaces"
        | "/me/making"
        | "/me/materials"
        | "/me/materials/{id}/{part}"
        | "/me/tutorial/{key}"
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
        "/dev-sessions/{id}/database" | "/shared-apis/search" => Access::NonBrowser,
        "/apps/{app}/dev-sessions"
        | "/dev-sessions/{id}"
        | "/dev-sessions/{id}/heartbeat"
        | "/apps/{app}/dev-sessions/by-request/{request}"
        | "/components"
        | "/components/{name}/{version}"
        | "/delegations"
        | "/delegations/{id}"
        | "/installations/{id}/permissions"
        | "/installations/{id}/sharing"
        | "/installations/{id}/agent-access"
        | "/installations/{id}/file-quota"
        | "/installations/{id}/steward-assignment"
        | "/cli-authorizations/{id}/approve"
        | "/cli/logout"
        | "/cli/devices/{id}"
        | "/cli/devices/{id}/decision"
        | "/cli/authorizations/{id}"
        | "/cli/authorizations/{id}/decision"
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
        | "/users/{id}/app-access"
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
        | "/runtime/production-reviews"
        | "/runtime/production-notices"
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

    const ROUTES: [&str; 3] = [
        include_str!("http.rs"),
        include_str!("cli_install.rs"),
        include_str!("business/mod.rs"),
    ];

    #[test]
    fn personal_tools_are_portal_only_and_never_run_from_a_browser() {
        for route in ["/mcp/business", "/api/v1/business/{tool}"] {
            let rule = access(route, &Method::POST).unwrap();
            for bearer in [false, true] {
                assert!(allowed(rule, BrowserPurpose::Portal, bearer, false));
                assert!(!allowed(rule, BrowserPurpose::Portal, bearer, true));
                assert!(!allowed(rule, BrowserPurpose::Console, bearer, false));
                assert!(!allowed(rule, BrowserPurpose::DevPortal, bearer, false));
            }
        }
    }

    #[test]
    fn a_makers_own_record_is_read_only_on_the_business_portal() {
        let rule = access("/api/v1/me/making", &Method::GET).unwrap();
        assert!(allowed(rule, BrowserPurpose::Portal, false, true));
        assert!(!allowed(rule, BrowserPurpose::Portal, true, false));
        assert!(!allowed(rule, BrowserPurpose::DevPortal, false, true));
        assert!(!allowed(rule, BrowserPurpose::Console, false, true));
        assert!(access("/api/v1/me/making", &Method::POST).is_none());
    }

    #[test]
    fn each_declared_core_route_has_a_policy_and_unknown_routes_are_denied() {
        for source in ROUTES {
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
        assert_eq!(
            access("/api/v1/runtime/production-reviews", &Method::GET),
            Some(Access::Console)
        );
        assert_eq!(access("/api/v1/cli/agent-setup", &Method::POST), None);
        assert_eq!(access("/api/v1/new-management-route", &Method::GET), None);
    }

    /// Every change that a console session can make either needs a recent
    /// sign-in or is listed here with the reason why it does not.
    #[test]
    fn each_console_change_is_classified_for_a_recent_sign_in() {
        // The handler checks the sign-in itself, for the first two only if the
        // action or decision in the request needs it.
        let decided = [
            "/apps/{app}/runtime",
            "/apps/{app}/promotion-requests/{id}/resolve",
            // Personal grants check in the handler so refusals can be audited.
            "/grants",
        ];
        let ordinary = [
            // Signing in and out, and ending the person's own sessions.
            "/auth/cli/device",
            "/auth/cli/authorize",
            "/auth/cli/token",
            "/auth/cli/revoke",
            "/auth/cli/start",
            "/auth/cli/exchange",
            "/auth/development",
            "/auth/logout",
            "/auth/switch",
            "/cli-authorizations/{id}/approve",
            "/cli/devices/{id}/decision",
            "/cli/authorizations/{id}/decision",
            "/cli/logout",
            "/cli/sessions/{id}",
            "/cli/legacy-sessions/{id}",
            "/me/sessions/{id}",
            "/delegations/{id}",
            // Personal settings, menus, names and reports. No access follows.
            "/me/activity",
            "/me/preferences",
            "/notifications/settings",
            "/launcher/categories",
            "/launcher/categories/layout",
            "/launcher/categories/{id}",
            "/apps/{app}/name",
            "/support/reports/{id}",
            // Withdrawing an invitation or a request that nobody used yet.
            "/account-links/{id}/revoke",
            "/signup-requests/{id}/reject",
            // Development work within granted rights. Production is decided apart.
            "/apps",
            "/app-registrations",
            "/app-instances/{id}/developer-settings",
            "/apps/{app}/dev-sessions",
            "/dev-sessions/{id}",
            "/dev-sessions/{id}/heartbeat",
            "/dev/jobs/{id}/cancel",
            "/apps/{app}/builds",
            "/apps/{app}/releases",
            "/apps/{app}/test-acceptance",
            "/apps/{app}/promotion-requests",
            "/installations",
            "/database/prepare",
            // Only reads, although sent as POST.
            "/contracts/validate",
            "/apps/{app}/logs",
            "/apps/{app}/runtime/preflight",
            "/admin/databases/preflight",
        ];
        let mut missing = Vec::new();
        for tail in ROUTES.iter().flat_map(|s| s.split(".route(").skip(1)) {
            let Some(literal) = tail.trim_start().strip_prefix('"') else {
                continue;
            };
            let (route, rest) = literal.split_once('"').unwrap();
            let mut depth = 1;
            let handlers = rest
                .split_inclusive(['(', ')'])
                .take_while(|part| {
                    depth += if part.ends_with('(') { 1 } else { -1 };
                    depth > 0
                })
                .collect::<String>();
            let changes = [
                ("post(", Method::POST),
                ("put(", Method::PUT),
                ("patch(", Method::PATCH),
                ("delete(", Method::DELETE),
            ]
            .into_iter()
            .any(|(name, method)| {
                handlers.contains(name)
                    && [route.to_owned(), format!("/api/v1{route}")]
                        .iter()
                        .filter_map(|route| access(route, &method))
                        .any(|rule| allowed(rule, BrowserPurpose::Console, false, true))
            });
            if !changes {
                continue;
            }
            let classes = [
                crate::http::needs_recent_sign_in(route),
                decided.contains(&route),
                ordinary.contains(&route),
            ];
            if classes.iter().filter(|class| **class).count() != 1 {
                missing.push(route);
            }
        }
        assert!(missing.is_empty(), "classify once: {missing:#?}");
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
            "/api/v1/cli/authorizations/{id}/decision",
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
