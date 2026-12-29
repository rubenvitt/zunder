-- Schema 14: Claude's proposals over MCP (ZUN-74, design 2026-12-11): the goal
-- of a task (`suggest_goal`) and the order of a day (`plan_day` with
-- `entries`), each with a confidence and a one-sentence reason. Only the
-- server knows this table; it is not synced. Several rows per task: the last
-- one counts (for `day`: the last call per day). Whether the owner followed a
-- proposal is derived from the tasks (`crate::proposals`).
CREATE TABLE IF NOT EXISTS claude_proposals (
    id          TEXT PRIMARY KEY,
    kind        TEXT    NOT NULL,          -- 'goal' | 'day'
    task_id     TEXT    NOT NULL,
    day         TEXT,                      -- only 'day': JJJJ-MM-TT
    value       TEXT,                      -- goal: goal ID | 'none'; day: position; NULL = unclear
    confidence  REAL,
    reason      TEXT    NOT NULL,
    agent       TEXT    NOT NULL,
    auto        INTEGER NOT NULL,          -- 1 = Zunder took it over
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS claude_proposals_task ON claude_proposals (task_id, kind);
CREATE INDEX IF NOT EXISTS claude_proposals_day ON claude_proposals (kind, day);
