-- Schema 12: waiting tokens. An agent that hands a task to the owner
-- (`feedback`) gets a token (`za_…`, stored as SHA-256 hex) that only lets it
-- wait for the answer to this one task (`GET /ask/v1/answer`). `/api` and
-- `/mcp` only look at `api_tokens` and never accept it; it is listed nowhere.
-- `expires_at` slides with every use, capped at `created_at` + 7 days (see
-- `crate::answer`). `IF NOT EXISTS`: re-running it is a no-op.
CREATE TABLE IF NOT EXISTS answer_tokens (
    id           TEXT PRIMARY KEY,
    user_id      TEXT    NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    task_id      TEXT    NOT NULL,
    token_hash   TEXT    NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    expires_at   INTEGER NOT NULL,
    last_used_at INTEGER,
    revoked_at   INTEGER
);
CREATE INDEX IF NOT EXISTS answer_tokens_task ON answer_tokens (task_id);
