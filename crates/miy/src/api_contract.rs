//! Public API response shapes: the one source for what the server answers, what the
//! CLI reads, the JSON Schema in `contracts/api-v1.schema.json` and the TypeScript
//! types generated from it (`packages/sdk/src/api.gen.ts`).
//!
//! Compatibility: a response only gains fields. A field that a published CLI may read
//! keeps its name and type until no supported CLI reads it
//! (`scripts/check-api-compat.py` against `contracts/api-v1.published.json`). Clients
//! ignore fields they do not know, so these types never deny unknown fields.
//!
//! The server always sends every field. A field that an older server still in use
//! does not send is read with a default (`#[serde(default)]`, marked "0.7.0 servers"),
//! so a newer CLI reads an older server.
// The client build reads only some of these responses.
#![cfg_attr(not(feature = "server"), allow(dead_code))]
use crate::runtime_contract::Environment;
use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Who can use a user-created app in the dev portal after deployment.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum DevVisibility {
    Private,
    Shared,
}

/// Register this owner's app by portable key. Reusing a retired key requires the
/// previous instance UUID from the server's conflict response.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OwnerAppRegistration {
    pub app_key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_app_instance_id: Option<Uuid>,
    /// Older clients omit this field and register private dev apps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev_visibility: Option<DevVisibility>,
}

/// Register an available global ID using the original CLI contract. Its URLs
/// remain bound to the first instance. An explicit previous UUID requests a
/// new owner-scoped instance using the pre-release 0.26 request format.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyAppRegistration {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_app_instance_id: Option<Uuid>,
    /// Older clients omit this field and register private dev apps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev_visibility: Option<DevVisibility>,
}

/// POST /api/v1/app-registrations accepts exactly one of appKey or id.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AppRegistrationInput {
    Owner(OwnerAppRegistration),
    Legacy(LegacyAppRegistration),
}

/// Developer identity and stable dev data scope for a local preview.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviewContext {
    pub app_id: String,
    pub environment: Environment,
    pub subject_id: String,
    /// Also used for the first dev installation. Possession grants no platform permissions.
    pub installation_id: Uuid,
}

/// An installation as the installation lists, the runtime management list and the app
/// detail return it. `canOpen`, `canManage` and `canPromote` are the decisions this
/// credential would get.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    #[serde(
        default,
        rename = "appInstanceId",
        skip_serializing_if = "Option::is_none"
    )]
    pub app_instance_id: Option<Uuid>,
    #[serde(default, rename = "appKey", skip_serializing_if = "Option::is_none")]
    pub app_key: Option<String>,
    #[serde(default, rename = "ownerSubject")]
    pub owner_subject: Option<String>,
    /// Display name for management readers only. The subject remains the identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    pub id: Uuid,
    pub app_id: String,
    /// The platform display name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_key: Option<String>,
    /// Current dev admission of a user-created app, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dev_visibility: Option<DevVisibility>,
    /// The name in the release manifest.
    pub manifest_name: String,
    pub version: String,
    pub environment: Environment,
    pub release_id: Uuid,
    pub kind: InstallationKind,
    /// Distribution of this installed release. Official values require verified publisher source.
    #[serde(default)]
    pub distribution: AppDistribution,
    pub image_id: Option<String>,
    pub source_commit: Option<String>,
    pub db_status: String,
    pub runtime_status: String,
    /// The current runtime is temporarily unavailable during replacement.
    /// Does not authorize opening a new frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_in_progress: Option<bool>,
    pub desired_state: String,
    /// Control generation of the current runtime container.
    pub generation: i64,
    pub health: Health,
    /// 0.7.0 servers send it only in the default list.
    #[serde(default)]
    pub ui: UiModule,
    /// The latest runtime job of this app and environment.
    pub last_operation: Option<LastOperation>,
    /// The release's recorded test acceptance; present only with `canManage`.
    pub acceptance: Option<AcceptanceRecord>,
    /// Pending review for the app. Only present on the dev management view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_request: Option<PromotionReview>,
    /// Latest rejection for this dev release, superseded by a new submission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_rejection: Option<String>,
    /// The most recent request was declined or withdrawn on this dev release.
    /// A later submission or a change of release supersedes this summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_promotion_request: Option<ClosedPromotionRequest>,
    /// Dev management console only. Present when the latest request is approved
    /// for this release. Only the submitter receives migration diagnostics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_outcome: Option<PromotionOutcome>,
    /// The company switch stops use of this app (0.7.0 servers: runtime management list only).
    #[serde(default)]
    pub app_disabled: bool,
    /// The portal can open this app, including in administrator inspection mode.
    #[serde(default)]
    pub can_open: bool,
    /// Offers the core's read-only administrator viewer in the matching portal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_inspect: bool,
    /// Only the core viewer is available. Do not start the app or its panels.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inspection_only: bool,
    /// Runtime management read on this installation.
    pub can_manage: bool,
    /// A promotion request on the app's prod environment would be admitted.
    pub can_promote: bool,
    /// Side-panel screens the release declares (`panels` in its manifest).
    #[serde(default)]
    pub panels: Vec<InstallationPanel>,
}

