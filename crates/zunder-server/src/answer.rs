//! Waiting tokens: an agent that hands a task to the owner (`feedback`) waits
//! for the answer without spending model tokens.
//!
//! Entering `feedback` through MCP issues a token (`za_…`, stored as SHA-256
//! hex in its own table) together with a ready shell loop. The token grants
//! nothing but `GET /ask/v1/answer` for this one task ([`crate::http::ask`]);
//! `/api` and `/mcp` only look at API tokens and never accept it, `/ask` in
//! turn never accepts an API token or a session. Every use slides its expiry
//! to [`ANSWER_IDLE_MS`] from now, never beyond [`ANSWER_MAX_MS`] after it was
//! issued. It is revoked once the answer was delivered, the task is gone or a
//! new token was issued for the same task (a new question, or `status:
//! feedback` again by an agent that lost its token).

use serde::Serialize;
use uuid::Uuid;
use zunder_core::ids::Id;
use zunder_core::model::TaskStatus;
use zunder_core::State;

use crate::app::{format_ms, now_ms, App};
use crate::auth;
use crate::db::{self, AnswerTokenRow};
use crate::error::{AppError, AppResult};
use crate::views::CommentView;

/// A waiting token expires this long after its last use.
pub const ANSWER_IDLE_MS: i64 = 3 * 60 * 60 * 1000;
/// A waiting token expires at the latest this long after it was issued.
pub const ANSWER_MAX_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Expired or revoked waiting tokens are removed by the periodic maintenance
/// this long afterwards ([`crate::db::purge_answer_tokens`]).
pub const ANSWER_PURGE_GRACE_MS: i64 = 24 * 60 * 60 * 1000;
/// Longest wait of one request, short enough for proxies to keep the
/// connection.
pub const MAX_WAIT_SECS: u64 = 300;

/// What `update_task`/`create_task` hand the agent when they set a task to
/// `feedback` (`answer_wait`).
#[derive(Debug, Clone, Serialize)]
pub struct AnswerWait {
    /// `<ZUNDER_PUBLIC_URL>/ask/v1/answer`.
    pub url: String,
    pub token: String,
    pub expires_at: String,
    /// A shell loop that waits until the answer arrives and prints it.
    pub command: String,
}

/// An authenticated waiting token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerGrant {
    pub id: Uuid,
    pub task_id: Id,
}

/// Where the question of a task stands.
#[derive(Debug, Clone, PartialEq)]
pub enum AnswerState {
    /// The task is still in `feedback`.
    Waiting,
    /// The task left `feedback`; `answer` are the comments after the last
    /// comment of an agent (the question), oldest first. A comment with
    /// structured `answers` is an answer whoever signed it.
    Done {
        status: TaskStatus,
        answer: Vec<CommentView>,
    },
}

/// The state of the question of a task; `None` when the task is gone.
pub fn answer_of(state: &State, task_id: Id) -> Option<AnswerState> {
    let task = state.task(task_id).filter(|t| !t.deleted)?;
    if task.status == TaskStatus::Feedback {
        return Some(AnswerState::Waiting);
    }
    let mut answer = CommentView::of_task(state, task_id);
    let question = answer
        .iter()
        .rposition(|c| c.author.is_some() && c.answers.is_none());
    answer.drain(..question.map_or(0, |i| i + 1));
    Some(AnswerState::Done {
        status: task.status,
        answer,
    })
}

/// The expiry after a use at `now`: slid to [`ANSWER_IDLE_MS`] from now and
/// capped at [`ANSWER_MAX_MS`] after `created_at`. `None` when the token has
/// expired (idle too long or past the cap).
pub fn expiry_after_use(now: i64, created_at: i64, expires_at: i64) -> Option<i64> {
    let cap = created_at.saturating_add(ANSWER_MAX_MS);
    (now < expires_at && now < cap).then(|| now.saturating_add(ANSWER_IDLE_MS).min(cap))
}

/// The shell loop: repeats at once on `204`, prints the body and ends on
/// `200`, retries after a pause only on a network failure (`000`), `408`,
/// `429` and `5xx` (server restarting). Every other code (`410`, `401`,
/// `404`, …) ends the loop with the code and the body, so the agent wakes up
/// and reads it instead of waiting forever. The token travels in the header,
/// never in the URL.
fn wait_command(url: &str, token: &str) -> String {
    let url = url.replace('\'', r"'\''");
    format!(
        "f=$(mktemp); while :; do code=$(curl -sS -o \"$f\" -w '%{{http_code}}' \
         -H 'Authorization: Bearer {token}' '{url}?wait={MAX_WAIT_SECS}'); \
         case \"$code\" in 200) cat \"$f\"; echo; rm -f \"$f\"; exit 0;; 204) ;; \
         000|408|429|5??) sleep 15;; *) echo \"HTTP $code\"; cat \"$f\"; echo; rm -f \"$f\"; \
         exit 0;; esac; done"
    )
}

/// The `410` of a used-up or expired token, with the way back.
const TOKEN_GONE: &str = "Warte-Token abgelaufen oder Antwort schon ausgeliefert – Antwort mit \
                          get_task lesen; einen neuen Token gibt update_task mit status: feedback \
                          (ohne questions/approval).";

