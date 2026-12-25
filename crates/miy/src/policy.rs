//! App-level authorization in one place.
//!
//! Every decision is a pure function over [`Facts`] loaded once for a principal, so a
//! detail check, list visibility and the `canOpen`/`canManage`/`canPromote` display
//! values share one definition. Handlers name an [`AppAction`]; they do not choose
//! among check functions. Writes commit only through [`Write`], decided inside their
//! transaction after their locks. Queued work rechecks through [`recheck_queued`], the
//! same decision without a credential.
use crate::{
    State,
    auth::{BrowserPurpose, Principal},
    delegations::{self, Action},
    http::{ApiError, ApiResult},
    runtime_contract::{FailureCode, RuntimeFailure},
};
use axum::http::StatusCode;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use std::{
    collections::{HashMap, HashSet},
    ops::{Deref, DerefMut},
};
use uuid::Uuid;

/// Every installation, job and grant uses one of these environments (database checks).
pub const ENVIRONMENTS: [&str; 2] = ["dev", "prod"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppAction {
    /// Open and use an installation. The company switch stops this for everyone,
    /// administrators included, except developers in dev so the app can be repaired.
    Use,
    /// Portal catalog and navigation only. Never authorizes execution of app code.
    Open,
    /// Read installation data through the audited, core-owned portal viewer.
    Inspect,
    /// Change development state (releases, installations). Prod is administrator-only;
    /// delegated credentials never write here.
    Develop,
    /// Runtime and operations management under the environment's management grant
    /// (`develop` in dev, `deploy` in prod). Delegated credentials need this action in
    /// their scope. The company switch blocks use, not management.
    Manage(Action),
    /// See an installation's operating records (runtime jobs, approved permissions):
    /// management read only. Use never grants access to these records; managers of a
    /// company-disabled prod app keep seeing them.
    Observe,
    /// Submit a request whose answer is a stored record (a runtime or database job, a
    /// test acceptance), so the action and [`AppAction::Observe`] must both hold: a
    /// delegation needs the action and `read`.
    Request(Action),
    /// Issue a delegation carrying the action: an undelegated credential whose user
    /// holds the right behind it (the management grant for a management action, any
    /// grant for a read); a management action also needs `miy.dev`.
    Delegate(Action),
}

/// Decisions that name no app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformAction {
    /// Administrator changes: an undelegated, enabled administrator.
    Administer,
    /// Register an app: an undelegated, enabled user with the development scope.
    RequestApp,
    /// Change one's own personal settings: an undelegated, enabled user, on any
    /// browser surface including the business portals.
    Personal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    /// The user no longer exists.
    Unauthenticated,
    UserDisabled,
    DelegationInactive,
    DelegationScope,
    AppDisabled,
    Forbidden,
}
impl From<Denial> for ApiError {
    fn from(denial: Denial) -> Self {
        let code = match denial {
            Denial::Unauthenticated => return ApiError::unauthorized(),
            Denial::Forbidden => return ApiError::forbidden(),
            Denial::UserDisabled => "user_disabled",
            Denial::DelegationInactive => "delegation_expired_or_revoked",
            Denial::DelegationScope => "delegation_scope_denied",
            Denial::AppDisabled => "app_disabled",
        };
        ApiError {
            status: StatusCode::FORBIDDEN,
            code: code.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    pub use_: bool,
    pub develop: bool,
    pub deploy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct User {
    pub enabled: bool,
    pub admin: bool,
}

#[derive(Clone, Debug)]
pub enum Delegation {
    None,
    Active(delegations::Scope),
    /// Expired, revoked, without a live issued session, or its user is disabled.
    Inactive,
}

/// Display values that mirror the decisions a request would get.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags {
    /// The portal can open this installation in at least one mode.
    pub can_open: bool,
    pub can_inspect: bool,
    pub inspection_only: bool,
    /// [`AppAction::Manage`] with `read` on this installation: runtime management
    /// information (acceptance records, job details) under this credential.
    pub can_manage: bool,
    /// [`AppAction::Request`] with `promote` on the app's prod environment: the check a
    /// promotion request gets (a delegation also needs `read` there).
    pub can_promote: bool,
}

// Only individual production deploy grants on registered apps qualify. A
// preassigned grant for a nonexistent key does not establish a deployment role.
// Keep this independent of the app filter used for a single authorization.
const HAS_DEPLOYMENT_ROLE: &str = "EXISTS(SELECT 1 FROM grants dg
    JOIN apps registered ON registered.id=dg.app_id
    WHERE dg.user_id=u.id AND dg.environment='prod' AND dg.permission='deploy')";

#[derive(Clone, Debug, Default)]
pub struct PortalAccess {
    deployment_manager: bool,
    owned: HashSet<String>,
    // Verified via the stored session of an actual frame, not its subject alone.
    frame: Option<(String, String)>,
}

/// What the decisions read about one principal. Loading keeps the rows the principal
/// can reach; decisions never query.
#[derive(Clone, Debug)]
pub struct Facts {
    pub user: Option<User>,
    pub direct_browser: bool,
    pub portal: PortalAccess,
    /// Portal credentials cannot exercise management authority, including an
    /// administrator's implicit grants. Their dev preview convenience is retained.
    pub browser_purpose: Option<BrowserPurpose>,
    /// The credential carries `miy.dev`.
    pub dev_scope: bool,
    pub delegation: Delegation,
    pub grants: HashMap<(String, String), Grants>,
    /// Apps stopped by the company switch.
    pub disabled: HashSet<String>,
}

impl Facts {
    /// Facts for `p`, limited to `app` when given; `None` loads every app (lists).
    pub async fn load(pool: &PgPool, p: &Principal, app: Option<&str>) -> ApiResult<Self> {
        Self::load_in(&mut *pool.acquire().await?, p, app, false).await
    }

    /// [`Facts::load`] through `connection`. With `lock` the user row, then the
    /// delegation row, stay share-locked until the transaction ends ([`Write`]).
    async fn load_in(
        connection: &mut PgConnection,
        p: &Principal,
        app: Option<&str>,
        lock: bool,
    ) -> ApiResult<Self> {
        if lock {
            // Acquire locks before taking the decision's snapshot. A statement that
            // waits for a row lock can otherwise combine an updated locked row with
            // grants from the snapshot it took before that wait.
            sqlx::query("SELECT id FROM users WHERE id=$1 FOR SHARE")
                .bind(&p.id)
                .fetch_optional(&mut *connection)
                .await?;
            if let Some(id) = p.delegation_id {
                sqlx::query("SELECT id FROM delegations WHERE id=$1 AND user_id=$2 FOR SHARE")
                    .bind(id)
                    .bind(&p.id)
                    .fetch_optional(&mut *connection)
                    .await?;
            }
        }
        let mut facts = Self::read(connection, &p.id, app, p.delegation_id, p.frame_id()).await?;
        facts.browser_purpose = p.browser_purpose;
        facts.direct_browser = p.verified_browser();
        facts.dev_scope = p.scopes.iter().any(|scope| scope == "miy.dev");
        Ok(facts)
    }

