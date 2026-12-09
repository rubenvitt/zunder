//! Attachments of structured questions: screenshots (raster images) and
//! clickable mockups (one self-contained HTML file) that an agent shows with a
//! question or with single options.
//!
//! Short-lived by design. The MCP tool `upload_attachment` creates one, with
//! its bytes inline or empty with a one-time upload token (`zu_…`, stored as
//! SHA-256 hex, valid [`UPLOAD_TTL_MS`]) for `PUT /ask/v1/attachments/{id}`,
//! so the bytes travel from the agent's disk without passing through the
//! model. `ask.questions[].attachments` and `options[].attachment` reference
//! it; the push that writes the question comment binds it to that comment.
//! It is deleted as soon as its question no longer waits: answered, replaced
//! by a newer question, the task left `feedback` or is gone
//! ([`released_asks`], checked after every change of tasks and comments).
//! Attachments never bound to a question go after [`UNBOUND_TTL_MS`].
//!
//! Mockups are served with `Content-Security-Policy: sandbox allow-scripts`
//! and no network (`default-src 'none'`): they run in an opaque origin and
//! cannot reach Zunder or anything else.

use serde::Serialize;
use zunder_core::ids::Id;
use zunder_core::model::TaskStatus;
use zunder_core::State;

use crate::app::{format_ms, now_ms, App};
use crate::auth;
use crate::db;
use crate::error::{AppError, AppResult};
use crate::files::sniff_image;

/// Largest screenshot.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// Largest mockup (one HTML file with inline CSS, JS and data: images).
pub const MAX_MOCKUP_BYTES: usize = 1024 * 1024;
/// An upload token is valid this long.
pub const UPLOAD_TTL_MS: i64 = 60 * 60 * 1000;
/// Attachments never referenced by a question are removed after this long.
pub const UNBOUND_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// Largest image sent inline as base64 (larger ones go through the upload).
pub const MAX_INLINE_IMAGE_BYTES: usize = 2 * 1024 * 1024;

/// Security policy of a served mockup: own opaque origin, scripts and styles
/// inline only, images and fonts only as `data:`, no network at all.
pub const MOCKUP_CSP: &str = "sandbox allow-scripts allow-forms; default-src 'none'; \
                              script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
                              img-src data: blob:; font-src data:; media-src data: blob:";

/// What an attachment shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    /// A screenshot: PNG, JPEG, GIF or WebP.
    Image,
    /// A clickable mockup: one self-contained HTML document.
    Mockup,
}

impl AttachmentKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "image" => Some(Self::Image),
            "mockup" => Some(Self::Mockup),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Mockup => "mockup",
        }
    }
}

/// Checks the bytes of an attachment and returns their media type.
pub fn check_content(kind: AttachmentKind, bytes: &[u8]) -> AppResult<&'static str> {
    if bytes.is_empty() {
        return Err(AppError::bad_request("Der Anhang ist leer."));
    }
    match kind {
        AttachmentKind::Image => {
            if bytes.len() > MAX_IMAGE_BYTES {
                return Err(AppError::PayloadTooLarge(format!(
                    "Das Bild ist zu groß (höchstens {} MB).",
                    MAX_IMAGE_BYTES / (1024 * 1024)
                )));
            }
            sniff_image(bytes).ok_or_else(|| AppError::BadRequest {
                code: "invalid_value",
                message: "Ein Bild-Anhang muss PNG, JPEG, GIF oder WebP sein.".into(),
            })
        }
        AttachmentKind::Mockup => {
            if bytes.len() > MAX_MOCKUP_BYTES {
                return Err(AppError::PayloadTooLarge(format!(
                    "Das Mockup ist zu groß (höchstens {} KB).",
                    MAX_MOCKUP_BYTES / 1024
                )));
            }
            if std::str::from_utf8(bytes).is_err() {
                return Err(AppError::BadRequest {
                    code: "invalid_value",
                    message: "Ein Mockup muss eine HTML-Datei in UTF-8 sein.".into(),
                });
            }
            if sniff_image(bytes).is_some() {
                return Err(AppError::BadRequest {
                    code: "invalid_value",
                    message: "Das ist ein Bild: dafür kind: image verwenden.".into(),
                });
            }
            Ok("text/html; charset=utf-8")
        }
    }
}