impl App {
    /// Issues a waiting token for the question of a task; earlier active
    /// tokens of the task are revoked.
    pub async fn issue_answer_token(&self, user_id: Uuid, task_id: Id) -> AppResult<AnswerWait> {
        let raw = auth::new_answer_token();
        let hash = auth::sha256_hex(&raw);
        let now = now_ms();
        let row = AnswerTokenRow {
            id: Uuid::now_v7(),
            user_id,
            task_id,
            created_at: now,
            expires_at: now + ANSWER_IDLE_MS,
            revoked_at: None,
        };
        let expires_at = row.expires_at;
        self.with_writer(move |conn| {
            let tx = conn.transaction()?;
            db::revoke_answer_tokens_of_task(&tx, task_id, now)?;
            db::insert_answer_token(&tx, &row, &hash)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
        // Requests still waiting with an earlier token end now.
        self.notify_answer_tokens_revoked();
        let url = format!(
            "{}/ask/v1/answer",
            self.config().public_url.as_str().trim_end_matches('/')
        );
        Ok(AnswerWait {
            command: wait_command(&url, &raw),
            url,
            token: raw,
            expires_at: format_ms(expires_at),
        })
    }

    /// Authenticates a waiting token and slides its expiry. Anything that is
    /// not a known `za_…` token (API tokens included) is `None`; a known one
    /// that is revoked or expired is [`AppError::Gone`].
    pub async fn authenticate_answer(&self, raw: &str) -> AppResult<Option<AnswerGrant>> {
        if !raw.starts_with(auth::ANSWER_TOKEN_PREFIX) {
            return Ok(None);
        }
        let hash = auth::sha256_hex(raw);
        let now = now_ms();
        // Unknown, revoked and expired tokens never take the writer.
        let found = self
            .with_reader(move |conn| Ok(db::find_answer_token_by_hash(conn, &hash)?))
            .await?;
        let Some(row) = found else {
            return Ok(None);
        };
        let expires_at = row
            .revoked_at
            .is_none()
            .then(|| expiry_after_use(now, row.created_at, row.expires_at))
            .flatten()
            .ok_or_else(|| AppError::Gone(TOKEN_GONE.into()))?;
        let id = row.id;
        let used = self
            .with_writer(move |conn| Ok(db::use_answer_token(conn, id, expires_at, now)?))
            .await?;
        if !used {
            return Err(AppError::Gone(TOKEN_GONE.into()));
        }
        Ok(Some(AnswerGrant {
            id: row.id,
            task_id: row.task_id,
        }))
    }

    /// [`AppError::Gone`] once the token of a waiting request was revoked
    /// (answer delivered, task gone, a new token for the task) or expired.
    /// Reads only, never takes the writer.
    pub async fn ensure_answer_token_active(&self, id: Uuid) -> AppResult<()> {
        let now = now_ms();
        let active = self
            .with_reader(move |conn| Ok(db::answer_token_active(conn, id, now)?))
            .await?;
        if active {
            Ok(())
        } else {
            Err(AppError::Gone(TOKEN_GONE.into()))
        }
    }

    /// Revokes a waiting token (answer delivered or task gone).
    pub async fn revoke_answer_token(&self, id: Uuid) -> AppResult<()> {
        let now = now_ms();
        self.with_writer(move |conn| Ok(db::revoke_answer_token(conn, id, now)?))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60 * 1000;
    const HOUR: i64 = 60 * MIN;
    const DAY: i64 = 24 * HOUR;

    #[test]
    fn answer_token_slides_and_caps() {
        let created = 1_000_000;
        let issued = created + ANSWER_IDLE_MS;
        // A use after 2 hours slides the expiry to 3 hours from then.
        assert_eq!(
            expiry_after_use(created + 2 * HOUR, created, issued),
            Some(created + 5 * HOUR)
        );
        // Unused for 3 hours and a minute: expired.
        assert_eq!(
            expiry_after_use(created + 3 * HOUR + MIN, created, issued),
            None
        );
        assert_eq!(expiry_after_use(created + 3 * HOUR, created, issued), None);

        // Used every 2 hours, it never outlives 7 days after it was issued.
        let mut expires = issued;
        let mut now = created;
        while let Some(next) = expiry_after_use(now, created, expires) {
            assert!(next <= created + 7 * DAY);
            expires = next;
            now += 2 * HOUR;
        }
        assert_eq!(expires, created + 7 * DAY);
        assert!(now >= created + 7 * DAY);
        assert_eq!(
            expiry_after_use(created + 7 * DAY, created, created + 7 * DAY),
            None
        );
    }

    #[test]
    fn command_waits_with_the_token_in_the_header() {
        let command = wait_command("https://zunder.example.org/ask/v1/answer", "za_abc");
        assert_eq!(
            command,
            "f=$(mktemp); while :; do code=$(curl -sS -o \"$f\" -w '%{http_code}' -H \
             'Authorization: Bearer za_abc' 'https://zunder.example.org/ask/v1/answer?wait=300'); \
             case \"$code\" in 200) cat \"$f\"; echo; rm -f \"$f\"; exit 0;; 204) ;; \
             000|408|429|5??) sleep 15;; *) echo \"HTTP $code\"; cat \"$f\"; echo; rm -f \"$f\"; \
             exit 0;; esac; done"
        );
        // The answer ends the loop, a timeout asks again at once.
        assert!(command.contains("200) cat \"$f\"; echo; rm -f \"$f\"; exit 0;;"));
        assert!(command.contains("204) ;;"));
        // Only network failures, timeouts, rate limits and server errors are
        // retried after a pause.
        assert!(command.contains("000|408|429|5??) sleep 15;;"));
        // Everything else (410, 401, 404, other 4xx) wakes the agent with
        // the code and the body instead of looping forever.
        assert!(
            command.contains("*) echo \"HTTP $code\"; cat \"$f\"; echo; rm -f \"$f\"; exit 0;;")
        );
        // A quote in the URL cannot break out of the shell word.
        assert!(wait_command("https://x/a'b", "za_t").contains(r"'https://x/a'\''b?wait=300'"));
    }
}
