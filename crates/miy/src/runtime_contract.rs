//! Shared, side-effect-free runtime admission, state comparison and retry contracts.
//!
//! `generation` is the installation's control_generation, not health_generation.
//! The server must load/check a snapshot under its app/environment operation lock.
//! A worker rechecks authorization and expected state before its first mutation;
//! recovery of that same job must retain the persisted admission/check marker.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
#[cfg(any(feature = "server", test))]
use std::collections::BTreeSet;
use std::{fmt, str::FromStr};
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseEnumError(&'static str);

impl fmt::Display for ParseEnumError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid {}", self.0)
    }
}
impl std::error::Error for ParseEnumError {}

macro_rules! string_enum {
    ($name:ident { $($(#[$attribute:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum $name {
            $($(#[$attribute])* #[serde(rename = $wire)] $variant),+
        }
        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
        }
        impl FromStr for $name {
            type Err = ParseEnumError;
            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value { $($wire => Ok(Self::$variant)),+, _ => Err(ParseEnumError(stringify!($name))) }
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(self.as_str())
            }
        }
    };
}

string_enum!(Operation {
    Deploy => "deploy", Promote => "promote", Start => "start",
    Stop => "stop", Restart => "restart", Remove => "remove",
});
string_enum!(Environment { Dev => "dev", Prod => "prod" });
string_enum!(DesiredState { Running => "running", Stopped => "stopped" });
string_enum!(RuntimeStatus {
    NotDeployed => "not_deployed", Deploying => "deploying", Starting => "starting",
    Running => "running", Stopping => "stopping", Stopped => "stopped",
    Removed => "removed", Failed => "failed", Unreachable => "unreachable",
    RecoveryRequired => "recovery_required",
});
string_enum!(DbStatus {
    NotPrepared => "not_prepared", Provisioning => "provisioning",
    Ready => "ready", Failed => "failed",
});
string_enum!(JobStatus {
    Queued => "queued", Running => "running", Succeeded => "succeeded", Failed => "failed",
});
string_enum!(RetryClass {
    Never => "never",
    AfterPreflight => "after_preflight",
});
string_enum!(FailureCode {
    InvalidRequest => "invalid_request",
    AuthenticationRequired => "authentication_required",
    UserDisabled => "user_disabled",
    PermissionRevoked => "permission_revoked",
    TargetNotFound => "target_not_found",
    InvalidImageContract => "invalid_image_contract",
    InvalidArtifact => "invalid_artifact",
    MigrationFailed => "migration_failed",
    MigrationHistoryMismatch => "migration_history_mismatch",
    ImmutableReleaseConflict => "immutable_release_conflict",
    OfficialReleaseRequired => "official_release_required",
    AppHealthFailed => "app_health_failed",
    RuntimeOperationFailed => "runtime_operation_failed",
    StateChanged => "state_changed",
    OperationInProgress => "operation_in_progress",
    ActiveDevelopmentSession => "active_dev_session",
    ImageUnavailable => "image_unavailable",
    ImagePlatformMismatch => "image_platform_mismatch",
    DatabaseUnavailable => "database_unavailable",
    DatabaseNotReady => "database_not_ready",
    DatabaseArchived => "database_archived",
    InstallationRecoveryRequired => "installation_recovery_required",
    DatabasePrepareFailed => "database_prepare_failed",
    ContainerOwnershipMismatch => "container_ownership_mismatch",
    ReleaseNotAccepted => "release_not_accepted",
    ReleaseImpactBlocked => "release_impact_blocked",
    DockerUnavailable => "docker_unavailable",
    DockerTimeout => "docker_timeout",
    NetworkUnavailable => "network_unavailable",
    /// The image is not the output of this app's own succeeded server build.
    ServerBuildRequired => "server_build_required",
    RetryNotAllowed => "retry_not_allowed",
    DockerStorageLow => "docker_storage_low",
    DockerStorageUnknown => "docker_storage_unknown",
    #[serde(other)] Unknown => "unknown",
});

impl FailureCode {
    /// Existing or future persisted codes are interpreted by exact identity only.
    pub fn from_code(code: &str) -> Self {
        code.parse().unwrap_or(Self::Unknown)
    }

    pub const fn retry_class(self) -> RetryClass {
        match self {
            Self::DatabaseUnavailable
            | Self::DockerUnavailable
            | Self::DockerTimeout
            | Self::NetworkUnavailable
            | Self::DockerStorageLow
            | Self::DockerStorageUnknown => RetryClass::AfterPreflight,
            _ => RetryClass::Never,
        }
    }
}

/// A producer attaches this type at the precise failing operation. Arbitrary
/// anyhow/io/sqlx error text never grants retry permission.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeFailure {
    pub code: FailureCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_failure: Option<crate::api_contract::MigrationFailure>,
}

impl RuntimeFailure {
    pub const fn new(code: FailureCode) -> Self {
        Self {
            code,
            migration_failure: None,
        }
    }
    pub const fn code(&self) -> &'static str {
        self.code.as_str()
    }
    pub const fn retry_class(&self) -> RetryClass {
        self.code.retry_class()
    }
}
impl fmt::Display for RuntimeFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}
impl std::error::Error for RuntimeFailure {}

#[cfg(any(feature = "server", test))]
pub fn classify_failure(error: &anyhow::Error) -> RuntimeFailure {
    error
        .downcast_ref::<RuntimeFailure>()
        .cloned()
        .unwrap_or_else(|| RuntimeFailure::new(FailureCode::RuntimeOperationFailed))
}