/// What `upload_attachment` hands the agent.
#[derive(Debug, Clone, Serialize)]
pub struct CreatedAttachment {
    /// For `questions[].attachments` / `options[].attachment`.
    pub attachment_id: String,
    pub kind: AttachmentKind,
    /// Whether the bytes are there (inline); otherwise `upload` says how.
    pub uploaded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload: Option<Upload>,
}

/// How the bytes of an attachment get to the server.
#[derive(Debug, Clone, Serialize)]
pub struct Upload {
    /// `<ZUNDER_PUBLIC_URL>/ask/v1/attachments/<id>`.
    pub url: String,
    pub expires_at: String,
    /// Shell command; set `FILE` to the path first.
    pub command: String,
}

/// The upload command: `PUT` of the file's bytes, the token in the header.
fn upload_command(url: &str, token: &str) -> String {
    let url = url.replace('\'', r"'\''");
    format!(
        "curl -sS --fail-with-body -X PUT -H 'Authorization: Bearer {token}' \
         -H 'Content-Type: application/octet-stream' --data-binary @\"$FILE\" '{url}'"
    )
}

/// The question comments among `bound` whose attachments can go. A question
/// keeps its attachments only while it is live, its task is live and in
/// `feedback`, it is the newest question of the task and no comment answers
/// it.
pub fn released_asks(state: &State, bound: &[String]) -> Vec<String> {
    bound
        .iter()
        .filter(|comment| !still_waits(state, comment))
        .cloned()
        .collect()
}

fn still_waits(state: &State, comment: &str) -> bool {
    let Some(question) = Id::parse(comment)
        .and_then(|id| state.comment(id))
        .filter(|c| !c.deleted)
    else {
        return false;
    };
    let (comment_id, task_id) = (question.id, question.task_id);
    let Some(task) = state.task(task_id).filter(|t| !t.deleted) else {
        return false;
    };
    if task.status != TaskStatus::Feedback {
        return false;
    }
    let comments = state.comments_of(task_id);
    let newest_ask = comments.iter().rev().find(|c| c.ask.is_some());
    if newest_ask.is_none_or(|c| c.id != comment_id) {
        return false;
    }
    !comments.iter().any(|c| {
        c.answers
            .as_ref()
            .and_then(|a| a.get("ask_comment_id"))
            .and_then(|v| v.as_str())
            == Some(comment)
    })
}

/// Checks under the write lock that every referenced attachment was uploaded
/// and is not bound to another question yet.
pub fn check_references(
    conn: &rusqlite::Connection,
    owner: uuid::Uuid,
    ids: &[String],
) -> AppResult<()> {
    for id in ids {
        let row = db::ask_attachment_row(conn, owner, id)?;
        let message = match row {
            None => format!(
                "Anhang „{id}“ unbekannt oder schon gelöscht (Anhänge gelten nur bis zur Antwort, \
                 unbenutzte einen Tag). Neu mit upload_attachment anlegen. Es wurde nichts geändert."
            ),
            Some(r) if r.size.is_none() => format!(
                "Anhang „{id}“ ist noch nicht hochgeladen: erst upload.command ausführen. Es wurde \
                 nichts geändert."
            ),
            Some(r) if r.ask_comment_id.is_some() => format!(
                "Anhang „{id}“ gehört schon zu einer anderen Rückfrage; jede Rückfrage braucht \
                 eigene Anhänge. Es wurde nichts geändert."
            ),
            Some(_) => continue,
        };
        return Err(AppError::BadRequest {
            code: "invalid_value",
            message,
        });
    }
    Ok(())
}

