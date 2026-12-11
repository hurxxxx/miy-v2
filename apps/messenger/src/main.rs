use axum::Router;
use sqlx::PgPool;

mod api_contract;
mod attachments;
mod audit;
mod conversations;
mod error;
mod live;
mod mentions;
mod messages;
mod notify;
mod reactions;
mod request;
mod safety;
mod safety_admin;
mod schemas;
mod search;
mod store;
mod time;
mod ugc;
mod users;
mod views;

#[cfg(test)]
mod api_tests;

pub fn router(pool: PgPool) -> Router {
    api_contract::router().0.with_state(pool)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if api_contract::handle_cli()? {
        return Ok(());
    }
    let pool = miy_app_sdk::database().await?;
    miy_app_sdk::serve(router(pool)).await
}