/// This only classifies eligibility. A retry still requires a fresh permission,
/// state, target/impact confirmation and idempotency check at server admission.
pub fn can_retry(status: JobStatus, failure: &RuntimeFailure) -> bool {
    status == JobStatus::Failed && failure.retry_class() == RetryClass::AfterPreflight
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeTarget {
    pub app_id: String,
    pub environment: Environment,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightInput {
    pub target: RuntimeTarget,
    pub action: Operation,
    pub image_id: Option<String>,
    pub release_id: Option<Uuid>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstallationState {
    pub installation_id: Uuid,
    pub release_id: Uuid,
    /// Monotonic control_generation. Health observations must not advance it.
    pub generation: u64,
    pub desired_state: DesiredState,
    pub runtime_status: RuntimeStatus,
    pub db_status: DbStatus,
    pub image_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DatabaseState {
    pub database_id: Uuid,
    pub status: DbStatus,
    pub schema_generation: u64,
    pub schema_fingerprint: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExpectedState {
    pub target: RuntimeTarget,
    /// None explicitly means this target has no installation yet.
    pub installation: Option<InstallationState>,
    /// Shared database identity and SQL history are independently revisioned.
    pub database: Option<DatabaseState>,
    /// The company use switch may change while a catalog installation is being reviewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub official_app_disabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewPin>,
}

impl ExpectedState {
    /// A stopped installation of the same release may require recovery.
    /// Compare only the exact pinned release or server-built dev image.
    pub fn already_running(&self, input: &PreflightInput) -> bool {
        let Some(installed) = &self.installation else {
            return false;
        };
        if self.target != input.target
            || installed.runtime_status != RuntimeStatus::Running
            || installed.desired_state != DesiredState::Running
        {
            return false;
        }
        match (self.target.environment, input.action, input.release_id) {
            (Environment::Prod, Operation::Promote, Some(release))
            | (Environment::Dev, Operation::Deploy, Some(release)) => {
                installed.release_id == release
            }
            (Environment::Dev, Operation::Deploy, None) => {
                input.image_id.is_some() && input.image_id == installed.image_id
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewPin {
    pub digest: String,
    pub promotion_request_id: Option<Uuid>,
}

string_enum!(StateField {
    OfficialAppDisabled => "officialAppDisabled", Review => "review",
    AppId => "appId", Environment => "environment", InstallationId => "installationId",
    ReleaseId => "releaseId", Generation => "generation", DesiredState => "desiredState",
    RuntimeStatus => "runtimeStatus", DbStatus => "dbStatus", ImageId => "imageId",
    DatabaseId => "databaseId", DatabaseResourceStatus => "databaseResourceStatus",
    SchemaGeneration => "schemaGeneration", SchemaFingerprint => "schemaFingerprint",
});

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractError {
    pub code: FailureCode,
    pub field: Option<String>,
    pub changed_fields: Vec<StateField>,
}
impl ContractError {
    fn invalid(field: &str) -> Self {
        Self {
            code: FailureCode::InvalidRequest,
            field: Some(field.into()),
            changed_fields: vec![],
        }
    }
}
impl fmt::Display for ContractError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code.as_str())
    }
}
impl std::error::Error for ContractError {}

impl Operation {
    pub const fn requires_confirmation(self, environment: Environment) -> bool {
        matches!(environment, Environment::Prod) || matches!(self, Self::Remove)
    }

    #[cfg(any(feature = "server", test))]
    pub const fn desired_state(self) -> DesiredState {
        match self {
            Self::Stop | Self::Remove => DesiredState::Stopped,
            Self::Deploy | Self::Promote | Self::Start | Self::Restart => DesiredState::Running,
        }
    }
}

pub fn valid_image_id(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hash| {
        hash.len() == 64
            && hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

pub fn validate_input(input: &PreflightInput) -> Result<(), ContractError> {
    if !crate::contract::valid_id(&input.target.app_id) {
        return Err(ContractError::invalid("target.appId"));
    }
    match input.action {
        Operation::Deploy => {
            if input.target.environment != Environment::Dev {
                return Err(ContractError::invalid("target.environment"));
            }
            match (input.image_id.as_deref(), input.release_id) {
                (Some(image), None) if valid_image_id(image) => {}
                (None, Some(id)) if !id.is_nil() => {}
                (_, Some(_)) => return Err(ContractError::invalid("releaseId")),
                _ => return Err(ContractError::invalid("imageId")),
            }
        }
        Operation::Promote => {
            if input.target.environment != Environment::Prod {
                return Err(ContractError::invalid("target.environment"));
            }
            if !input.release_id.is_some_and(|id| !id.is_nil()) {
                return Err(ContractError::invalid("releaseId"));
            }
            if input.image_id.is_some() {
                return Err(ContractError::invalid("imageId"));
            }
        }
        _ => {
            if input.image_id.is_some() {
                return Err(ContractError::invalid("imageId"));
            }
            if input.release_id.is_some() {
                return Err(ContractError::invalid("releaseId"));
            }
        }
    }
    Ok(())
}

pub fn validate_state(state: &ExpectedState) -> Result<(), ContractError> {
    if !crate::contract::valid_id(&state.target.app_id) {
        return Err(ContractError::invalid("target.appId"));
    }
    if let Some(database) = &state.database
        && (database.database_id.is_nil()
            || database.schema_generation > i64::MAX as u64
            || database.schema_fingerprint.as_ref().is_some_and(|value| {
                value.len() != 64 || !value.bytes().all(|c| c.is_ascii_hexdigit())
            }))
    {
        return Err(ContractError::invalid("database"));
    }
    if let Some(installation) = &state.installation {
        if installation.installation_id.is_nil() || installation.release_id.is_nil() {
            return Err(ContractError::invalid("installation"));
        }
        if installation.generation > i64::MAX as u64 {
            return Err(ContractError::invalid("installation.generation"));
        }
        if installation
            .image_id
            .as_deref()
            .is_some_and(|id| !valid_image_id(id))
        {
            return Err(ContractError::invalid("installation.imageId"));
        }
    }
    Ok(())
}

#[cfg(any(feature = "server", test))]
pub fn compare_expected(
    expected: &ExpectedState,
    current: &ExpectedState,
) -> Result<(), ContractError> {
    validate_state(expected)?;
    validate_state(current)?;
    let mut changed_fields = vec![];
    if expected.target.app_id != current.target.app_id {
        changed_fields.push(StateField::AppId);
    }
    if expected.target.environment != current.target.environment {
        changed_fields.push(StateField::Environment);
    }
    if expected.review != current.review {
        changed_fields.push(StateField::Review);
    }
    if expected.official_app_disabled != current.official_app_disabled {
        changed_fields.push(StateField::OfficialAppDisabled);
    }
    match (&expected.database, &current.database) {
        (None, None) => {}
        (Some(before), Some(after)) => {
            for (changed, field) in [
                (
                    before.database_id != after.database_id,
                    StateField::DatabaseId,
                ),
                (
                    before.status != after.status,
                    StateField::DatabaseResourceStatus,
                ),
                (
                    before.schema_generation != after.schema_generation,
                    StateField::SchemaGeneration,
                ),
                (
                    before.schema_fingerprint != after.schema_fingerprint,
                    StateField::SchemaFingerprint,
                ),
            ] {
                if changed {
                    changed_fields.push(field);
                }
            }
        }
        _ => changed_fields.push(StateField::DatabaseId),
    }
    match (&expected.installation, &current.installation) {
        (None, None) => {}
        (Some(before), Some(after)) => {
            for (changed, field) in [
                (
                    before.installation_id != after.installation_id,
                    StateField::InstallationId,
                ),
                (before.release_id != after.release_id, StateField::ReleaseId),
                (
                    before.generation != after.generation,
                    StateField::Generation,
                ),
                (
                    before.desired_state != after.desired_state,
                    StateField::DesiredState,
                ),
                (
                    before.runtime_status != after.runtime_status,
                    StateField::RuntimeStatus,
                ),
                (before.db_status != after.db_status, StateField::DbStatus),
                (before.image_id != after.image_id, StateField::ImageId),
            ] {
                if changed {
                    changed_fields.push(field);
                }
            }
        }
        _ => changed_fields.push(StateField::InstallationId),
    }
    if changed_fields.is_empty() {
        Ok(())
    } else {
        Err(ContractError {
            code: FailureCode::StateChanged,
            field: None,
            changed_fields,
        })
    }
}

pub const OFFICIAL_RELEASE_GUIDANCE: &str = "The --release option requires a registered official release for this app. For a project build, check out the intended commit, run miy app build, then use miy app deploy --environment dev --dry-run without --release.";

string_enum!(CheckName {
    Input => "input", Target => "target", Authorization => "authorization",
    PendingOperation => "pendingOperation", CurrentState => "currentState",
    Database => "database", Image => "image", ImagePlatform => "imagePlatform",
    ReleaseImpact => "releaseImpact", ReleaseAcceptance => "releaseAcceptance", OfficialRelease => "officialRelease", ContainerOwnership => "containerOwnership",
    MigrationCompatibility => "migrationCompatibility",
});
string_enum!(CheckStatus { Passed => "passed", Failed => "failed", NotChecked => "not_checked" });

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightCheck {
    pub name: CheckName,
    pub status: CheckStatus,
    pub code: Option<FailureCode>,
    pub reason: Option<String>,
}
/// Only known check/code pairs provide a public explanation. Do not expose
/// database errors, identifiers from another app or private acceptance data.
pub const fn failure_guidance(name: CheckName, code: FailureCode) -> Option<&'static str> {
    match (name, code) {
        (CheckName::OfficialRelease, FailureCode::OfficialReleaseRequired) => {
            Some(OFFICIAL_RELEASE_GUIDANCE)
        }
        (CheckName::ReleaseAcceptance, FailureCode::ReleaseNotAccepted) => Some(
            "Check the release ID for this app. Promotion requires passing evidence on the current dev schema or a previous production run with matching database history.",
        ),
        (CheckName::ReleaseImpact, FailureCode::ReleaseImpactBlocked) => Some(
            "Production review is blocked. Check the request, the development test evidence and the company app setting.",
        ),
        (CheckName::Image, FailureCode::ImmutableReleaseConflict) => Some(
            "This version already has a different image or official release identity. Compare the deployed commit with your checkout using miy app status --environment dev. Incorporate current changes before increasing the version, committing and running miy app build.",
        ),
        (CheckName::Image, FailureCode::ServerBuildRequired) => Some(
            "The server runs only images it built itself. Run miy app build, deploy that build to dev and accept it before promoting.",
        ),
        _ => None,
    }
}

/// A release that cannot be promoted also fails the general impact check.
/// Lead with the actionable cause regardless of the wire order.
pub fn primary_guidance(
    failures: impl IntoIterator<Item = (CheckName, FailureCode)>,
) -> Option<&'static str> {
    failures
        .into_iter()
        .filter_map(|(name, code)| failure_guidance(name, code).map(|reason| (name, reason)))
        .min_by_key(|(name, _)| *name == CheckName::ReleaseImpact)
        .map(|(_, reason)| reason)
}

#[cfg(any(feature = "server", test))]
impl PreflightCheck {
    pub const fn passed(name: CheckName) -> Self {
        Self {
            name,
            status: CheckStatus::Passed,
            code: None,
            reason: None,
        }
    }
    pub fn failed(name: CheckName, code: FailureCode) -> Self {
        let reason = failure_guidance(name, code).map(str::to_owned);
        Self {
            name,
            status: CheckStatus::Failed,
            code: Some(code),
            reason,
        }
    }
    pub fn not_checked(name: CheckName, reason: impl Into<String>) -> Self {
        Self {
            name,
            status: CheckStatus::NotChecked,
            code: None,
            reason: Some(reason.into()),
        }
    }
    fn valid(&self) -> bool {
        match self.status {
            CheckStatus::Passed => self.code.is_none() && self.reason.is_none(),
            // A failure only carries the fixed guidance for its typed code.
            CheckStatus::Failed => self
                .code
                .is_some_and(|code| *self == Self::failed(self.name, code)),
            CheckStatus::NotChecked => {
                self.code.is_none()
                    && self
                        .reason
                        .as_deref()
                        .is_some_and(|reason| !reason.trim().is_empty() && reason.len() <= 512)
            }
        }
    }
}

string_enum!(PlannedChange {
    CreateInstallation => "create_installation", ReplaceRelease => "replace_release",
    ApplyMigrations => "apply_migrations", StartRuntime => "start_runtime",
    StopRuntime => "stop_runtime", RestartRuntime => "restart_runtime", RemoveRuntime => "remove_runtime",
});

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OfficialPromotion {
    pub version: String,
    pub source_commit: String,
    pub archive_sha256: String,
    pub structured_acceptance: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreflightResult {
    pub input: PreflightInput,
    /// The CLI binds a reviewed job retry to the selected failed job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<uuid::Uuid>,
    pub expected_state: ExpectedState,
    pub can_submit: bool,
    pub fully_checked: bool,
    pub requires_confirmation: bool,
    pub preserves_database: bool,
    pub desired_state: DesiredState,
    pub changes: Vec<PlannedChange>,
    pub checks: Vec<PreflightCheck>,
    /// Publisher pin for this accepted prod promotion. The approver can verify
    /// the release without access to the dev installation or its test notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub official_release: Option<OfficialPromotion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_impact: Option<serde_json::Value>,
}

/// Produce a plan without I/O or mutations. Caller-supplied checks are trusted
/// server observations, never check results accepted from a CLI request.
#[cfg(any(feature = "server", test))]
pub fn preflight(
    input: &PreflightInput,
    current: &ExpectedState,
    external_checks: Vec<PreflightCheck>,
) -> Result<PreflightResult, ContractError> {
    validate_input(input)?;
    validate_state(current)?;
    if input.target != current.target {
        return Err(ContractError::invalid("target"));
    }
    let mut names = BTreeSet::new();
    for check in &external_checks {
        if !check.valid()
            || matches!(
                check.name,
                CheckName::Input | CheckName::CurrentState | CheckName::Database
            )
            || !names.insert(check.name)
        {
            return Err(ContractError::invalid("checks"));
        }
    }
    let mut checks = external_checks;
    checks.push(PreflightCheck::passed(CheckName::Input));
    let control = !matches!(input.action, Operation::Deploy | Operation::Promote);
    let state_failure = match &current.installation {
        None if control => Some(FailureCode::TargetNotFound),
        Some(state)
            if state.runtime_status == RuntimeStatus::RecoveryRequired
                && control
                && input.action != Operation::Remove =>
        {
            Some(FailureCode::InstallationRecoveryRequired)
        }
        Some(state)
            if matches!(
                state.runtime_status,
                RuntimeStatus::Deploying | RuntimeStatus::Starting | RuntimeStatus::Stopping
            ) =>
        {
            Some(FailureCode::OperationInProgress)
        }
        Some(state)
            if control
                && (state.runtime_status == RuntimeStatus::NotDeployed
                    || (state.runtime_status == RuntimeStatus::Removed
                        && input.action != Operation::Remove)
                    || state.image_id.is_none()) =>
        {
            Some(FailureCode::ImageUnavailable)
        }
        _ => None,
    };
    checks.push(match state_failure {
        Some(code) => PreflightCheck::failed(CheckName::CurrentState, code),
        None => PreflightCheck::passed(CheckName::CurrentState),
    });
    if matches!(input.action, Operation::Start | Operation::Restart) {
        checks.push(
            if current
                .installation
                .as_ref()
                .is_some_and(|state| state.db_status == DbStatus::Ready)
            {
                PreflightCheck::passed(CheckName::Database)
            } else {
                PreflightCheck::failed(CheckName::Database, FailureCode::DatabaseNotReady)
            },
        );
    }
    for (name, reason) in [
        (
            CheckName::Target,
            "The server must verify that the target app exists.",
        ),
        (
            CheckName::Authorization,
            "The server must verify the current user's management permission.",
        ),
        (
            CheckName::PendingOperation,
            "The server must check the app/environment operation queue under its lock.",
        ),
    ] {
        if !names.contains(&name) {
            checks.push(PreflightCheck::not_checked(name, reason));
        }
    }
    if input.action == Operation::Promote && !names.contains(&CheckName::ReleaseAcceptance) {
        checks.push(PreflightCheck::not_checked(
            CheckName::ReleaseAcceptance,
            "The server must verify that this exact release was accepted in dev.",
        ));
    }
    if !control {
        for (name, reason) in [
            (
                CheckName::Image,
                "The worker must verify the immutable image and its app ownership.",
            ),
            (
                CheckName::ImagePlatform,
                "The image platform must match the deployment server.",
            ),
            (
                CheckName::MigrationCompatibility,
                "The worker must validate migration history before applying changes.",
            ),
        ] {
            if !names.contains(&name) {
                checks.push(PreflightCheck::not_checked(name, reason));
            }
        }
    }
    if current
        .installation
        .as_ref()
        .is_some_and(|state| state.image_id.is_some())
        && !names.contains(&CheckName::ContainerOwnership)
    {
        checks.push(PreflightCheck::not_checked(
            CheckName::ContainerOwnership,
            "The worker must verify the current container's ownership and execution generation.",
        ));
    }
    checks.sort_by_key(|check| check.name);
    let mut required = vec![
        CheckName::Target,
        CheckName::Authorization,
        CheckName::PendingOperation,
    ];
    if input.action == Operation::Promote {
        required.push(CheckName::ReleaseAcceptance);
    } else if input.action == Operation::Deploy && input.release_id.is_some() {
        required.push(CheckName::OfficialRelease);
    }
    let can_submit = !checks
        .iter()
        .any(|check| check.status == CheckStatus::Failed)
        && required.iter().all(|name| {
            checks
                .iter()
                .any(|check| check.name == *name && check.status == CheckStatus::Passed)
        });
    let changes = match input.action {
        Operation::Deploy | Operation::Promote => {
            let mut changes = vec![];
            if current.installation.is_none() {
                changes.push(PlannedChange::CreateInstallation);
            } else {
                changes.push(PlannedChange::StopRuntime);
            }
            changes.extend([
                PlannedChange::ReplaceRelease,
                PlannedChange::ApplyMigrations,
                PlannedChange::StartRuntime,
            ]);
            changes
        }
        Operation::Start => vec![PlannedChange::StartRuntime],
        Operation::Stop => vec![PlannedChange::StopRuntime],
        Operation::Restart => vec![PlannedChange::RestartRuntime],
        Operation::Remove => vec![PlannedChange::StopRuntime, PlannedChange::RemoveRuntime],
    };
    Ok(PreflightResult {
        retry_of: None,
        official_release: None,
        release_impact: None,
        input: input.clone(),
        expected_state: current.clone(),
        can_submit,
        fully_checked: checks
            .iter()
            .all(|check| check.status == CheckStatus::Passed),
        requires_confirmation: input.action.requires_confirmation(input.target.environment),
        preserves_database: true,
        desired_state: input.action.desired_state(),
        changes,
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn image() -> String {
        format!("sha256:{}", "a".repeat(64))
    }
    fn target(environment: Environment) -> RuntimeTarget {
        RuntimeTarget {
            app_id: "test-app".into(),
            environment,
        }
    }
    fn current() -> ExpectedState {
        ExpectedState {
            target: target(Environment::Dev),
            official_app_disabled: None,
            review: None,
            database: None,
            installation: Some(InstallationState {
                installation_id: Uuid::from_u128(1),
                release_id: Uuid::from_u128(2),
                generation: 3,
                desired_state: DesiredState::Running,
                runtime_status: RuntimeStatus::Running,
                db_status: DbStatus::Ready,
                image_id: Some(image()),
            }),
        }
    }
    fn input(action: Operation, environment: Environment) -> PreflightInput {
        PreflightInput {
            target: target(environment),
            action,
            image_id: (action == Operation::Deploy).then(image),
            release_id: (action == Operation::Promote).then(|| Uuid::from_u128(2)),
        }
    }
    #[test]
    fn same_image_warning_requires_a_live_matching_dev_target() {
        let mut snapshot = current();
        let mut deploy = input(Operation::Deploy, Environment::Dev);
        assert!(snapshot.already_running(&deploy));
        deploy.image_id = Some(format!("sha256:{}", "b".repeat(64)));
        assert!(!snapshot.already_running(&deploy));
        deploy.image_id = None;
        snapshot.installation.as_mut().unwrap().image_id = None;
        assert!(!snapshot.already_running(&deploy));
        deploy.release_id = Some(Uuid::from_u128(2));
        assert!(snapshot.already_running(&deploy));
        snapshot.installation.as_mut().unwrap().desired_state = DesiredState::Stopped;
        assert!(!snapshot.already_running(&deploy));
    }

    #[test]
    fn same_release_warning_requires_a_live_matching_production_target() {
        let mut snapshot = current();
        let mut promote = input(Operation::Promote, Environment::Prod);
        assert!(!snapshot.already_running(&promote));
        snapshot.target = promote.target.clone();
        assert!(snapshot.already_running(&promote));
        assert!(!snapshot.already_running(&input(Operation::Restart, Environment::Prod)));
        promote.release_id = Some(Uuid::from_u128(3));
        assert!(!snapshot.already_running(&promote));
        promote.release_id = Some(Uuid::from_u128(2));
        snapshot.installation.as_mut().unwrap().runtime_status = RuntimeStatus::Stopped;
        assert!(!snapshot.already_running(&promote));
        snapshot.installation = None;
        assert!(!snapshot.already_running(&promote));
    }

    fn authorized() -> Vec<PreflightCheck> {
        [
            CheckName::Target,
            CheckName::Authorization,
            CheckName::PendingOperation,
        ]
        .map(PreflightCheck::passed)
        .into()
    }

    #[test]
    fn action_inputs_enforce_dev_deploy_and_exact_release_promotion() {
        for action in [
            Operation::Deploy,
            Operation::Promote,
            Operation::Start,
            Operation::Stop,
            Operation::Restart,
            Operation::Remove,
        ] {
            let environment = if action == Operation::Promote {
                Environment::Prod
            } else {
                Environment::Dev
            };
            assert!(validate_input(&input(action, environment)).is_ok());
        }
        assert!(validate_input(&input(Operation::Deploy, Environment::Prod)).is_err());
        assert!(validate_input(&input(Operation::Promote, Environment::Dev)).is_err());
        let mut promote = input(Operation::Promote, Environment::Prod);
        promote.image_id = Some(image());
        assert_eq!(
            validate_input(&promote).unwrap_err().field.as_deref(),
            Some("imageId")
        );
        let mut deploy = input(Operation::Deploy, Environment::Dev);
        deploy.image_id = Some(format!("sha256:{}", "A".repeat(64)));
        assert!(validate_input(&deploy).is_err());
        deploy.release_id = Some(Uuid::from_u128(42));
        deploy.image_id = Some(image());
        assert!(validate_input(&deploy).is_err());
        deploy.image_id = None;
        assert!(validate_input(&deploy).is_ok());
        deploy.release_id = Some(Uuid::nil());
        assert!(validate_input(&deploy).is_err());
        let mut control = input(Operation::Start, Environment::Dev);
        control.release_id = Some(Uuid::from_u128(9));
        assert!(validate_input(&control).is_err());
    }

    #[test]
    fn expected_state_detects_aba_restart_and_every_admission_field() {
        let expected = current();
        assert!(compare_expected(&expected, &expected).is_ok());
        type StateMutation = fn(&mut ExpectedState);
        let mutations: &[(StateField, StateMutation)] = &[
            (StateField::AppId, |state| {
                state.target.app_id = "other-app".into()
            }),
            (StateField::Environment, |state| {
                state.target.environment = Environment::Prod
            }),
            (StateField::InstallationId, |state| {
                state.installation.as_mut().unwrap().installation_id = Uuid::from_u128(8)
            }),
            (StateField::ReleaseId, |state| {
                state.installation.as_mut().unwrap().release_id = Uuid::from_u128(8)
            }),
            (StateField::Generation, |state| {
                state.installation.as_mut().unwrap().generation += 1
            }),
            (StateField::DesiredState, |state| {
                state.installation.as_mut().unwrap().desired_state = DesiredState::Stopped
            }),
            (StateField::RuntimeStatus, |state| {
                state.installation.as_mut().unwrap().runtime_status = RuntimeStatus::Stopped
            }),
            (StateField::DbStatus, |state| {
                state.installation.as_mut().unwrap().db_status = DbStatus::Failed
            }),
            (StateField::ImageId, |state| {
                state.installation.as_mut().unwrap().image_id =
                    Some(format!("sha256:{}", "b".repeat(64)))
            }),
        ];
        for (field, mutate) in mutations {
            let mut changed = expected.clone();
            mutate(&mut changed);
            let error = compare_expected(&expected, &changed).unwrap_err();
            assert_eq!(error.code, FailureCode::StateChanged);
            assert_eq!(error.changed_fields, vec![*field]);
        }
        let absent = ExpectedState {
            target: expected.target.clone(),
            official_app_disabled: None,
            review: None,
            installation: None,
            database: None,
        };
        assert!(compare_expected(&absent, &absent).is_ok());
        assert!(compare_expected(&absent, &expected).is_err());
        assert!(compare_expected(&expected, &absent).is_err());
        let mut allowed = absent.clone();
        allowed.official_app_disabled = Some(false);
        let mut disabled = allowed.clone();
        disabled.official_app_disabled = Some(true);
        assert_eq!(
            compare_expected(&allowed, &disabled)
                .unwrap_err()
                .changed_fields,
            vec![StateField::OfficialAppDisabled]
        );
    }

    #[test]
    fn schema_changes_invalidate_a_preflight_without_a_runtime_change() {
        let mut before = current();
        before.database = Some(DatabaseState {
            database_id: Uuid::from_u128(9),
            status: DbStatus::Ready,
            schema_generation: 1,
            schema_fingerprint: Some("a".repeat(64)),
        });
        let mut after = before.clone();
        after.database.as_mut().unwrap().schema_generation += 1;
        after.database.as_mut().unwrap().schema_fingerprint = Some("b".repeat(64));
        let error = compare_expected(&before, &after).unwrap_err();
        assert_eq!(
            error.changed_fields,
            vec![StateField::SchemaGeneration, StateField::SchemaFingerprint]
        );
    }

    #[test]
    fn snapshot_validation_rejects_impossible_identifiers_and_generations() {
        let mut snapshot = current();
        snapshot.installation.as_mut().unwrap().generation = i64::MAX as u64 + 1;
        assert_eq!(
            validate_state(&snapshot).unwrap_err().field.as_deref(),
            Some("installation.generation")
        );
        snapshot.installation.as_mut().unwrap().generation = 0;
        assert!(validate_state(&snapshot).is_ok());
        snapshot.installation.as_mut().unwrap().release_id = Uuid::nil();
        assert!(validate_state(&snapshot).is_err());
        let mut value = serde_json::to_value(current()).unwrap();
        value["installation"]["generation"] = json!(-1);
        assert!(serde_json::from_value::<ExpectedState>(value).is_err());
    }

    #[test]
    fn redeploy_of_stopped_installation_keeps_existing_start_after_deploy_policy() {
        let mut snapshot = current();
        snapshot.installation.as_mut().unwrap().desired_state = DesiredState::Stopped;
        snapshot.installation.as_mut().unwrap().runtime_status = RuntimeStatus::Stopped;
        let plan = preflight(
            &input(Operation::Deploy, Environment::Dev),
            &snapshot,
            authorized(),
        )
        .unwrap();
        assert!(plan.can_submit);
        assert_eq!(plan.desired_state, DesiredState::Running);
        assert_eq!(plan.changes.last(), Some(&PlannedChange::StartRuntime));
        assert_eq!(plan.expected_state, snapshot);
    }

    #[test]
    fn official_release_refusal_includes_fixed_guidance_and_cannot_submit() {
        let mut request = input(Operation::Deploy, Environment::Dev);
        request.image_id = None;
        request.release_id = Some(Uuid::from_u128(23));
        let mut checks = authorized();
        checks.push(PreflightCheck::failed(
            CheckName::OfficialRelease,
            FailureCode::OfficialReleaseRequired,
        ));
        let plan = preflight(&request, &current(), checks.clone()).unwrap();
        assert!(!plan.can_submit);
        let check = plan
            .checks
            .iter()
            .find(|c| c.name == CheckName::OfficialRelease)
            .unwrap();
        assert_eq!(check.status, CheckStatus::Failed);
        assert_eq!(check.reason.as_deref(), Some(OFFICIAL_RELEASE_GUIDANCE));
        checks.last_mut().unwrap().reason = Some("arbitrary message".to_owned());
        assert!(preflight(&request, &current(), checks.clone()).is_err());
        let check = checks.last_mut().unwrap();
        check.name = CheckName::Image;
        check.reason = Some(OFFICIAL_RELEASE_GUIDANCE.to_owned());
        assert!(preflight(&request, &current(), checks).is_err());
    }

    #[test]
    fn preflight_requires_authority_and_queue_checks_without_pretending_worker_checks_ran() {
        let snapshot = current();
        let request = input(Operation::Deploy, Environment::Dev);
        let unchecked = preflight(&request, &snapshot, vec![]).unwrap();
        assert!(!unchecked.can_submit);
        assert!(!unchecked.fully_checked);
        let plan = preflight(&request, &snapshot, authorized()).unwrap();
        assert!(plan.can_submit);
        assert!(!plan.fully_checked);
        assert_eq!(plan.expected_state, snapshot);
        assert_eq!(plan.input, request);
        assert!(plan.preserves_database);
        assert_eq!(plan.desired_state, DesiredState::Running);
        assert!(
            plan.checks
                .iter()
                .any(|check| check.name == CheckName::MigrationCompatibility
                    && check.status == CheckStatus::NotChecked
                    && check.reason.is_some())
        );
        let mut denied = authorized();
        denied[1] =
            PreflightCheck::failed(CheckName::Authorization, FailureCode::PermissionRevoked);
        assert!(!preflight(&request, &snapshot, denied).unwrap().can_submit);
        let mut busy = authorized();
        busy[2] = PreflightCheck::failed(
            CheckName::PendingOperation,
            FailureCode::OperationInProgress,
        );
        assert!(!preflight(&request, &snapshot, busy).unwrap().can_submit);
    }

    #[test]
    fn recovery_required_allows_forward_deployment_or_removal() {
        let mut snapshot = current();
        snapshot.installation.as_mut().unwrap().runtime_status = RuntimeStatus::RecoveryRequired;
        for (action, permitted) in [
            (Operation::Start, false),
            (Operation::Restart, false),
            (Operation::Stop, false),
            (Operation::Remove, true),
            (Operation::Deploy, true),
        ] {
            let plan =
                preflight(&input(action, Environment::Dev), &snapshot, authorized()).unwrap();
            assert_eq!(plan.can_submit, permitted, "{action:?}");
            if !permitted {
                assert!(
                    plan.checks
                        .iter()
                        .any(|check| check.name == CheckName::CurrentState
                            && check.code == Some(FailureCode::InstallationRecoveryRequired))
                );
            }
        }
    }

    #[test]
    fn control_requires_installation_and_ready_database_and_remove_preserves_database() {
        let snapshot = current();
        let absent = ExpectedState {
            target: snapshot.target.clone(),
            official_app_disabled: None,
            review: None,
            installation: None,
            database: None,
        };
        assert!(
            !preflight(
                &input(Operation::Start, Environment::Dev),
                &absent,
                authorized()
            )
            .unwrap()
            .can_submit
        );
        let mut failed_db = snapshot.clone();
        failed_db.installation.as_mut().unwrap().db_status = DbStatus::Failed;
        assert!(
            !preflight(
                &input(Operation::Restart, Environment::Dev),
                &failed_db,
                authorized()
            )
            .unwrap()
            .can_submit
        );
        let removed = preflight(
            &input(Operation::Remove, Environment::Dev),
            &snapshot,
            authorized(),
        )
        .unwrap();
        assert!(removed.can_submit && removed.requires_confirmation && removed.preserves_database);
        assert_eq!(removed.desired_state, DesiredState::Stopped);
        assert!(removed.changes.contains(&PlannedChange::RemoveRuntime));
    }

    #[test]
    fn promote_requires_acceptance_and_every_prod_operation_requires_fresh_confirmation() {
        let mut snapshot = current();
        snapshot.target.environment = Environment::Prod;
        let request = input(Operation::Promote, Environment::Prod);
        assert!(
            !preflight(&request, &snapshot, authorized())
                .unwrap()
                .can_submit
        );
        let mut checks = authorized();
        checks.push(PreflightCheck::passed(CheckName::ReleaseAcceptance));
        let plan = preflight(&request, &snapshot, checks).unwrap();
        assert!(plan.can_submit && plan.requires_confirmation);
        for action in [
            Operation::Deploy,
            Operation::Promote,
            Operation::Start,
            Operation::Stop,
            Operation::Restart,
            Operation::Remove,
        ] {
            assert!(action.requires_confirmation(Environment::Prod));
            assert_eq!(
                action.requires_confirmation(Environment::Dev),
                action == Operation::Remove
            );
        }
    }

    #[test]
    fn invalid_duplicate_or_spoofed_checks_are_rejected() {
        let snapshot = current();
        let request = input(Operation::Stop, Environment::Dev);
        let mut duplicate = authorized();
        duplicate.push(PreflightCheck::failed(
            CheckName::Authorization,
            FailureCode::PermissionRevoked,
        ));
        assert!(preflight(&request, &snapshot, duplicate).is_err());
        assert!(
            preflight(
                &request,
                &snapshot,
                vec![PreflightCheck::passed(CheckName::CurrentState)]
            )
            .is_err()
        );
        assert!(
            preflight(
                &request,
                &snapshot,
                vec![PreflightCheck::not_checked(CheckName::Image, "")]
            )
            .is_err()
        );
    }

    /// The server reports an image it did not build as a failed image check: the plan
    /// cannot be submitted, and the failure is never one a retry may repeat.
    #[test]
    fn an_image_the_server_did_not_build_blocks_the_plan() {
        let snapshot = current();
        for (action, environment) in [
            (Operation::Deploy, Environment::Dev),
            (Operation::Promote, Environment::Prod),
        ] {
            let mut checks = authorized();
            if action == Operation::Promote {
                checks.push(PreflightCheck::passed(CheckName::ReleaseAcceptance));
            }
            let mut request = input(action, environment);
            let mut snapshot = snapshot.clone();
            snapshot.target.environment = environment;
            request.target.environment = environment;
            assert!(
                preflight(&request, &snapshot, checks.clone())
                    .unwrap()
                    .can_submit
            );
            checks.push(PreflightCheck::failed(
                CheckName::Image,
                FailureCode::ServerBuildRequired,
            ));
            let plan = preflight(&request, &snapshot, checks).unwrap();
            assert!(!plan.can_submit);
            assert!(
                plan.checks
                    .iter()
                    .any(|check| check.name == CheckName::Image
                        && check.code == Some(FailureCode::ServerBuildRequired))
            );
        }
        assert_eq!(
            FailureCode::from_code("server_build_required"),
            FailureCode::ServerBuildRequired
        );
        assert!(!can_retry(
            JobStatus::Failed,
            &RuntimeFailure::new(FailureCode::ServerBuildRequired)
        ));
    }

    #[test]
    fn retry_only_allows_explicit_transient_terminal_failures() {
        for code in [
            FailureCode::PermissionRevoked,
            FailureCode::AuthenticationRequired,
            FailureCode::UserDisabled,
            FailureCode::InvalidImageContract,
            FailureCode::MigrationFailed,
            FailureCode::MigrationHistoryMismatch,
            FailureCode::ImmutableReleaseConflict,
            FailureCode::AppHealthFailed,
            FailureCode::RuntimeOperationFailed,
            FailureCode::Unknown,
        ] {
            assert!(!can_retry(JobStatus::Failed, &RuntimeFailure::new(code)));
        }
        let transient = RuntimeFailure::new(FailureCode::DockerUnavailable);
        assert!(can_retry(JobStatus::Failed, &transient));
        for status in [JobStatus::Queued, JobStatus::Running, JobStatus::Succeeded] {
            assert!(!can_retry(status, &transient));
        }
        let misleading =
            anyhow::anyhow!("docker_timeout network_unavailable permission_revoked secret");
        assert_eq!(
            classify_failure(&misleading).code,
            FailureCode::RuntimeOperationFailed
        );
        assert_eq!(
            classify_failure(&misleading).retry_class(),
            RetryClass::Never
        );
        let typed =
            anyhow::Error::new(transient.clone()).context("migration_failed is only context");
        assert_eq!(classify_failure(&typed), transient);
        assert_eq!(
            FailureCode::from_code("future_transient_code").retry_class(),
            RetryClass::Never
        );
    }

    #[test]
    fn serde_and_schema_preserve_enums_and_reject_unrecognized_request_fields() {
        let snapshot = current();
        let value = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(value["installation"]["runtimeStatus"], "running");
        assert_eq!(
            serde_json::from_value::<ExpectedState>(value).unwrap(),
            snapshot
        );
        let mut value = serde_json::to_value(input(Operation::Stop, Environment::Dev)).unwrap();
        value["approved"] = json!(true);
        assert!(serde_json::from_value::<PreflightInput>(value).is_err());
        assert!(serde_json::from_value::<Environment>(json!("production")).is_err());
        assert_eq!(
            serde_json::from_value::<RuntimeFailure>(json!({"code":"future_error"}))
                .unwrap()
                .retry_class(),
            RetryClass::Never
        );
        assert!(
            serde_json::from_value::<RuntimeFailure>(
                json!({"code":"migration_failed","retryClass":"after_preflight"})
            )
            .is_err()
        );
        assert_eq!(
            "not_deployed".parse::<RuntimeStatus>().unwrap(),
            RuntimeStatus::NotDeployed
        );
        assert_eq!(
            "not_prepared".parse::<DbStatus>().unwrap(),
            DbStatus::NotPrepared
        );
        let schema = serde_json::to_value(schemars::schema_for!(PreflightInput)).unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert!(
            schema["$defs"]["Operation"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("promote"))
        );
    }
}