    /// Facts for a stored actor (no credential scope). The actor and its optional
    /// delegation are read in the same statement snapshot.
    pub async fn actor_delegated(
        pool: &PgPool,
        actor: &str,
        app: Option<&str>,
        delegation: Option<Uuid>,
    ) -> Result<Self, sqlx::Error> {
        Self::read(&mut *pool.acquire().await?, actor, app, delegation, None).await
    }

    async fn read(
        connection: &mut PgConnection,
        actor: &str,
        app: Option<&str>,
        delegation: Option<Uuid>,
        frame: Option<Uuid>,
    ) -> Result<Self, sqlx::Error> {
        // One SELECT, including delegation liveness, means one MVCC snapshot even
        // outside a transaction. Never combine an old enabled/admin flag with a new
        // grant, or an old grant with a newly enabled app or delegation.
        let query = format!(
            "WITH active_delegation AS ({}) \
             SELECT u.enabled,u.admin, {HAS_DEPLOYMENT_ROLE} AS deployment_manager,
             ARRAY(SELECT a.id FROM apps a WHERE a.owner_subject=u.id AND ($3::text IS NULL OR a.id=$3)) AS owned,
             frame.app_id AS frame_app,frame.environment AS frame_environment, \
             (SELECT COALESCE(jsonb_agg(jsonb_build_array(g.app_id,g.environment,g.permission)), '[]'::jsonb) \
              FROM effective_grants g WHERE g.user_id=$2 AND ($3::text IS NULL OR g.app_id=$3)) AS grants, \
             ARRAY(SELECT c.app_id FROM app_controls c WHERE c.disabled AND ($3::text IS NULL OR c.app_id=$3)) AS disabled, \
             d.id AS delegation_id,d.user_id,d.name,d.app_id,d.app_key,d.app_instance_id,d.environment,d.actions,d.expires_at \
             FROM users u LEFT JOIN active_delegation d ON true
             LEFT JOIN (
                 SELECT f.user_id,i.app_id,i.environment
                 FROM app_frame_sessions f
                 JOIN sessions s ON s.id_hash=f.parent_session_hash AND s.user_id=f.user_id
                    AND s.browser_purpose=f.browser_purpose AND s.impersonator_user_id IS NULL
                 JOIN installations i ON i.id=f.installation_id AND i.release_id=f.release_id
                    AND i.environment=f.environment AND i.runtime_status<>'removed'
                 WHERE f.id=$4 AND f.revoked_at IS NULL AND f.expires_at>clock_timestamp()
                   AND s.created_at>clock_timestamp()-interval '8 hours'
                   AND ((f.browser_purpose='portal' AND i.environment='prod')
                     OR (f.browser_purpose='dev_portal' AND i.environment='dev'))
                   AND NOT EXISTS(SELECT FROM password_resets r WHERE r.user_id=f.user_id)
             ) frame ON frame.user_id=u.id WHERE u.id=$2",
            delegations::ACTIVE
        );
        let row = sqlx::query(&query)
            .bind(delegation)
            .bind(actor)
            .bind(app)
            .bind(frame)
            .fetch_optional(connection)
            .await?;
        let mut facts = Self {
            user: None,
            portal: PortalAccess::default(),
            direct_browser: false,
            browser_purpose: None,
            dev_scope: false,
            delegation: if delegation.is_some() {
                Delegation::Inactive
            } else {
                Delegation::None
            },
            grants: HashMap::new(),
            disabled: HashSet::new(),
        };
        let Some(row) = row else {
            return Ok(facts);
        };
        facts.user = Some(User {
            enabled: row.try_get("enabled")?,
            admin: row.try_get("admin")?,
        });
        facts.portal = PortalAccess {
            deployment_manager: row.try_get("deployment_manager")?,
            owned: row
                .try_get::<Vec<String>, _>("owned")?
                .into_iter()
                .collect(),
            frame: row
                .try_get::<Option<String>, _>("frame_app")?
                .zip(row.try_get("frame_environment")?),
        };
        let sqlx::types::Json(grants): sqlx::types::Json<Vec<(String, String, String)>> =
            row.try_get("grants")?;
        for (app, environment, permission) in grants {
            let entry = facts.grants.entry((app, environment)).or_default();
            match permission.as_str() {
                "use" => entry.use_ = true,
                "develop" => entry.develop = true,
                "deploy" => entry.deploy = true,
                _ => {}
            }
        }
        facts.disabled = row
            .try_get::<Vec<String>, _>("disabled")?
            .into_iter()
            .collect();
        if let Some(id) = row.try_get("delegation_id")? {
            facts.delegation = Delegation::Active(delegations::Scope {
                id,
                user_id: row.try_get("user_id")?,
                name: row.try_get("name")?,
                app_id: row.try_get("app_id")?,
                app_key: row.try_get("app_key")?,
                app_instance_id: row.try_get("app_instance_id")?,
                environment: row.try_get("environment")?,
                actions: row.try_get("actions")?,
                expires_at: row.try_get("expires_at")?,
            });
        }
        Ok(facts)
    }

    fn grants(&self, app: &str, env: &str) -> Grants {
        self.grants
            .get(&(app.to_owned(), env.to_owned()))
            .copied()
            .unwrap_or_default()
    }

    fn enabled_user(&self) -> Option<User> {
        self.user.filter(|user| user.enabled)
    }

    /// The account is active (the request middleware's check, repeated per decision).
    fn active(&self) -> Result<User, Denial> {
        match self.user {
            None => Err(Denial::Unauthenticated),
            Some(user) if !user.enabled => Err(Denial::UserDisabled),
            Some(user) => Ok(user),
        }
    }

    /// The environment's management grant: administrators, `develop` in dev, `deploy` in prod.
    pub fn manages(&self, app: &str, env: &str) -> bool {
        if self.browser_purpose.is_some_and(BrowserPurpose::portal) {
            return false;
        }
        self.enabled_user().is_some_and(|user| {
            let grants = self.grants(app, env);
            user.admin
                || if env == "prod" {
                    grants.deploy
                } else {
                    grants.develop
                }
        })
    }

