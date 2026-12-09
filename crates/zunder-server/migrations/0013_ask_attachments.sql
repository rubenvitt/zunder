-- Schema 13: attachments of structured questions (screenshots, clickable
-- mockups). An agent creates one with the MCP tool `upload_attachment`
-- (bytes inline, or later through `PUT /ask/v1/attachments/{id}` with the
-- one-time upload token `zu_…`, stored as SHA-256 hex) and references it in
-- `ask.questions[].attachments` / `options[].attachment`. Binding to the
-- question comment happens in the push that writes it. Short-lived by design:
-- deleted as soon as the question is answered, replaced or its task left
-- `feedback`; never bound ones after a day (see `crate::ask_attachments`).
CREATE TABLE IF NOT EXISTS ask_attachments (
    owner_id          TEXT    NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    id                TEXT    NOT NULL,
    kind              TEXT    NOT NULL,
    mime              TEXT,
    size              INTEGER,
    data              BLOB,
    upload_token_hash TEXT UNIQUE,
    upload_expires_at INTEGER,
    ask_comment_id    TEXT,
    created_at        INTEGER NOT NULL,
    PRIMARY KEY (owner_id, id)
);
CREATE INDEX IF NOT EXISTS ask_attachments_comment ON ask_attachments (ask_comment_id);