/// A side-panel screen of an installation's release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallationPanel {
    pub id: String,
    pub title: String,
    /// App-relative path of the panel screen.
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstallationKind {
    DockerApp,
    ValidationFixture,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AppDistribution {
    DefaultOfficial,
    OptionalOfficial,
    #[default]
    Organization,
}

/// The latest service observation; process state stays in `runtimeStatus`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub status: HealthStatus,
    pub consecutive_failures: i32,
    pub checked_at: Option<DateTime<Utc>>,
    /// 0.7.0 servers send it only in the default list.
    #[serde(default)]
    pub error_code: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Healthy,
    Degraded,
    Unhealthy,
    NotApplicable,
    /// Not observed yet; a status this client does not know also reads as unknown.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PromotionOutcome {
    pub status: String,
    pub release_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_failure: Option<MigrationFailure>,
}

/// Where the platform loads the app's UI module.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UiModule {
    pub entry: String,
    pub export: String,
    pub contract_version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LastOperation {
    pub id: Uuid,
    /// Release selected by this job, which can differ from the installation's active release.
    #[serde(default)]
    pub release_id: Option<Uuid>,
    pub action: String,
    pub status: String,
    pub step: String,
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_failure: Option<MigrationFailure>,
    pub retryable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceRecord {
    pub recorded_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_by_name: Option<String>,
    pub note: String,
    pub checks: Vec<RecordedCheck>,
    /// The record has structured checks, not only a note (0.7.0 servers: default list only).
    #[serde(default)]
    pub structured: bool,
    pub checked_at: DateTime<Utc>,
}

/// A stored acceptance check, as the test acceptance request recorded it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedCheck {
    pub scope: String,
    pub actor: String,
    pub result: String,
    pub evidence: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallationPage {
    pub installations: Vec<Installation>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct App {
    #[serde(
        default,
        rename = "appInstanceId",
        skip_serializing_if = "Option::is_none"
    )]
    pub app_instance_id: Option<Uuid>,
    #[serde(default, rename = "appKey", skip_serializing_if = "Option::is_none")]
    pub app_key: Option<String>,
    #[serde(default, rename = "ownerSubject")]
    pub owner_subject: Option<String>,
    pub id: String,
    pub name: String,
    /// Product catalog membership, including products without an installed release.
    #[serde(default)]
    pub distribution: AppDistribution,
    /// The company's use switch applies even before the first installation.
    #[serde(default)]
    pub disabled: bool,
}

/// `GET /api/v1/apps/{app}`: the app and the installations this credential may use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AppDetail {
    pub app: App,
    pub installations: Vec<Installation>,
    /// Current management read scope, independent of whether an installation exists.
    #[serde(
        default,
        rename = "manageableEnvironments",
        skip_serializing_if = "Option::is_none"
    )]
    pub manageable_environments: Option<Vec<Environment>>,
}

/// Available only after PostgreSQL confirmed rollback of the migration batch.
/// Never expose SQL, driver messages, constraint names or business rows.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MigrationFailure {
    /// None for a deferred constraint violation detected at the batch boundary.
    pub version: Option<i64>,
    pub file_name: Option<String>,
    pub sql_state: String,
    pub rolled_back: bool,
}