    /// The user's own right behind a delegated action: the management grant for
    /// management actions, any grant for reads.
    pub fn delegable(&self, app: &str, env: &str, action: Action) -> bool {
        // A delegated dev agent can submit evidence for review. The decision
        // to run that artifact in prod belongs to a direct deployer.
        if action == Action::Promote || self.browser_purpose.is_some_and(BrowserPurpose::portal) {
            return false;
        }
        let grants = self.grants(app, env);
        self.enabled_user().is_some_and(|user| {
            user.admin
                || if action.management() {
                    self.manages(app, env)
                } else {
                    grants.use_ || grants.develop || grants.deploy
                }
        })
    }

    /// A delegated credential may act only inside its app, environment and actions.
    pub fn delegated(&self, app: &str, env: &str, action: Action) -> Result<(), Denial> {
        match &self.delegation {
            Delegation::None => Ok(()),
            Delegation::Inactive => Err(Denial::DelegationInactive),
            Delegation::Active(scope) => {
                if scope.allows(app, env, action) && self.delegable(app, env, action) {
                    Ok(())
                } else {
                    Err(Denial::DelegationScope)
                }
            }
        }
    }

    /// Console metadata lists apps with management read, even before installation or
    /// while company-disabled. Portal metadata lists apps usable in that portal's
    /// environment only. Non-browser callers retain their existing discovery of apps
    /// with any effective grant.
    pub fn sees_app(&self, app: &str) -> bool {
        match self.browser_purpose {
            Some(BrowserPurpose::Portal | BrowserPurpose::DevPortal) => {
                return ENVIRONMENTS
                    .iter()
                    .any(|env| self.decide(app, env, AppAction::Open).is_ok());
            }
            Some(BrowserPurpose::Console) => {
                return ENVIRONMENTS.iter().any(|env| {
                    self.decide(app, env, AppAction::Manage(Action::Read))
                        .is_ok()
                });
            }
            None => {}
        }
        self.enabled_user().is_some_and(|user| {
            user.admin
                || ENVIRONMENTS.iter().any(|env| {
                    let grants = self.grants(app, env);
                    grants.use_ || grants.develop || grants.deploy
                })
        })
    }

    pub fn decide(&self, app: &str, env: &str, action: AppAction) -> Result<(), Denial> {
        // A portal session only uses apps, and only in its own environment: the prod
        // portal never loads or calls dev code, the dev portal never reaches prod data.
        // This one check covers app APIs, UI assets, directory, connections, lists and
        // `canOpen`. Non-browser credentials keep both environments.
        if let Some(purpose) = self.browser_purpose.filter(|p| p.portal())
            && (!matches!(
                action,
                AppAction::Use | AppAction::Open | AppAction::Inspect
            ) || purpose.environment() != Some(env))
        {
            return Err(Denial::Forbidden);
        }
        match action {
            AppAction::Open => {
                if self.decide(app, env, AppAction::Inspect).is_ok() {
                    return Ok(());
                }
                self.decide(app, env, AppAction::Use)
            }
            AppAction::Inspect => {
                if self.browser_purpose.and_then(BrowserPurpose::environment) != Some(env) {
                    return Err(Denial::Forbidden);
                }
                self.inspect_as_admin(app)
            }
            AppAction::Use => {
                let user = self.active()?;
                self.delegated(app, env, Action::Read)?;
                let grants = self.grants(app, env);
                let dev_preview = env == "dev" && (user.admin || grants.develop);
                if self.disabled.contains(app) {
                    return if dev_preview {
                        Ok(())
                    } else {
                        Err(Denial::AppDisabled)
                    };
                }
                if dev_preview || grants.use_ || self.portal_use(app, env) {
                    Ok(())
                } else {
                    Err(Denial::Forbidden)
                }
            }
            AppAction::Develop => {
                let user = self.active()?;
                if !matches!(self.delegation, Delegation::None) {
                    return Err(Denial::DelegationScope);
                }
                let develop = user.admin || self.grants(app, env).develop;
                if self.dev_scope && develop && (user.admin || env != "prod") {
                    Ok(())
                } else {
                    Err(Denial::Forbidden)
                }
            }
            AppAction::Manage(action) => {
                self.delegated(app, env, action)?;
                if self.dev_scope && self.manages(app, env) {
                    Ok(())
                } else {
                    Err(Denial::Forbidden)
                }
            }
            AppAction::Observe => self.decide(app, env, AppAction::Manage(Action::Read)),
            AppAction::Request(action) => {
                self.decide(app, env, AppAction::Manage(action))?;
                self.decide(app, env, AppAction::Observe)
            }
            AppAction::Delegate(action) => {
                if !matches!(self.delegation, Delegation::None) {
                    return Err(Denial::DelegationScope);
                }
                self.active()?;
                if (action.management() && !self.dev_scope) || !self.delegable(app, env, action) {
                    Err(Denial::Forbidden)
                } else {
                    Ok(())
                }
            }
        }
    }

    // Roles admit the person to ordinary business screens. The console can
    // show the destination but cannot use this as a credential for app APIs.
    fn personal_portal(&self, env: &str) -> bool {
        self.direct_browser
            && self.dev_scope
            && self.browser_purpose.and_then(BrowserPurpose::environment) == Some(env)
    }

    fn role_allows_app(&self, app: &str) -> bool {
        self.enabled_user().is_some_and(|user| {
            user.admin || self.portal.deployment_manager || self.portal.owned.contains(app)
        }) && matches!(self.delegation, Delegation::None)
            && !self.disabled.contains(app)
    }

    fn portal_use(&self, app: &str, env: &str) -> bool {
        let own_frame = self
            .portal
            .frame
            .as_ref()
            .is_some_and(|(id, environment)| id == app && environment == env);
        (self.personal_portal(env) || own_frame) && self.role_allows_app(app)
    }

    /// A registered owner in their own verified portal/frame. System and
    /// deployment roles alone never translate into ownership of another app.
    pub fn app_owner(&self, app: &str, env: &str) -> bool {
        self.portal.owned.contains(app) && self.portal_use(app, env)
    }

    fn inspect_as_admin(&self, app: &str) -> Result<(), Denial> {
        if !self.active()?.admin
            || !self.direct_browser
            || !self.dev_scope
            || !matches!(self.delegation, Delegation::None)
        {
            return Err(Denial::Forbidden);
        }
        if self.disabled.contains(app) {
            return Err(Denial::AppDisabled);
        }
        Ok(())
    }

