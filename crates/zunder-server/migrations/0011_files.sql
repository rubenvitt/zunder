-- Schema 11: images pasted into descriptions, comments and quick capture.
-- Content-addressed: `id` is the SHA-256 (hex) of the bytes, so uploading the
-- same screenshot twice stores it once. Kept in the database so the nightly
-- backup carries them. Markdown references them as `/api/files/<id>`.
CREATE TABLE IF NOT EXISTS files (
    owner_id   TEXT    NOT NULL REFERENCES users(id),
    id         TEXT    NOT NULL,
    mime       TEXT    NOT NULL,
    size       INTEGER NOT NULL,
    data       BLOB    NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (owner_id, id)
);