/// A runtime job: the receipt of a runtime request and every job read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeJob {
    pub id: Uuid,
    /// The idempotency key the request was submitted with.
    pub request_id: String,
    pub app_id: String,
    pub environment: Environment,
    pub action: String,
    pub status: String,
    pub step: String,
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_failure: Option<MigrationFailure>,
    pub failure_class: Option<String>,
    pub retryable: bool,
    pub retry_of: Option<Uuid>,
    pub image_id: Option<String>,
    /// 0.7.0 servers send it only for a single job.
    #[serde(default)]
    pub installation_id: Option<Uuid>,
    pub release_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeJobPage {
    pub jobs: Vec<RuntimeJob>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub actor: Option<String>,
    pub actor_name: Option<String>,
    pub action: String,
    pub target: Option<String>,
    /// Current display names, separate from the immutable target identifiers.
    pub target_user_name: Option<String>,
    pub target_app_name: Option<String>,
    pub target_group_name: Option<String>,
    pub previous_group_name: Option<String>,
    /// App and environment resolved from a matching installation or runtime job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_app_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_environment: Option<Environment>,
    /// Release versions selected by the immutable request or runtime job.
    /// The action indicates whether the transition was requested or completed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_downgrade: Option<bool>,
    pub request_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    /// Pass as `cursor` to read older entries.
    pub next_cursor: Option<i64>,
}

/// A current installation with release permissions awaiting administrator approval.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminApprovalExample {
    pub app_id: String,
    pub name: String,
    pub environment: Environment,
}

/// A current installation with a runtime problem.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminRuntimeExample {
    pub app_id: String,
    pub name: String,
    pub environment: Environment,
    pub issue: AdminRuntimeIssue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AdminRuntimeIssue {
    Failed,
    RecoveryRequired,
    Unreachable,
    UnexpectedStop,
    Degraded,
    Unhealthy,
}

/// `GET /api/v1/admin/overview`: totals and independent pages of installations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminOverviewResponse {
    pub pending_registrations: i64,
    pub pending_approvals: i64,
    /// Deployment requests in the administrator's review queue, separate from permissions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_promotions: Option<i64>,
    pub runtime_issues: i64,
    pub approval_examples: Vec<AdminApprovalExample>,
    pub runtime_examples: Vec<AdminRuntimeExample>,
    /// Pass as `approvalCursor` to read the next page of pending approvals.
    pub approval_next_cursor: Option<String>,
    /// Pass as `runtimeCursor` to read the next page of runtime issues.
    pub runtime_next_cursor: Option<String>,
}

/// An administrator's account directory entry, including disabled accounts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminDirectoryUser {
    pub id: String,
    pub name: String,
    pub admin: bool,
    pub can_develop: bool,
    pub enabled: bool,
    pub primary_group_id: Option<Uuid>,
    pub primary_group_name: Option<String>,
}

/// `GET /api/v1/users/directory`: an administrator's filtered account directory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AdminUserDirectoryPage {
    pub items: Vec<AdminDirectoryUser>,
    /// Pass as `cursor` with the same filters and credential context for the next page.
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: Uuid,
    pub name: String,
    pub source: GroupSource,
    pub parent_id: Option<Uuid>,
    pub active: bool,
    /// Members now: users whose primary group it is (HR) or listed members (local).
    pub members: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GroupSource {
    Hr,
    Local,
}

/// The explicitly requested view of the app-facing directory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryKind {
    #[default]
    Users,
    Groups,
    /// Current groups of the authenticated original user, never a supplied user id.
    Memberships,
}

/// Safe display information for an active primary HR group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryGroupRef {
    pub id: Uuid,
    pub name: String,
}

/// An active user's public directory fields. No administrator or grant data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryUser {
    pub id: String,
    pub name: String,
    pub primary_group: Option<DirectoryGroupRef>,
}

/// An active group suitable for selection or current membership checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryGroup {
    pub id: Uuid,
    pub name: String,
    pub source: GroupSource,
}

/// A bounded, name/id ordered app directory page. Only the requested collection is
/// populated. Membership pages always belong to `subjectId`; selection is not an ACL.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryPage {
    pub kind: DirectoryKind,
    pub subject_id: String,
    pub installation_id: Uuid,
    pub environment: Environment,
    pub users: Vec<DirectoryUser>,
    pub groups: Vec<DirectoryGroup>,
    pub next_cursor: Option<String>,
}