    pub fn flags(&self, app: &str, env: &str) -> Flags {
        // A console link describes the target portal. The console's own cookie
        // never passes Inspect. Its destination rechecks its own actor and role.
        let can_inspect = if self.browser_purpose == Some(BrowserPurpose::Console) {
            ENVIRONMENTS.contains(&env) && self.inspect_as_admin(app).is_ok()
        } else {
            self.decide(app, env, AppAction::Inspect).is_ok()
        };
        let can_use = self.decide(app, env, AppAction::Use).is_ok()
            || (self.browser_purpose == Some(BrowserPurpose::Console)
                && self.direct_browser
                && self.dev_scope
                && ENVIRONMENTS.contains(&env)
                && self.role_allows_app(app));
        Flags {
            can_open: can_use || can_inspect,
            can_inspect,
            inspection_only: can_inspect && !can_use,
            can_manage: self
                .decide(app, env, AppAction::Manage(Action::Read))
                .is_ok(),
            can_promote: self
                .decide(app, "prod", AppAction::Request(Action::Promote))
                .is_ok(),
        }
    }

    /// `(app, environment)` pairs among `apps` where `action` is allowed, as parallel
    /// arrays for `unnest($1::text[],$2::text[])` list filters.
    pub fn allowed_pairs(&self, apps: &[String], action: AppAction) -> (Vec<String>, Vec<String>) {
        apps.iter()
            .flat_map(|app| ENVIRONMENTS.iter().map(move |env| (app, *env)))
            .filter(|(app, env)| self.decide(app, env, action).is_ok())
            .map(|(app, env)| (app.clone(), env.to_owned()))
            .unzip()
    }
}

/// Shortcuts and launcher categories navigate to installations aliased as i. Do not broaden may_use_sql, also used
/// for business notifications and by callers without an interactive session.
pub fn may_open_sql(p: &Principal, env: &str) -> String {
    let ordinary = may_use_sql("$1", "i.app_id", "i.environment");
    if p.direct_portal(env) {
        format!(
            "({ordinary} OR (EXISTS(SELECT FROM users u WHERE u.id=$1 AND u.enabled AND
             (u.admin OR {HAS_DEPLOYMENT_ROLE}
              OR EXISTS(SELECT FROM apps a WHERE a.id=i.app_id AND a.owner_subject=u.id)))
            AND NOT EXISTS(SELECT FROM app_controls WHERE app_id=i.app_id AND disabled)))"
        )
    } else {
        ordinary
    }
}

/// Admission outside an interactive portal, over many people at once
/// (notification recipients and inbox filtering). The arguments are SQL
/// expressions (columns or `$n` parameters); keep this and `decide` in step.
pub fn may_use_sql(user: &str, app: &str, env: &str) -> String {
    format!(
        "EXISTS(SELECT 1 FROM users pu WHERE pu.id={user} AND pu.enabled AND ( \
         (NOT EXISTS(SELECT 1 FROM app_controls pc WHERE pc.app_id={app} AND pc.disabled) \
          AND EXISTS(SELECT 1 FROM effective_grants pg WHERE pg.user_id={user} AND pg.app_id={app} \
                     AND pg.environment={env} AND pg.permission='use')) \
         OR ({env}='dev' AND (pu.admin OR EXISTS(SELECT 1 FROM effective_grants pg WHERE pg.user_id={user} \
             AND pg.app_id={app} AND pg.environment='dev' AND pg.permission='develop')))))"
    )
}

