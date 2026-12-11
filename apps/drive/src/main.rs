use axum::Router;
use miy_app_sdk::acl::Acl;
use sqlx::PgPool;

mod access;
mod api_contract;
mod archive_planner;
mod cleanup;
mod error;
mod files;
mod notify;
mod people;
mod platform;
mod search;
mod spaces;
mod time;
mod trash;
mod tree;
mod uploads;
mod versions;

#[cfg(test)]
mod api_tests;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub acl: Acl,
}

pub fn router(pool: PgPool) -> Router {
    let acl = Acl::new(pool.clone(), access::acl_roles()).expect("valid space ACL roles");
    api_contract::router().0.with_state(AppState { pool, acl })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if api_contract::handle_cli()? {
        return Ok(());
    }
    let pool = miy_app_sdk::database().await?;
    miy_app_sdk::serve(router(pool)).await
}