/// A one-time launch of one installation's app frame (`POST /api/v1/app-frames`).
/// The portal submits `code` in a form POST to `launchUrl` inside a new iframe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppFrameLaunch {
    /// The frame this code opens; the portal renews it by this id.
    pub frame_id: Uuid,
    pub installation_id: Uuid,
    pub release_id: Uuid,
    /// The installation's own origin; never shared with another installation.
    pub frame_origin: String,
    pub launch_url: String,
    pub code: String,
    pub expires_at: DateTime<Utc>,
    /// Browser features for this frame origin, such as microphone or camera.
    /// Only supported frame:* declarations still allowed for the installation
    /// are delegated. Browser and user consent still apply (docs/APP-FRAMES.md).
    #[serde(default)]
    pub allow: Vec<String>,
}

/// A one-time renew code for an open frame (`POST /api/v1/app-frames/{id}/renew`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppFrameRenewal {
    pub code: String,
    pub expires_at: DateTime<Utc>,
}

/// A frame's new API token (`POST /_miy/renew` on the frame origin).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppFrameToken {
    pub token: String,
    pub token_expires_at: DateTime<Utc>,
}

/// The app location inside its base path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FrameLocation {
    pub pathname: String,
    pub search: String,
    pub hash: String,
}

/// A person's theme choice. `System` follows the browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// Display languages the platform offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Locale {
    #[default]
    #[serde(rename = "ko-KR")]
    KoKr,
    #[serde(rename = "en-US")]
    EnUs,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DateFormat {
    #[default]
    Korean,
    Iso,
    Us,
    European,
    Locale,
}

/// A person's own settings: `preferences` of `GET /api/v1/me` and the answer of
/// `PATCH /api/v1/me/preferences`. Presentation only, never an access input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub theme: ThemePreference,
    pub locale: Locale,
    /// IANA time zone name.
    pub time_zone: String,
    pub date_format: DateFormat,
    pub job_title: Option<String>,
    /// App IDs pinned to the launcher, in display order.
    pub pinned_apps: Vec<String>,
    /// Side panels pinned to the header as `appId/panelId`, in display order.
    pub pinned_panels: Vec<String>,
}

/// One of the signed-in person's live browser sessions (`GET /api/v1/me/sessions`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSession {
    pub id: Uuid,
    /// `portal`, `dev_portal` or `console`.
    pub surface: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// Updated at most once a minute.
    pub last_seen_at: Option<DateTime<Utc>>,
    pub user_agent: Option<String>,
    /// Unexpired apps and panels, including pending launches, held by this session.
    pub active_frame_count: i64,
    /// The session this request was made with.
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BrowserSessionPage {
    pub items: Vec<BrowserSession>,
}

/// One launcher category with its apps in display order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LauncherCategory {
    pub id: Uuid,
    pub title: String,
    /// Launcher icon name chosen by the administrator.
    pub icon_key: String,
    pub position: u32,
    pub app_ids: Vec<String>,
    pub updated_at: DateTime<Utc>,
}

/// `GET /api/v1/launcher/categories` and the answer of every category change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LauncherCategoryPage {
    pub categories: Vec<LauncherCategory>,
    /// Compare before replacing the whole arrangement.
    pub revision: String,
}

/// The answer of a notification publish (and of its request ID lookup).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPublished {
    pub request_id: Uuid,
    /// How many recipients received it; who was left out is not disclosed.
    pub accepted: u32,
}

/// One notification in the signed-in person's inbox of this environment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationItem {
    pub id: Uuid,
    pub installation_id: Uuid,
    pub app_id: String,
    pub app_name: String,
    pub kind: String,
    pub group_key: String,
    /// Display text only; render as text.
    pub title: String,
    /// App-relative destination, opened in the app's frame.
    pub path: String,
    pub resource_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub read_at: Option<DateTime<Utc>>,
}

/// `GET /api/v1/notifications`: newest first, with the unread count.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPage {
    pub items: Vec<NotificationItem>,
    pub unread: u64,
    pub next_cursor: Option<String>,
}

/// One kind of an app the person turned off; `*` is every kind of that app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationMute {
    pub app_id: String,
    pub kind: String,
}

/// `GET`/`PUT /api/v1/notifications/settings`; a PUT replaces the whole list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationSettings {
    pub mutes: Vec<NotificationMute>,
}

/// One line of a home summary card (display text only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HomeCardItem {
    pub title: String,
    pub subtitle: Option<String>,
    /// App-relative destination opened in the app's frame.
    pub path: Option<String>,
    pub at: Option<DateTime<Utc>>,
}