/// A write transaction that commits only after a decision made inside it.
///
/// Make the writes first, so they take their locks and wait for whatever they wait
/// for, then decide. The decision reads the facts through this transaction and keeps
/// the actor's user row (and delegation row) share-locked until the end, so disabling
/// the user, revoking administrator rights or revoking the delegation waits for this
/// write instead of racing it. Grant and group changes do not wait: a write decided
/// just before such a change still commits, and queued work rechecks before it acts.
/// Dropping a write, decided or not, rolls it back.
pub struct Write(Transaction<'static, Postgres>);

/// A [`Write`] whose decision allowed it; only this commits.
pub struct Decided(Transaction<'static, Postgres>);

impl Write {
    pub async fn begin(pool: &PgPool) -> ApiResult<Self> {
        Ok(Self(pool.begin().await?))
    }

    /// Decide `action` on `app`/`env` for `p` (see [`Facts::decide`]).
    pub async fn decide(
        self,
        p: &Principal,
        app: &str,
        env: &str,
        action: AppAction,
    ) -> ApiResult<Decided> {
        self.decide_all(p, app, env, [action]).await
    }

    /// Decide every action on `app`/`env` for `p`; all must hold.
    pub async fn decide_all(
        mut self,
        p: &Principal,
        app: &str,
        env: &str,
        actions: impl IntoIterator<Item = AppAction>,
    ) -> ApiResult<Decided> {
        let facts = Facts::load_in(&mut self.0, p, Some(app), true).await?;
        for action in actions {
            facts.decide(app, env, action)?;
        }
        Ok(Decided(self.0))
    }

    /// Decide a platform action for `p`.
    /// Bytes are staged only against a previously validated attach operation.
    /// The sealed permit rechecks the live grant after acquiring file locks.
    pub async fn decide_upload(
        mut self,
        permit: &crate::business::Upload<'_>,
    ) -> ApiResult<Decided> {
        permit.authorize(&mut self.0).await?;
        Ok(Decided(self.0))
    }
    pub async fn decide_platform(
        mut self,
        p: &Principal,
        action: PlatformAction,
    ) -> ApiResult<Decided> {
        if action != PlatformAction::Personal
            && p.browser_purpose.is_some_and(BrowserPurpose::portal)
        {
            return Err(ApiError::forbidden());
        }
        delegations::unrestricted(p)?;
        let user = sqlx::query("SELECT enabled,admin FROM users WHERE id=$1 FOR SHARE")
            .bind(&p.id)
            .fetch_optional(&mut *self.0)
            .await?;
        let allowed = user.is_some_and(|row| {
            row.get::<bool, _>("enabled")
                && match action {
                    PlatformAction::Administer => row.get("admin"),
                    PlatformAction::RequestApp => p.scopes.iter().any(|scope| scope == "miy.dev"),
                    PlatformAction::Personal => true,
                }
        });
        if allowed {
            Ok(Decided(self.0))
        } else {
            Err(ApiError::forbidden())
        }
    }
}

impl Decided {
    pub async fn commit(self) -> ApiResult<()> {
        Ok(self.0.commit().await?)
    }
}

impl Deref for Write {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        &self.0
    }
}
impl DerefMut for Write {
    fn deref_mut(&mut self) -> &mut PgConnection {
        &mut self.0
    }
}
impl Deref for Decided {
    type Target = PgConnection;
    fn deref(&self) -> &PgConnection {
        &self.0
    }
}
impl DerefMut for Decided {
    fn deref_mut(&mut self) -> &mut PgConnection {
        &mut self.0
    }
}

/// The single entry for request handlers: load the principal's facts for `app` and decide.
pub async fn require(
    state: &State,
    p: &Principal,
    app: &str,
    env: &str,
    action: AppAction,
) -> ApiResult<()> {
    Ok(Facts::load(&state.pool, p, Some(app))
        .await?
        .decide(app, env, action)?)
}

/// The recheck queued work makes before it acts and after each long wait (locks,
/// compilation, image import): the stored actor is enabled and holds the environment's
/// management grant, and the stored delegation, if any, still allows `action` there.
/// This is admission's [`AppAction::Manage`] decision without the credential's
/// `miy.dev` scope, which admission checked and a queue does not keep.
///
/// A failed read is `database_unavailable`, never a revocation (V1-O4): only a definite
/// denial (`user_disabled`, `permission_revoked`) may end or discard work.
pub async fn recheck_queued(
    pool: &PgPool,
    actor: &str,
    delegation: Option<Uuid>,
    app: &str,
    env: &str,
    action: Action,
) -> Result<(), RuntimeFailure> {
    let unavailable = || RuntimeFailure::new(FailureCode::DatabaseUnavailable);
    let facts = Facts::actor_delegated(pool, actor, Some(app), delegation)
        .await
        .map_err(|_| unavailable())?;
    facts.queued(app, env, action)
}

impl Facts {
    /// [`recheck_queued`] over loaded facts.
    pub fn queued(&self, app: &str, env: &str, action: Action) -> Result<(), RuntimeFailure> {
        let revoked = |denial| {
            RuntimeFailure::new(match denial {
                Denial::UserDisabled => FailureCode::UserDisabled,
                _ => FailureCode::PermissionRevoked,
            })
        };
        self.active().map_err(revoked)?;
        let queued = Self {
            dev_scope: true,
            ..self.clone()
        };
        queued
            .decide(app, env, AppAction::Manage(action))
            .map_err(revoked)
    }
}

#[cfg(test)]
mod tests {
    //! Compare an independent authority reference across all account, grant and
    //! delegation combinations. AB-05 removes prod management-implied Use and
    //! Use-implied Observe; unchanged management and delegation checks stay covered.
    use super::*;
    use chrono::Utc;

    mod reference {
        use super::*;
        pub struct Case<'a> {
            pub facts: &'a Facts,
            pub app: &'a str,
            pub env: &'a str,
        }
        fn grant(c: &Case, permission: &str) -> bool {
            let g = c.facts.grants(c.app, c.env);
            match permission {
                "use" => g.use_,
                "develop" => g.develop,
                "deploy" => g.deploy,
                _ => unreachable!(),
            }
        }
        // auth_sessions::ensure_active
        fn ensure_active(c: &Case) -> Result<(), Denial> {
            match c.facts.user {
                Some(u) if u.enabled => Ok(()),
                Some(_) => Err(Denial::UserDisabled),
                None => Err(Denial::Unauthenticated),
            }
        }
        // delegations::granted (SQL: users enabled AND (admin OR grant ...))
        fn granted(c: &Case, action: Action) -> bool {
            let Some(u) = c.facts.user else { return false };
            u.enabled
                && action != Action::Promote
                && (u.admin
                    || if action.management() {
                        grant(c, if c.env == "prod" { "deploy" } else { "develop" })
                    } else {
                        grant(c, "use") || grant(c, "develop") || grant(c, "deploy")
                    })
        }
        // delegations::check -> check_id
        fn check(c: &Case, action: Action) -> Result<(), Denial> {
            match &c.facts.delegation {
                Delegation::None => Ok(()),
                Delegation::Inactive => Err(Denial::DelegationInactive),
                Delegation::Active(scope) => {
                    if !scope.allows(c.app, c.env, action) || !granted(c, action) {
                        Err(Denial::DelegationScope)
                    } else {
                        Ok(())
                    }
                }
            }
        }
        // domain::can_manage
        pub fn can_manage(c: &Case) -> bool {
            let Some(u) = c.facts.user else { return false };
            u.enabled && (u.admin || grant(c, if c.env == "prod" { "deploy" } else { "develop" }))
        }
        // domain::manage_action
        pub fn manage_action(c: &Case, action: Action) -> Result<(), Denial> {
            check(c, action)?;
            if !c.facts.dev_scope || !can_manage(c) {
                return Err(Denial::Forbidden);
            }
            Ok(())
        }
        // domain::authorize + access_decision
        pub fn authorize(c: &Case, write: bool) -> Result<(), Denial> {
            ensure_active(c)?;
            if write {
                if !matches!(c.facts.delegation, Delegation::None) {
                    return Err(Denial::DelegationScope);
                }
            } else {
                check(c, Action::Read)?;
            }
            if write && !c.facts.dev_scope {
                return Err(Denial::Forbidden);
            }
            let u = c
                .facts
                .user
                .filter(|u| u.enabled)
                .ok_or(Denial::Forbidden)?;
            let admin = u.admin;
            let develop = admin || grant(c, "develop");
            let use_grant = grant(c, "use");
            let disabled = c.facts.disabled.contains(c.app);
            if write {
                return if develop && (admin || c.env != "prod") {
                    Ok(())
                } else {
                    Err(Denial::Forbidden)
                };
            }
            if disabled {
                return if c.env == "dev" && develop {
                    Ok(())
                } else {
                    Err(Denial::AppDisabled)
                };
            }
            if use_grant || (c.env == "dev" && develop) {
                Ok(())
            } else {
                Err(Denial::Forbidden)
            }
        }
        // runtime::authorize_job
        pub fn authorize_job(c: &Case) -> Result<(), Denial> {
            manage_action(c, Action::Read)
        }
        // runtime::authorize_request
        pub fn authorize_request(c: &Case, action: Action) -> Result<(), Denial> {
            manage_action(c, action)?;
            authorize_job(c)
        }
        // delegations::create: unrestricted, ensure_active, then each action
        pub fn delegate(c: &Case, action: Action) -> Result<(), Denial> {
            if !matches!(c.facts.delegation, Delegation::None) {
                return Err(Denial::DelegationScope);
            }
            ensure_active(c)?;
            if (action.management() && !c.facts.dev_scope) || !granted(c, action) {
                return Err(Denial::Forbidden);
            }
            Ok(())
        }
    }

    fn facts(admin: bool, grants: Grants, disabled: bool) -> Facts {
        Facts {
            portal: PortalAccess {
                deployment_manager: grants.deploy,
                ..Default::default()
            },
            user: Some(User {
                enabled: true,
                admin,
            }),
            direct_browser: false,
            browser_purpose: None,
            dev_scope: true,
            delegation: Delegation::None,
            grants: ENVIRONMENTS
                .iter()
                .map(|env| (("app".to_owned(), (*env).to_owned()), grants))
                .collect(),
            disabled: if disabled {
                HashSet::from(["app".to_owned()])
            } else {
                HashSet::new()
            },
        }
    }
    const USE: Grants = Grants {
        use_: true,
        develop: false,
        deploy: false,
    };
    const DEVELOP: Grants = Grants {
        use_: false,
        develop: true,
        deploy: false,
    };
    const NONE: Grants = Grants {
        use_: false,
        develop: false,
        deploy: false,
    };
    const DEPLOY: Grants = Grants {
        use_: false,
        develop: false,
        deploy: true,
    };

    #[test]
    fn only_a_direct_admin_in_the_matching_portal_can_inspect() {
        let mut actor = facts(true, NONE, false);
        for (purpose, here, other) in [
            (BrowserPurpose::Portal, "prod", "dev"),
            (BrowserPurpose::DevPortal, "dev", "prod"),
        ] {
            actor.browser_purpose = Some(purpose);
            actor.direct_browser = false;
            assert!(actor.decide("app", here, AppAction::Inspect).is_err());
            actor.direct_browser = true;
            assert!(actor.decide("app", here, AppAction::Inspect).is_ok());
            assert!(actor.decide("app", other, AppAction::Inspect).is_err());
            assert!(actor.decide("app", here, AppAction::Open).is_ok());
            assert!(actor.sees_app("app"));
            assert!(actor.flags("app", here).can_inspect);
            assert!(!actor.flags("app", here).inspection_only);
            assert!(actor.decide("app", here, AppAction::Use).is_ok());
            assert!(!actor.app_owner("app", here));
            assert!(actor.decide("app", here, AppAction::Observe).is_err());
            for mut denied in [
                facts(false, DEPLOY, false),
                facts(false, DEVELOP, false),
                facts(false, USE, false),
                facts(true, USE, true),
            ] {
                denied.browser_purpose = Some(purpose);
                denied.direct_browser = true;
                assert!(denied.decide("app", here, AppAction::Inspect).is_err());
            }
            let mut delegated = actor.clone();
            delegated.delegation = Delegation::Inactive;
            assert!(delegated.decide("app", here, AppAction::Inspect).is_err());
            actor.user.as_mut().unwrap().enabled = false;
            assert!(actor.decide("app", here, AppAction::Inspect).is_err());
            actor.user.as_mut().unwrap().enabled = true;
        }
        actor.browser_purpose = Some(BrowserPurpose::Console);
        assert!(!actor.flags("app", "prod").inspection_only);
        assert!(actor.flags("app", "prod").can_open);
        assert!(actor.decide("app", "prod", AppAction::Use).is_err());
        assert!(actor.decide("app", "prod", AppAction::Inspect).is_err());
        actor.browser_purpose = None;
        assert!(!actor.flags("app", "prod").can_open);
        assert!(actor.decide("app", "prod", AppAction::Inspect).is_err());
    }

    #[test]
    fn interactive_roles_apply_to_both_portals_and_the_current_frame_only() {
        for (purpose, env, other) in [
            (BrowserPurpose::Portal, "prod", "dev"),
            (BrowserPurpose::DevPortal, "dev", "prod"),
        ] {
            let mut owner = facts(false, NONE, false);
            owner.portal.owned.insert("other".into());
            for (mut actor, owns, inspects) in [
                (owner, true, false),
                (facts(false, DEPLOY, false), false, false),
                (facts(true, NONE, false), false, true),
            ] {
                actor.direct_browser = true;
                actor.browser_purpose = Some(purpose);
                let allowed = actor.flags("other", env);
                assert!(
                    allowed.can_open
                        && !allowed.inspection_only
                        && !allowed.can_manage
                        && !allowed.can_promote
                );
                assert_eq!(allowed.can_inspect, inspects);
                assert!(actor.decide("other", env, AppAction::Use).is_ok());
                assert_eq!(actor.app_owner("other", env), owns);
                assert_eq!(actor.flags("third", env).can_open, !owns);
                assert!(!actor.app_owner("third", env));
                assert!(actor.decide("other", other, AppAction::Use).is_err());
                // A console may show a link, never an implicit permission to
                // execute APIs. Deployment remains scoped to its granted app.
                actor.browser_purpose = Some(BrowserPurpose::Console);
                assert!(actor.flags("other", env).can_open);
                assert!(actor.decide("other", "prod", AppAction::Use).is_err());
                assert_eq!(actor.flags("other", env).can_promote, inspects);
                actor.browser_purpose = Some(purpose);
                actor.direct_browser = false;
                assert!(actor.decide("other", "prod", AppAction::Use).is_err());
                actor.dev_scope = false;
                actor.portal.frame = Some(("other".into(), env.into()));
                assert!(actor.decide("other", env, AppAction::Use).is_ok());
                assert_eq!(actor.app_owner("other", env), owns);
                assert!(actor.decide("other", env, AppAction::Inspect).is_err());
                actor.browser_purpose = None;
                // Continuations retain the original frame only. Existing dev
                // preview grants are covered separately.
                assert!(actor.decide("other", env, AppAction::Use).is_ok());
                assert!(actor.decide("third", "prod", AppAction::Use).is_err());
                assert!(!actor.app_owner("other", other));
                actor.disabled.insert("other".into());
                assert!(!actor.app_owner("other", env));
                if env == "prod" || !inspects {
                    assert_eq!(
                        actor.decide("other", env, AppAction::Use),
                        Err(Denial::AppDisabled)
                    );
                }
                actor.disabled.clear();
                actor.user.as_mut().unwrap().enabled = false;
                assert!(actor.decide("other", env, AppAction::Use).is_err());
                assert!(!actor.app_owner("other", env));
            }
        }
    }

    #[test]
    fn credentials_without_a_personal_portal_require_explicit_prod_admission() {
        assert!(
            facts(false, USE, false)
                .decide("app", "prod", AppAction::Use)
                .is_ok()
        );
        assert!(
            facts(false, NONE, false)
                .decide("app", "prod", AppAction::Use)
                .is_err()
        );
        assert!(
            facts(true, NONE, false)
                .decide("app", "prod", AppAction::Use)
                .is_err()
        );
        let deploy = Grants {
            deploy: true,
            ..NONE
        };
        for admin in [false, true] {
            let mut current = facts(admin, deploy, false);
            assert_eq!(
                current.decide("app", "prod", AppAction::Use),
                Err(Denial::Forbidden)
            );
            assert!(current.decide("app", "prod", AppAction::Observe).is_ok());
            current
                .grants
                .get_mut(&("app".into(), "prod".into()))
                .unwrap()
                .use_ = true;
            assert!(current.decide("app", "prod", AppAction::Use).is_ok());
            // Removing effective use (personal/group/all admission) must immediately
            // deny prod again, even while management authority remains.
            current
                .grants
                .get_mut(&("app".into(), "prod".into()))
                .unwrap()
                .use_ = false;
            assert_eq!(
                current.decide("app", "prod", AppAction::Use),
                Err(Denial::Forbidden)
            );
        }
    }

    #[test]
    fn use_only_never_observes_operating_records() {
        for env in ENVIRONMENTS {
            let current = facts(false, USE, false);
            assert!(current.decide("app", env, AppAction::Use).is_ok());
            assert_eq!(
                current.decide("app", env, AppAction::Observe),
                Err(Denial::Forbidden)
            );
            let mut read_only_delegation = current;
            read_only_delegation.delegation = Delegation::Active(scope(env, &[Action::Read]));
            assert!(
                read_only_delegation
                    .decide("app", env, AppAction::Use)
                    .is_ok()
            );
            assert_eq!(
                read_only_delegation.decide("app", env, AppAction::Observe),
                Err(Denial::Forbidden)
            );
        }
    }

    #[test]
    fn each_portal_uses_only_its_own_environment_and_never_manages_or_delegates() {
        // Dev preview (admin or develop, also while company-disabled) works only on the
        // dev portal; the prod portal never loads or calls dev code.
        for disabled in [false, true] {
            for (admin, grants) in [(true, NONE), (false, DEVELOP)] {
                let mut dev = facts(admin, grants, disabled);
                dev.browser_purpose = Some(BrowserPurpose::DevPortal);
                assert!(dev.decide("app", "dev", AppAction::Use).is_ok());
                assert!(dev.flags("app", "dev").can_open);
                assert!(dev.sees_app("app"));
                let mut prod = facts(admin, grants, disabled);
                prod.browser_purpose = Some(BrowserPurpose::Portal);
                assert_eq!(
                    prod.decide("app", "dev", AppAction::Use),
                    Err(Denial::Forbidden)
                );
                assert!(!prod.flags("app", "dev").can_open);
                assert!(!prod.sees_app("app"));
            }
        }
        // An explicit use grant in both environments still opens only the matching one.
        for (purpose, allowed, denied) in [
            (BrowserPurpose::Portal, "prod", "dev"),
            (BrowserPurpose::DevPortal, "dev", "prod"),
        ] {
            let mut portal = facts(false, USE, false);
            portal.browser_purpose = Some(purpose);
            assert!(portal.decide("app", allowed, AppAction::Use).is_ok());
            assert_eq!(
                portal.decide("app", denied, AppAction::Use),
                Err(Denial::Forbidden)
            );
        }
        for purpose in [BrowserPurpose::Portal, BrowserPurpose::DevPortal] {
            for (admin, grants) in [(true, NONE), (false, DEVELOP), (false, DEPLOY)] {
                let mut portal = facts(admin, grants, true);
                portal.browser_purpose = Some(purpose);
                for env in ENVIRONMENTS {
                    for action in [
                        AppAction::Develop,
                        AppAction::Manage(Action::Read),
                        AppAction::Manage(Action::Start),
                        AppAction::Observe,
                        AppAction::Request(Action::Promote),
                        AppAction::Delegate(Action::Read),
                    ] {
                        assert_eq!(portal.decide("app", env, action), Err(Denial::Forbidden));
                    }
                    assert!(!portal.flags("app", env).can_manage);
                    assert!(!portal.flags("app", env).can_promote);
                    assert!(!portal.manages("app", env));
                }
            }
        }
    }

    #[test]
    fn console_app_catalog_needs_management_even_without_installations() {
        let mut use_only = facts(false, USE, false);
        use_only.browser_purpose = Some(BrowserPurpose::Console);
        assert!(!use_only.sees_app("app"));
        let mut developer = facts(false, DEVELOP, true);
        developer.browser_purpose = Some(BrowserPurpose::Console);
        assert!(developer.sees_app("app"));
        assert!(!developer.sees_app("other"));
    }

    #[test]
    fn company_switch_blocks_use_for_everyone_but_developers_in_dev() {
        let disabled = Err(Denial::AppDisabled);
        assert_eq!(
            facts(true, NONE, true).decide("app", "prod", AppAction::Use),
            disabled
        );
        assert_eq!(
            facts(false, DEVELOP, true).decide("app", "prod", AppAction::Use),
            disabled
        );
        assert_eq!(
            facts(false, USE, true).decide("app", "dev", AppAction::Use),
            disabled
        );
        assert!(
            facts(true, NONE, true)
                .decide("app", "dev", AppAction::Use)
                .is_ok()
        );
        assert!(
            facts(false, DEVELOP, true)
                .decide("app", "dev", AppAction::Use)
                .is_ok()
        );
        // Management is not use: the switch does not stop runtime control.
        assert!(
            facts(true, NONE, true)
                .decide("app", "prod", AppAction::Manage(Action::Stop))
                .is_ok()
        );
    }

    #[test]
    fn writes_need_develop_and_prod_writes_need_admin() {
        assert!(
            facts(false, DEVELOP, true)
                .decide("app", "dev", AppAction::Develop)
                .is_ok()
        );
        assert!(
            facts(false, USE, false)
                .decide("app", "dev", AppAction::Develop)
                .is_err()
        );
        assert!(
            facts(false, DEVELOP, false)
                .decide("app", "prod", AppAction::Develop)
                .is_err()
        );
        assert!(
            facts(true, NONE, false)
                .decide("app", "prod", AppAction::Develop)
                .is_ok()
        );
    }

    fn scope(env: &str, actions: &[Action]) -> delegations::Scope {
        delegations::Scope {
            id: Uuid::nil(),
            user_id: "u".into(),
            name: "d".into(),
            app_id: "app".into(),
            app_key: "app".into(),
            app_instance_id: Uuid::new_v4(),
            environment: env.into(),
            actions: actions.iter().map(|a| a.as_str().to_owned()).collect(),
            expires_at: Utc::now(),
        }
    }

    fn every_facts() -> Vec<Facts> {
        let users = [
            None,
            Some(User {
                enabled: false,
                admin: false,
            }),
            Some(User {
                enabled: false,
                admin: true,
            }),
            Some(User {
                enabled: true,
                admin: false,
            }),
            Some(User {
                enabled: true,
                admin: true,
            }),
        ];
        let mut delegations = vec![Delegation::None, Delegation::Inactive];
        for env in ENVIRONMENTS {
            for actions in [
                vec![],
                vec![Action::Read],
                vec![Action::Read, Action::Start],
                vec![Action::Promote],
                vec![Action::Read, Action::Promote, Action::AppRead],
            ] {
                delegations.push(Delegation::Active(scope(env, &actions)));
            }
        }
        let mut all = vec![];
        for user in users {
            for dev_scope in [false, true] {
                for delegation in &delegations {
                    for bits in 0..64u8 {
                        let mut grants = HashMap::new();
                        for (index, env) in ENVIRONMENTS.iter().enumerate() {
                            let b = bits >> (index * 3);
                            grants.insert(
                                ("app".to_owned(), (*env).to_owned()),
                                Grants {
                                    use_: b & 1 != 0,
                                    develop: b & 2 != 0,
                                    deploy: b & 4 != 0,
                                },
                            );
                        }
                        for disabled in [false, true] {
                            all.push(Facts {
                                user,
                                portal: PortalAccess::default(),
                                direct_browser: false,
                                browser_purpose: None,
                                dev_scope,
                                delegation: delegation.clone(),
                                grants: grants.clone(),
                                disabled: if disabled {
                                    HashSet::from(["app".to_owned()])
                                } else {
                                    HashSet::new()
                                },
                            });
                        }
                    }
                }
            }
        }
        all
    }

    #[test]
    fn decisions_match_the_authority_contract_for_every_combination() {
        let actions = [
            Action::Read,
            Action::AppRead,
            Action::Start,
            Action::Promote,
            Action::Build,
        ];
        let mut compared = 0;
        for facts in every_facts() {
            for env in ENVIRONMENTS {
                let c = reference::Case {
                    facts: &facts,
                    app: "app",
                    env,
                };
                let decide = |action| facts.decide("app", env, action);
                assert_eq!(decide(AppAction::Use), reference::authorize(&c, false));
                assert_eq!(decide(AppAction::Develop), reference::authorize(&c, true));
                assert_eq!(decide(AppAction::Observe), reference::authorize_job(&c));
                assert_eq!(facts.manages("app", env), reference::can_manage(&c));
                for action in actions {
                    assert_eq!(
                        decide(AppAction::Manage(action)),
                        reference::manage_action(&c, action),
                        "{action:?} {env}"
                    );
                    assert_eq!(
                        decide(AppAction::Request(action)),
                        reference::authorize_request(&c, action),
                        "{action:?} {env}"
                    );
                    assert_eq!(
                        decide(AppAction::Delegate(action)),
                        reference::delegate(&c, action),
                        "{action:?} {env}"
                    );
                }
                compared += 1;
            }
        }
        assert!(compared > 30_000, "matrix shrank to {compared}");
    }

    #[test]
    fn flags_mirror_the_decisions_and_lists_use_the_same_pairs() {
        for facts in every_facts() {
            let apps = vec!["app".to_owned(), "other".to_owned()];
            for action in [AppAction::Use, AppAction::Observe] {
                let (listed_apps, listed_envs) = facts.allowed_pairs(&apps, action);
                for app in &apps {
                    for env in ENVIRONMENTS {
                        let listed = listed_apps
                            .iter()
                            .zip(&listed_envs)
                            .any(|(a, e)| a == app && e == env);
                        assert_eq!(listed, facts.decide(app, env, action).is_ok());
                    }
                }
            }
            for env in ENVIRONMENTS {
                let flags = facts.flags("app", env);
                assert_eq!(
                    flags.can_open,
                    facts.decide("app", env, AppAction::Use).is_ok()
                );
                assert_eq!(
                    flags.can_manage,
                    facts
                        .decide("app", env, AppAction::Manage(Action::Read))
                        .is_ok()
                );
                assert_eq!(
                    flags.can_promote,
                    facts
                        .decide("app", "prod", AppAction::Request(Action::Promote))
                        .is_ok()
                );
            }
        }
    }

    /// Queued work keeps the checks it had (the stored actor's management grant and the
    /// stored delegation) and now names a definite denial the same way for every kind.
    #[test]
    fn queued_rechecks_keep_management_and_delegation_and_name_denials() {
        let actions = [
            Action::Read,
            Action::Start,
            Action::Promote,
            Action::Build,
            Action::Logs,
            Action::DevSession,
            Action::PrepareDatabase,
        ];
        for facts in every_facts() {
            for env in ENVIRONMENTS {
                for action in actions {
                    let queued = facts.queued("app", env, action);
                    assert_eq!(
                        queued.is_ok(),
                        facts.manages("app", env) && facts.delegated("app", env, action).is_ok(),
                        "{action:?} {env}"
                    );
                    let expected = match facts.user {
                        _ if queued.is_ok() => None,
                        Some(user) if !user.enabled => Some(FailureCode::UserDisabled),
                        _ => Some(FailureCode::PermissionRevoked),
                    };
                    assert_eq!(queued.err().map(|failure| failure.code), expected);
                }
            }
        }
    }

    /// A recheck that cannot read proves nothing about the actor (V1-O4).
    #[tokio::test]
    async fn an_unreadable_recheck_is_unavailability_not_revocation() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(500))
            .connect_lazy("postgres://miy@127.0.0.1:1/unreachable")
            .unwrap();
        for delegation in [None, Some(Uuid::nil())] {
            let failure = recheck_queued(&pool, "u", delegation, "app", "prod", Action::Start)
                .await
                .unwrap_err();
            assert_eq!(failure.code, FailureCode::DatabaseUnavailable);
        }
    }
}
