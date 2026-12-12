//! Origin of a task (`source`): the server records once which client created
//! it, from the first operation in the log; clients may not write it, and
//! tasks from before the field existed get it at the next start.

mod common;

use serde_json::{json, Value};
use zunder_core::model::fields;
use zunder_core::NewTask;

use common::{api_token, client_clock, mcp_ok, ops, Auth, TestServer};

async fn source_of(s: &TestServer, t: &str, id: &str) -> Value {
    mcp_ok(s, t, "get_task", json!({"task_id": id})).await["task"]["source"].clone()
}

#[tokio::test]
async fn new_tasks_carry_their_client_for_good() {
    let s = TestServer::new().await;
    let claude = api_token(&s, "Claude").await;
    let cockpit = api_token(&s, "Vault Cockpit").await;

    // Over MCP: the token name.
    let by_mcp = mcp_ok(&s, &claude, "create_task", json!({"title": "Von Claude"})).await;
    assert_eq!(by_mcp["task"]["source"], "Claude");
    let by_mcp = by_mcp["task"]["id"].as_str().unwrap().to_owned();

    // Over the sync API: likewise; the web UI is „Zunder“.
    let mut clock = client_clock();
    let mut ids = Vec::new();
    let pushed = ops(&mut clock, |b| {
        ids.push(b.create_task(NewTask::new("Aus dem Cockpit")));
    });
    let r = s.push(Auth::Bearer(&cockpit), &pushed).await;
    assert_eq!(r.json()["rejected"], json!([]), "{}", r.text());
    let session = s.session().await;
    let pushed = ops(&mut clock, |b| {
        ids.push(b.create_task(NewTask::new("Im Browser")));
    });
    let r = s.push(Auth::Web(&session), &pushed).await;
    assert_eq!(r.json()["rejected"], json!([]), "{}", r.text());
    assert_eq!(
        source_of(&s, &claude, &ids[0].to_string()).await,
        "Vault Cockpit"
    );
    assert_eq!(source_of(&s, &claude, &ids[1].to_string()).await, "Zunder");

    // Another client changing the task leaves the origin alone; writing it
    // is refused.
    mcp_ok(
        &s,
        &cockpit,
        "update_task",
        json!({"task_id": by_mcp, "title": "Umbenannt"}),
    )
    .await;
    assert_eq!(source_of(&s, &claude, &by_mcp).await, "Claude");
    let pushed = ops(&mut clock, |b| {
        b.set_task(ids[1], fields::task::SOURCE, "Claude");
    });
    let r = s.push(Auth::Web(&session), &pushed).await;
    assert_eq!(
        r.json()["rejected"][0]["code"],
        "invalid_value",
        "{}",
        r.text()
    );
    assert_eq!(source_of(&s, &claude, &ids[1].to_string()).await, "Zunder");
}

#[tokio::test]
async fn older_tasks_are_filled_in_at_startup() {
    let s = TestServer::new().await;
    let claude = api_token(&s, "Claude").await;
    let id = mcp_ok(&s, &claude, "create_task", json!({"title": "Alt"})).await["task"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // As before the field existed: no `source` in the log, state rebuilt
    // from the log at the next start.
    {
        let db = rusqlite::Connection::open(s.app.config().db_path()).unwrap();
        db.execute("DELETE FROM ops WHERE field = 'source'", [])
            .unwrap();
        db.execute("DELETE FROM meta WHERE key LIKE 'materialized_seq:%'", [])
            .unwrap();
    }
    let s = s.restart().await;
    assert_eq!(source_of(&s, &claude, &id).await, "Claude");
}
