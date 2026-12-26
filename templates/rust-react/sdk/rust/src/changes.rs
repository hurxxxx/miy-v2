//! Explicitly opt in with a matching route and a migration copied from changes.sql.
//! All domain checks and writes must use the supplied connection. No network calls,
//! external effects, non-transactional functions, or separate connections in apply.
pub use crate::change_wire::{Change, Field};
use crate::{
    Identity,
    change_wire::{Agent, PREFIX, Phase, Reply},
};
use axum::{
    Extension, Json, Router,
    extract::Request,
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use sqlx::{PgConnection, PgPool};

/// Merge this router into the provider. Only opt-in endpoints live here.
/// Missing registration cannot fall through to the ordinary mutation handler.
pub fn routes<S: Clone + Send + Sync + 'static>(opt_in: Router<S>) -> Router<S> {
    async fn guard(Extension(person): Extension<Identity>, req: Request, next: Next) -> Response {
        if !matches!(person.agent, Some(Agent::Change(_))) {
            return StatusCode::FORBIDDEN.into_response();
        }
        next.run(req).await
    }
    Router::new().nest(PREFIX, opt_in.route_layer(middleware::from_fn(guard)))
}

/// Compute the preview inside a transaction and roll it back. Confirmation runs
/// the same operation again, checks the exact result, and atomically commits a
/// receipt. Receipt lookup never repeats the effect or returns old record data.
pub async fn apply<E: IntoResponse>(
    pool: &PgPool,
    identity: &Identity,
    operation: &str,
    run: impl AsyncFnOnce(&mut PgConnection) -> Result<Change, E>,
) -> Response {
    let Some(Agent::Change(cmd)) = identity.agent.as_ref() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if cmd.operation != operation
        || !crate::valid_uuid(&cmd.request_id)
        || cmd.input_hash.len() != 64
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let internal = || StatusCode::INTERNAL_SERVER_ERROR.into_response();
    let conflict = || StatusCode::CONFLICT.into_response();
    let receipt = |stored: Option<String>| match stored {
        Some(hash) if hash == cmd.input_hash => {
            Json(Reply::Applied { replayed: true }).into_response()
        }
        Some(_) => conflict(),
        None => Json(Reply::Unconfirmed).into_response(),
    };
    let actor = &identity.user_id;
    let key = &cmd.request_id;
    let Ok(mut tx) = pool.begin().await else {
        return internal();
    };
    if matches!(cmd.phase, Phase::Commit { .. }) {
        let inserted = sqlx::query(
            "INSERT INTO app.miy_change_receipts(actor,request_id,input_hash)
            VALUES($1,$2::text::uuid,$3) ON CONFLICT DO NOTHING",
        )
        .bind(actor)
        .bind(key)
        .bind(&cmd.input_hash)
        .execute(&mut *tx)
        .await;
        match inserted {
            Err(_) => return internal(),
            Ok(result) if result.rows_affected() == 0 => {
                let prior = lookup(&mut tx, actor, key).await;
                return prior.map(receipt).unwrap_or_else(|_| internal());
            }
            _ => {}
        }
    } else {
        let Ok(prior) = lookup(&mut tx, actor, key).await else {
            return internal();
        };
        if prior.is_some() || matches!(cmd.phase, Phase::Status) {
            return receipt(prior);
        }
    }
    let change = match run(&mut tx).await {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    let Some(digest) = change.digest() else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    match &cmd.phase {
        Phase::Preview => {
            if tx.rollback().await.is_err() {
                return internal();
            }
            Json(Reply::Preview { change }).into_response()
        }
        Phase::Commit { preview_hash } if *preview_hash == digest => {
            if tx.commit().await.is_err() {
                return internal();
            }
            Json(Reply::Applied { replayed: false }).into_response()
        }
        _ => conflict(),
    }
}

async fn lookup(db: &mut PgConnection, actor: &str, key: &str) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT input_hash FROM app.miy_change_receipts WHERE actor=$1 AND request_id=$2::text::uuid")
        .bind(actor).bind(key).fetch_optional(db).await
}