/// An app's summary card on the portal home. `status` is `ok`, or
/// `unavailable` when the app did not answer in time (shown as "가져오지 못함").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HomeCard {
    pub installation_id: Uuid,
    pub app_id: String,
    pub app_name: String,
    pub status: String,
    pub title: Option<String>,
    pub count: Option<u32>,
    pub items: Vec<HomeCardItem>,
}

/// `GET /api/v1/home/cards`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HomeCardPage {
    pub cards: Vec<HomeCard>,
}

/// A document, PMS space or task the caller recently viewed and may still open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecentWorkItem {
    pub installation_id: Uuid,
    pub title: String,
    pub path: String,
    pub at: DateTime<Utc>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecentWorkPage {
    pub apps: Vec<Uuid>,
    pub items: Vec<RecentWorkItem>,
    /// Installations whose home summary card lists the same visits as `items`;
    /// the home shows them once, here.
    #[serde(default)]
    pub covered_home_cards: Vec<Uuid>,
}

/// One integrated search hit from an app (display text only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchItem {
    pub title: String,
    pub snippet: Option<String>,
    /// App-relative destination opened in the app's frame.
    pub path: Option<String>,
    pub at: Option<DateTime<Utc>>,
    /// The app's own label for the kind of thing (for example "일정").
    pub kind: Option<String>,
}

/// One app's part of an integrated search. `status` is `ok`, or `unavailable`
/// when the app did not answer in time (shown as "가져오지 못함").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchGroup {
    pub installation_id: Uuid,
    pub app_id: String,
    pub app_name: String,
    pub status: String,
    pub items: Vec<SearchItem>,
}

/// `GET /api/v1/search?q=`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SearchPage {
    pub query: String,
    pub groups: Vec<SearchGroup>,
}

/// Display settings passed from the portal to an app frame. They decide how
/// things look and read; they are never an input to an access decision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FrameSettings {
    pub theme: ThemePreference,
    pub locale: Locale,
    /// IANA time zone name. The reader falls back when it does not know the zone.
    pub time_zone: String,
    pub date_format: DateFormat,
}

impl Default for FrameSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::default(),
            locale: Locale::default(),
            time_zone: "Asia/Seoul".into(),
            date_format: DateFormat::default(),
        }
    }
}

/// What the frame document carries for the platform frame runtime
/// (`<script id="miy-frame-bootstrap" type="application/json">`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FrameBootstrap {
    /// Bridge protocol, `miy.frame/v1`.
    pub protocol: String,
    pub frame_id: Uuid,
    pub installation_id: Uuid,
    pub app_id: String,
    pub release_id: Uuid,
    pub environment: Environment,
    /// The only window the frame talks to.
    pub parent_origin: String,
    pub base_path: String,
    pub location: FrameLocation,
    pub token: String,
    pub token_expires_at: DateTime<Utc>,
    /// The frame session's fixed end; renewals never extend it.
    pub frame_expires_at: DateTime<Utc>,
    /// Same-origin prefix of the release UI files for this frame session.
    pub asset_base: String,
    pub module_entry: String,
    pub module_export: String,
    pub contract_version: String,
    /// Display settings at launch. Later changes arrive as `settings.changed`.
    pub settings: FrameSettings,
    /// Whether this release was built with an SDK bundle that understands
    /// display settings. The runtime keeps older apps light and Korean.
    pub settings_aware: bool,
}

