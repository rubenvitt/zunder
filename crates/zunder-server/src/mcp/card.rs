//! MCP Apps (extension `io.modelcontextprotocol/ui`): the task card that
//! hosts like claude.ai render for `get_task`, `create_task`, `update_task`
//! and `plan_day`. Tools only point at it via `_meta.ui.resourceUri`;
//! clients without MCP Apps ignore `_meta` and keep the plain result.

use serde_json::{json, Value};

use crate::config::Config;

pub const URI: &str = "ui://zunder/task-card";
pub const MIME_TYPE: &str = "text/html;profile=mcp-app";
/// Tools whose result the card renders.
pub const TOOLS: &[&str] = &["get_task", "create_task", "update_task", "plan_day"];
/// Tools only the card calls (`_meta.ui.visibility: ["app"]`): hosts keep
/// them out of the model's tool list, so the model cannot answer for the
/// owner (ZUN-75).
pub const APP_ONLY: &[&str] = &["answer_question"];

/// Self-contained page (no external requests). The placeholder becomes the
/// public URL so "In Zunder öffnen" can link to the task.
const HTML: &str = include_str!("task_card.html");
const URL_PLACEHOLDER: &str = "__ZUNDER_PUBLIC_URL__";

/// The `resources/list` result.
pub fn list() -> Value {
    json!({"resources": [{
        "uri": URI,
        "name": "task-card",
        "title": "Zunder-Aufgabe",
        "description": "Karte einer Aufgabe (oder der Heute-Liste) mit Abhaken und Heute einplanen.",
        "mimeType": MIME_TYPE,
    }]})
}

/// The `resources/read` result, `None` for an unknown URI.
pub fn read(config: &Config, uri: &str) -> Option<Value> {
    (uri == URI).then(|| {
        let base = config.public_url.as_str().trim_end_matches('/');
        json!({"contents": [{
            "uri": URI,
            "mimeType": MIME_TYPE,
            "text": HTML.replace(URL_PLACEHOLDER, base),
            "_meta": {"ui": {"prefersBorder": false}},
        }]})
    })
}
