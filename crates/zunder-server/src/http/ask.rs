//! `/ask/v1/answer`: an agent waits for the owner's answer to its question
//! ([`crate::answer`]). Outside `/api`: no session, no CSRF header, no CORS;
//! only `Authorization: Bearer za_…`. Tokens are never logged.
//!
//! A long poll: `200` with `{status, answer}` once the task left `feedback`
//! (the token is used up), `204` when `wait` seconds passed without that,
//! `410` for a used-up or expired token or a deleted task (also while
//! waiting, e.g. once a new question replaced the token), `401` otherwise.
//! Ends early with `204` on shutdown.

use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use super::extract::ApiQuery;
use crate::answer::{answer_of, AnswerGrant, AnswerState, MAX_WAIT_SECS};
use crate::app::App;
use crate::auth::middleware::bearer_token;
use crate::error::{AppError, AppResult};

/// The `/ask` routes.
pub fn routes(app: App) -> Router<App> {
    let ask = Router::new()
        .route("/v1/answer", get(answer))
        .route_layer(middleware::from_fn_with_state(app, require_answer_token))
        .fallback(not_found);
    Router::new().nest("/ask", ask)
}

/// The wait of one request in seconds: `1..=MAX_WAIT_SECS`, default the
/// maximum.
pub fn wait_secs(requested: Option<u64>) -> u64 {
    requested.unwrap_or(MAX_WAIT_SECS).clamp(1, MAX_WAIT_SECS)
}

/// Requires a waiting token; anything else is 401 (API tokens and sessions
/// as well), a used-up or expired one 410.
async fn require_answer_token(State(app): State<App>, mut req: Request, next: Next) -> Response {
    let grant = match bearer_token(req.headers()) {
        Ok(Some(token)) => app.authenticate_answer(token).await,
        Ok(None) | Err(_) => Err(AppError::Unauthorized),
    };
    match grant {
        Ok(Some(grant)) => {
            req.extensions_mut().insert(grant);
            next.run(req).await
        }
        Ok(None) => AppError::Unauthorized.into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct AnswerQuery {
    wait: Option<u64>,
}

async fn answer(
    State(app): State<App>,
    Extension(grant): Extension<AnswerGrant>,
    ApiQuery(q): ApiQuery<AnswerQuery>,
) -> AppResult<Response> {
    let timeout = tokio::time::sleep(Duration::from_secs(wait_secs(q.wait)));
    tokio::pin!(timeout);
    let shutdown = app.shutdown_token();
    // Subscribe before reading the state, so no change is missed.
    let mut changes = app.subscribe();
    let mut woken = false;
    loop {
        // Registered before the token is looked at, so no revocation is
        // missed either.
        let revoked = app.answer_tokens_revoked();
        tokio::pin!(revoked);
        revoked.as_mut().enable();
        // The token was checked on entry; after every wake-up it may have
        // been revoked meanwhile (a new question issued a new token).
        if woken {
            app.ensure_answer_token_active(grant.id).await?;
        }
        woken = true;
        match app.read(|state| answer_of(state, grant.task_id)) {
            Some(AnswerState::Waiting) => {}
            Some(AnswerState::Done { status, answer }) => {
                app.revoke_answer_token(grant.id).await?;
                return Ok(Json(json!({"status": status, "answer": answer})).into_response());
            }
            None => {
                app.revoke_answer_token(grant.id).await?;
                return Err(AppError::Gone("Die Aufgabe gibt es nicht mehr.".into()));
            }
        }
        tokio::select! {
            changed = changes.recv() => match changed {
                // Missed notifications are a change as well: look again.
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            () = &mut revoked => continue,
            () = &mut timeout => break,
            () = shutdown.cancelled() => break,
        }
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn not_found() -> AppError {
    AppError::NotFound("Unbekannter Pfad".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_is_capped() {
        assert_eq!(wait_secs(None), MAX_WAIT_SECS);
        assert_eq!(wait_secs(Some(9999)), MAX_WAIT_SECS);
        assert_eq!(wait_secs(Some(0)), 1);
        assert_eq!(wait_secs(Some(30)), 30);
    }
}