/// The response types this contract publishes, by schema name.
#[cfg(test)]
pub fn schema() -> serde_json::Value {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator();
    generator.subschema_for::<Vec<Installation>>();
    generator.subschema_for::<InstallationPage>();
    generator.subschema_for::<AppDetail>();
    generator.subschema_for::<AppRegistrationInput>();
    generator.subschema_for::<PreviewContext>();
    generator.subschema_for::<RuntimeJobPage>();
    generator.subschema_for::<AuditPage>();
    generator.subschema_for::<AdminOverviewResponse>();
    generator.subschema_for::<AdminUserDirectoryPage>();
    generator.subschema_for::<Vec<Group>>();
    generator.subschema_for::<DirectoryPage>();
    generator.subschema_for::<crate::storage_contract::StoredFile>();
    generator.subschema_for::<crate::storage_contract::ReserveFile>();
    generator.subschema_for::<crate::storage_contract::AttachFile>();
    generator.subschema_for::<crate::storage_contract::DetachFile>();
    generator.subschema_for::<AppFrameLaunch>();
    generator.subschema_for::<AppFrameRenewal>();
    generator.subschema_for::<AppFrameToken>();
    generator.subschema_for::<FrameBootstrap>();
    generator.subschema_for::<Preferences>();
    generator.subschema_for::<BrowserSessionPage>();
    generator.subschema_for::<LauncherCategoryPage>();
    generator.subschema_for::<NotificationPublished>();
    generator.subschema_for::<NotificationPage>();
    generator.subschema_for::<NotificationSettings>();
    generator.subschema_for::<HomeCardPage>();
    generator.subschema_for::<RecentWorkPage>();
    generator.subschema_for::<SearchPage>();
    serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "miy API v1 responses",
        "description": "Generated from crates/miy/src/api_contract.rs; do not edit.",
        "$defs": generator.take_definitions(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMITTED: &str = include_str!("../../../contracts/api-v1.schema.json");

    /// `contracts/api-v1.schema.json` is generated from these types. Set
    /// MIY_WRITE_API_SCHEMA=1 to rewrite it, then run `node scripts/api-types.mjs`.
    #[test]
    fn committed_schema_matches_the_types() {
        let generated = format!("{}\n", serde_json::to_string_pretty(&schema()).unwrap());
        if std::env::var_os("MIY_WRITE_API_SCHEMA").is_some() {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../contracts/api-v1.schema.json");
            std::fs::write(path, &generated).unwrap();
            return;
        }
        assert!(
            generated == COMMITTED,
            "contracts/api-v1.schema.json is stale: run MIY_WRITE_API_SCHEMA=1 cargo test api_contract, then node scripts/api-types.mjs"
        );
    }

    /// Clients read newer servers: unknown fields and health states are accepted.
    #[test]
    fn readers_accept_fields_and_states_they_do_not_know() {
        let job = serde_json::json!({
            "id": Uuid::nil(), "requestId": "r", "appId": "a", "environment": "dev",
            "action": "start", "status": "queued", "step": "queued", "errorCode": null,
            "failureClass": null, "retryable": false, "retryOf": null, "imageId": null,
            "installationId": null, "releaseId": null, "createdAt": "2026-11-05T00:00:00Z",
            "addedLater": {"any": "shape"},
        });
        assert_eq!(
            serde_json::from_value::<RuntimeJob>(job).unwrap().status,
            "queued"
        );
        let health: Health = serde_json::from_value(serde_json::json!({
            "status": "recovering", "consecutiveFailures": 0, "checkedAt": null, "errorCode": null,
        }))
        .unwrap();
        assert_eq!(health.status, HealthStatus::Unknown);
    }

    /// The paged installation row of a 0.7.0 server (7b43789) reads with defaults.
    #[test]
    fn a_newer_client_reads_an_older_server() {
        let row = serde_json::json!({
            "id": Uuid::nil(), "appId": "a", "name": "A", "environment": "prod",
            "releaseId": Uuid::nil(), "imageId": null, "sourceCommit": null, "version": "1.0.0",
            "manifestName": "A", "kind": "docker_app", "canPromote": false, "lastOperation": null,
            "generation": 3, "dbStatus": "ready", "runtimeStatus": "running", "desiredState": "running",
            "health": {"status": "healthy", "checkedAt": null, "consecutiveFailures": 0},
            "canManage": true,
            "acceptance": {"recordedBy": "u", "note": "n", "checks": [], "checkedAt": "2026-11-03T00:00:00Z"},
        });
        let item: Installation = serde_json::from_value(row).unwrap();
        assert_eq!(item.distribution, AppDistribution::Organization);
        assert!(!item.can_open && !item.app_disabled && item.ui.entry.is_empty());
        assert!(item.health.error_code.is_none());
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClosedPromotionRequest {
    pub id: Uuid,
    pub release_id: Uuid,
    pub decision: ClosedPromotionDecision,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ClosedPromotionDecision {
    Rejected,
    Withdrawn,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PromotionReview {
    pub id: Uuid,
    pub release_id: Uuid,
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_name: Option<String>,
    pub submitted_at: DateTime<Utc>,
    pub summary: String,
}