impl App {
    /// Creates an attachment of the owner: with `content` stored at once,
    /// without it empty, with an upload token.
    pub async fn create_ask_attachment(
        &self,
        owner: uuid::Uuid,
        kind: AttachmentKind,
        content: Option<Vec<u8>>,
    ) -> AppResult<CreatedAttachment> {
        let mime = content
            .as_deref()
            .map(|bytes| check_content(kind, bytes))
            .transpose()?;
        let id = zunder_core::ids::new_id().to_string();
        let now = now_ms();
        let token = content.is_none().then(auth::new_upload_token);
        let hash = token.as_deref().map(auth::sha256_hex);
        let expires_at = now + UPLOAD_TTL_MS;
        let stored = id.clone();
        self.with_writer(move |conn| {
            db::insert_ask_attachment(
                conn,
                owner,
                &stored,
                kind.code(),
                mime.zip(content.as_deref()),
                hash.as_deref().map(|h| (h, expires_at)),
                now,
            )?;
            Ok(())
        })
        .await?;
        let upload = token.map(|token| {
            let url = format!(
                "{}/ask/v1/attachments/{id}",
                self.config().public_url.as_str().trim_end_matches('/')
            );
            Upload {
                command: upload_command(&url, &token),
                url,
                expires_at: format_ms(expires_at),
            }
        });
        Ok(CreatedAttachment {
            attachment_id: id,
            kind,
            uploaded: upload.is_none(),
            upload,
        })
    }

    /// Stores the bytes sent with a one-time upload token for attachment
    /// `id`. Unknown, used or expired tokens (and a token of another
    /// attachment) are `401`.
    pub async fn upload_ask_attachment(
        &self,
        raw_token: &str,
        id: String,
        bytes: Vec<u8>,
    ) -> AppResult<serde_json::Value> {
        if !raw_token.starts_with(auth::UPLOAD_TOKEN_PREFIX) {
            return Err(AppError::Unauthorized);
        }
        let hash = auth::sha256_hex(raw_token);
        let now = now_ms();
        self.with_writer(move |conn| {
            let Some((owner, found, kind)) = db::ask_attachment_by_upload(conn, &hash, now)? else {
                return Err(AppError::Unauthorized);
            };
            if found != id {
                return Err(AppError::Unauthorized);
            }
            let kind = AttachmentKind::parse(&kind).unwrap_or(AttachmentKind::Image);
            let mime = check_content(kind, &bytes)?;
            if !db::put_ask_attachment_data(conn, owner, &id, mime, &bytes)? {
                return Err(AppError::Unauthorized);
            }
            Ok(serde_json::json!({
                "attachment_id": id,
                "kind": kind,
                "uploaded": true,
                "size": bytes.len(),
            }))
        })
        .await
    }

    /// The media type and bytes of an attachment of the owner; `404` when it
    /// is unknown, not uploaded yet or already gone.
    pub async fn ask_attachment(
        &self,
        owner: uuid::Uuid,
        id: String,
    ) -> AppResult<(String, Vec<u8>)> {
        if Id::parse(&id).is_none() {
            return Err(AppError::NotFound("Anhang nicht gefunden".into()));
        }
        self.with_reader(move |conn| {
            db::ask_attachment_data(conn, owner, &id)?.ok_or_else(|| {
                AppError::NotFound(
                    "Anhang nicht gefunden (nach der Antwort wird er gelöscht)".into(),
                )
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_checked_by_kind() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(
            check_content(AttachmentKind::Image, png).unwrap(),
            "image/png"
        );
        assert!(check_content(AttachmentKind::Image, b"<html></html>").is_err());
        assert!(check_content(AttachmentKind::Image, b"").is_err());
        assert_eq!(
            check_content(AttachmentKind::Mockup, b"<!doctype html><p>Hallo</p>").unwrap(),
            "text/html; charset=utf-8"
        );
        assert!(check_content(AttachmentKind::Mockup, png).is_err());
        assert!(check_content(AttachmentKind::Mockup, &[0xff, 0xfe, 0x00]).is_err());
        let big = vec![b'a'; MAX_MOCKUP_BYTES + 1];
        assert_eq!(
            check_content(AttachmentKind::Mockup, &big)
                .unwrap_err()
                .code(),
            "payload_too_large"
        );
    }

    #[test]
    fn upload_command_sends_the_file_with_the_token_in_the_header() {
        let command = upload_command("https://z.example/ask/v1/attachments/abc", "zu_t");
        assert_eq!(
            command,
            "curl -sS --fail-with-body -X PUT -H 'Authorization: Bearer zu_t' -H 'Content-Type: \
             application/octet-stream' --data-binary @\"$FILE\" \
             'https://z.example/ask/v1/attachments/abc'"
        );
        assert!(upload_command("https://x/a'b", "zu_t").contains(r"'https://x/a'\''b'"));
    }
}
