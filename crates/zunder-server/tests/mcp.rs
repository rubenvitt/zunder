//! Contract and integration tests of the MCP endpoint (`/mcp`): protocol,
//! auth, the frozen tool schemas and every tool via HTTP.

mod common;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::{json, Value};
use zunder_core::{Clock, NewTask, NodeId, OpBatch, TaskStatus};

use common::{
    api_token, delete_task, mcp_call, mcp_err, mcp_ok, mcp_post, ops, tool_err, Auth, TestServer,
    BOOTSTRAP,
};

const SNAPSHOT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/snapshots/mcp_tools.json"
);
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn rpc(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

async fn setup() -> (TestServer, String) {
    let s = TestServer::new().await;
    let token = api_token(&s, "claude").await;
    (s, token)
}

/// Creates an area and a dev project; returns their IDs.
async fn structure(s: &TestServer, t: &str) -> (String, String, String) {
    let area = mcp_ok(s, t, "create_area", json!({"name": "Arbeit"})).await;
    let area_id = area["area"]["id"].as_str().unwrap().to_owned();
    let dev = mcp_ok(
        s,
        t,
        "create_project",
        json!({"name": "Zunder", "area_id": area_id, "kind": "dev", "repo": "beispiel/zunder"}),
    )
    .await;
    let std = mcp_ok(
        s,
        t,
        "create_project",
        json!({"name": "Umzug", "area_id": area_id}),
    )
    .await;
    (
        area_id,
        dev["project"]["id"].as_str().unwrap().to_owned(),
        std["project"]["id"].as_str().unwrap().to_owned(),
    )
}

async fn create(s: &TestServer, t: &str, args: Value) -> String {
    let r = mcp_ok(s, t, "create_task", args).await;
    r["task"]["id"].as_str().unwrap().to_owned()
}

fn titles(result: &Value) -> Vec<String> {
    result["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap().to_owned())
        .collect()
}

// ----- protocol -------------------------------------------------------------------------

#[tokio::test]
async fn initialize_negotiates_version() {
    let (s, t) = setup().await;
    for (requested, expected) in [
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2025-06-18"),
    ] {
        let r = mcp_post(
            &s,
            &t,
            rpc(
                1,
                "initialize",
                json!({
                    "protocolVersion": requested,
                    "capabilities": {},
                    "clientInfo": {"name": "test", "version": "1"},
                }),
            ),
        )
        .await;
        assert_eq!(r.status, StatusCode::OK);
        assert!(r
            .header("content-type")
            .unwrap()
            .starts_with("application/json"));
        let body = r.json();
        assert_eq!(body["jsonrpc"], "2.0");
        assert_eq!(body["id"], 1);
        let result = &body["result"];
        assert_eq!(result["protocolVersion"], expected);
        assert_eq!(result["serverInfo"]["name"], "zunder");
        assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(result["capabilities"]["tools"]["listChanged"], false);
        let instructions = result["instructions"].as_str().unwrap();
        assert!(instructions.contains("inbox"));
        assert!(instructions.contains("in_progress"));
    }
    assert!(r_no_session_header(&s, &t).await);
}

#[tokio::test]
async fn task_card_resource_for_mcp_apps() {
    let (s, t) = setup().await;
    let init = mcp_post(&s, &t, rpc(1, "initialize", json!({})))
        .await
        .json();
    assert!(init["result"]["capabilities"]["resources"].is_object());

    let list = mcp_post(&s, &t, rpc(2, "resources/list", json!({})))
        .await
        .json();
    let resource = &list["result"]["resources"][0];
    assert_eq!(resource["uri"], "ui://zunder/task-card");
    assert_eq!(resource["mimeType"], "text/html;profile=mcp-app");

    let read = mcp_post(
        &s,
        &t,
        rpc(3, "resources/read", json!({"uri": "ui://zunder/task-card"})),
    )
    .await
    .json();
    let content = &read["result"]["contents"][0];
    assert_eq!(content["mimeType"], "text/html;profile=mcp-app");
    let html = content["text"].as_str().unwrap();
    assert!(html.contains("ui/initialize"));
    // The spec field is `appInfo`; `clientInfo` makes Claude reject the handshake.
    assert!(html.contains("appInfo:"));
    assert!(!html.contains("clientInfo"));
    assert!(!html.contains("__ZUNDER_PUBLIC_URL__"));

    let unknown = mcp_post(
        &s,
        &t,
        rpc(4, "resources/read", json!({"uri": "ui://zunder/nope"})),
    )
    .await
    .json();
    assert_eq!(unknown["error"]["code"], -32002);

    let tools = mcp_post(&s, &t, rpc(5, "tools/list", json!({})))
        .await
        .json();
    let with_card: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["_meta"]["ui"]["resourceUri"] == "ui://zunder/task-card")
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        with_card,
        [
            "get_task",
            "create_task",
            "update_task",
            "plan_day",
            "answer_question"
        ]
    );
    // Only the card answers a question: hosts keep the tool from the model.
    let app_only: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["_meta"]["ui"]["visibility"] == json!(["app"]))
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(app_only, ["answer_question"]);
}

async fn r_no_session_header(s: &TestServer, t: &str) -> bool {
    let r = mcp_post(
        s,
        t,
        rpc(1, "initialize", json!({"protocolVersion": "2025-06-18"})),
    )
    .await;
    r.header("mcp-session-id").is_none()
}

#[tokio::test]
async fn notifications_ping_and_batches() {
    let (s, t) = setup().await;
    let r = mcp_post(
        &s,
        &t,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    )
    .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert!(r.body.is_empty());

    let r = mcp_post(&s, &t, rpc(7, "ping", json!({}))).await;
    assert_eq!(r.json(), json!({"jsonrpc": "2.0", "id": 7, "result": {}}));

    // A client response alone is accepted without answer.
    let r = mcp_post(&s, &t, json!({"jsonrpc": "2.0", "id": 3, "result": {}})).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);

    let r = mcp_post(
        &s,
        &t,
        json!([
            rpc(1, "ping", json!({})),
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": "zwei", "method": "tools/list"},
        ]),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let body = r.json();
    let replies = body.as_array().unwrap();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(replies[1]["id"], "zwei");
    assert!(replies[1]["result"]["tools"].is_array());

    let r = mcp_post(
        &s,
        &t,
        json!([{"jsonrpc": "2.0", "method": "notifications/initialized"}]),
    )
    .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);

    let r = mcp_post(&s, &t, json!([])).await;
    assert_eq!(r.json()["error"]["code"], -32600);

    // Sessions are optional: a client-sent session ID is ignored.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::AUTHORIZATION, format!("Bearer {t}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("mcp-session-id", "irgendwas")
        .body(Body::from(rpc(1, "ping", json!({})).to_string()))
        .unwrap();
    assert_eq!(s.send(req).await.status, StatusCode::OK);
}

#[tokio::test]
async fn json_rpc_errors() {
    let (s, t) = setup().await;
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::AUTHORIZATION, format!("Bearer {t}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{nope"))
        .unwrap();
    let r = s.send(req).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.json()["error"]["code"], -32700);
    assert_eq!(r.json()["id"], Value::Null);

    let cases = [
        (rpc(1, "prompts/list", json!({})), -32601),
        (json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}), -32600),
        (json!({"jsonrpc": "2.0", "id": 1}), -32600),
        (
            json!({"jsonrpc": "2.0", "id": null, "method": "ping"}),
            -32600,
        ),
        (
            json!({"jsonrpc": "2.0", "id": 1, "method": "ping", "params": [1]}),
            -32602,
        ),
        (
            rpc(1, "tools/call", json!({"name": "gibt_es_nicht"})),
            -32602,
        ),
        (rpc(1, "tools/call", json!({"arguments": {}})), -32602),
        (
            rpc(
                1,
                "tools/call",
                json!({"name": "get_task", "arguments": [1]}),
            ),
            -32602,
        ),
        (json!(42), -32600),
    ];
    for (body, code) in cases {
        let r = mcp_post(&s, &t, body.clone()).await;
        assert_eq!(r.status, StatusCode::OK, "{body}");
        assert_eq!(r.json()["error"]["code"], code, "{body}");
        assert!(r.json()["error"]["message"].is_string());
    }
}

#[tokio::test]
async fn auth_origin_and_methods() {
    let (s, t) = setup().await;
    let ping = rpc(1, "ping", json!({}));
    let send = |auth: Auth<'static>, origin: Option<&'static str>| {
        let mut b = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json");
        b = common::authorize(b, auth);
        if let Some(o) = origin {
            b = b.header(header::ORIGIN, o);
        }
        b.body(Body::from(ping.to_string())).unwrap()
    };

    let r = s.send(send(Auth::None, None)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(r.header("www-authenticate").unwrap().starts_with("Bearer"));
    let r = s.send(send(Auth::Bearer("zt_falsch"), None)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Browser sessions do not work for /mcp.
    let session: &'static str = Box::leak(s.session().await.into_boxed_str());
    let r = s.send(send(Auth::Web(session), None)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Bootstrap token works; Origin must match the public URL.
    let r = s.send(send(Auth::Bearer(BOOTSTRAP), None)).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = s
        .send(send(Auth::Bearer(BOOTSTRAP), Some("http://localhost:8080")))
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let r = s
        .send(send(Auth::Bearer(BOOTSTRAP), Some("https://boese.example")))
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Unsupported protocol version header.
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::AUTHORIZATION, format!("Bearer {t}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("mcp-protocol-version", "1999-01-01")
        .body(Body::from(ping.to_string()))
        .unwrap();
    assert_eq!(s.send(req).await.status, StatusCode::BAD_REQUEST);

    // No server-initiated stream, no sessions to delete.
    for method in [Method::GET, Method::DELETE] {
        let r = s
            .request(method.clone(), "/mcp", Auth::Bearer(&t), None)
            .await;
        assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
    }

    // Revoked tokens stop working.
    let created = s
        .app
        .create_token(s.app.owner_id(), "kurzlebig")
        .await
        .unwrap();
    assert_eq!(
        mcp_post(&s, &created.token, ping.clone()).await.status,
        StatusCode::OK
    );
    s.app
        .revoke_token(s.app.owner_id(), created.info.id)
        .await
        .unwrap();
    assert_eq!(
        mcp_post(&s, &created.token, ping.clone()).await.status,
        StatusCode::UNAUTHORIZED
    );
}

// ----- contract -------------------------------------------------------------------------

#[tokio::test]
async fn tool_schemas_match_snapshot() {
    let (s, t) = setup().await;
    let r = mcp_post(&s, &t, rpc(1, "tools/list", json!({}))).await;
    let tools = r.json()["result"]["tools"].clone();
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "filter_tasks",
            "get_task",
            "create_task",
            "update_task",
            "defer_task",
            "move_task",
            "search",
            "claim_task",
            "release_task",
            "decompose_task",
            "list_structure",
            "week_balance",
            "create_area",
            "update_area",
            "create_project",
            "update_project",
            "start_flame",
            "stop_flame",
            "get_task_history",
            "upload_attachment",
            "add_comment",
            "list_goals",
            "create_goal",
            "update_goal",
            "plan_day",
            "suggest_goal",
            "goal_input",
            "done_log",
            "set_week_focus",
            "answer_question",
        ]
    );
    for tool in tools.as_array().unwrap() {
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "{}", tool["name"]);
        assert_eq!(schema["additionalProperties"], false, "{}", tool["name"]);
        for key in ["oneOf", "anyOf", "allOf"] {
            assert!(
                schema.get(key).is_none(),
                "{} uses top-level {key}",
                tool["name"]
            );
        }
        assert!(tool["description"].as_str().unwrap().len() > 20);
    }

    let actual = format!("{}\n", serde_json::to_string_pretty(&tools).unwrap());
    if std::env::var("UPDATE_SNAPSHOTS").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(std::path::Path::new(SNAPSHOT).parent().unwrap()).unwrap();
        std::fs::write(SNAPSHOT, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(SNAPSHOT).unwrap_or_default();
    assert!(
        expected == actual,
        "Die Werkzeug-Schemas weichen vom Vertrag ab ({SNAPSHOT}). \
         Absichtliche Änderung? Vertrag anpassen und mit UPDATE_SNAPSHOTS=1 neu schreiben."
    );
}

// ----- tools ----------------------------------------------------------------------------

#[tokio::test]
async fn create_get_update_with_history() {
    let (s, t) = setup().await;
    let created = mcp_ok(&s, &t, "create_task", json!({"title": "Zahnarzt anrufen"})).await;
    let task = &created["task"];
    assert_eq!(task["location"], json!({"kind": "inbox"}));
    assert_eq!(task["status"], "open");
    assert_eq!(task["type"], "aufgabe");
    assert_eq!(task["progress"], json!({"done": 0, "total": 0}));
    for key in [
        "id",
        "title",
        "description",
        "type",
        "status",
        "location",
        "parent_id",
        "due",
        "undated_ack",
        "remind_at",
        "links",
        "vault_links",
        "phoenix",
        "weight",
        "for_whom",
        "deferrals",
        "waiting_on",
        "claimed_by",
        "claim_expires_at",
        "plan",
        "branch",
        "pr_url",
        "pr_urls",
        "timing_ref",
        "clickup_id",
        "created_at",
        "updated_at",
        "status_changed_at",
        "progress",
    ] {
        assert!(task.get(key).is_some(), "missing {key}");
    }
    let id = task["id"].as_str().unwrap().to_owned();

    let updated = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({
            "task_id": id,
            "status": "in_progress",
            "due": "2026-10-20",
            "remind_at": "2026-10-20T09:00:00+02:00",
            "description": "Termin **vereinbaren**",
            "links": [{"url": "https://example.org/praxis", "title": "Praxis"}],
            "vault_links": ["Bereiche/Gesundheit.md"],
            "phoenix": {"role": "flamme", "fire": "2026-W43"},
        }),
    )
    .await;
    let task = &updated["task"];
    assert_eq!(task["status"], "in_progress");
    assert_eq!(task["due"], "2026-10-20");
    assert_eq!(task["remind_at"], "2026-10-20T09:00:00+02:00");
    assert_eq!(task["phoenix"]["fire"], "2026-W43");
    assert_eq!(task["links"][0]["title"], "Praxis");

    // null clears optional fields
    let cleared = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "due": null, "phoenix": null}),
    )
    .await;
    assert_eq!(cleared["task"]["due"], Value::Null);
    assert_eq!(cleared["task"]["phoenix"], Value::Null);

    let got = mcp_ok(&s, &t, "get_task", json!({"task_id": id})).await;
    assert_eq!(got["task"]["description"], "Termin **vereinbaren**");
    assert_eq!(got["task"]["subtasks"], json!([]));

    let history = mcp_ok(&s, &t, "get_task_history", json!({"task_id": id})).await;
    let entries = history["entries"].as_array().unwrap();
    // Besides the server recording the origin (`source`).
    assert!(entries
        .iter()
        .all(|e| e["source"] == "mcp:claude" || e["field"] == "source"));
    assert!(entries.iter().any(|e| e["field"] == "title"));
    let limited = mcp_ok(
        &s,
        &t,
        "get_task_history",
        json!({"task_id": id, "limit": 2}),
    )
    .await;
    assert_eq!(limited["count"], 2);
    assert_eq!(limited["truncated"], true);
    assert_eq!(limited["entries"][1]["seq"], entries.last().unwrap()["seq"]);

    let (code, _) = mcp_err(&s, &t, "update_task", json!({"task_id": id})).await;
    assert_eq!(code, "invalid_arguments");
}

#[tokio::test]
async fn core_validation_messages_are_surfaced() {
    let (s, t) = setup().await;
    let (_, dev, std_project) = structure(&s, &t).await;

    let (code, message) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Absturz", "type": "bug"}),
    )
    .await;
    assert_eq!(code, "dev_only");
    assert!(message.contains("Dev-Projekt"), "{message}");

    let (code, message) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "X", "due": "morgen"}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("„due“"), "{message}");

    let (code, _) = mcp_err(&s, &t, "create_task", json!({"title": "   "})).await;
    assert_eq!(code, "invalid_value");

    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "X", "location": {"kind": "project", "id": "01929c3e-0000-7000-8000-000000000001"}}),
    )
    .await;
    assert_eq!(code, "invalid_reference");

    // Argument checks
    let (code, message) = mcp_err(&s, &t, "create_task", json!({"titel": "X"})).await;
    assert_eq!(code, "invalid_arguments");
    assert!(message.contains("titel"), "{message}");
    let (_, message) = mcp_err(&s, &t, "create_task", json!({})).await;
    assert!(message.contains("„title“ fehlt"), "{message}");
    let (_, message) = mcp_err(&s, &t, "get_task", json!({})).await;
    assert!(message.contains("task_id oder clickup_id"), "{message}");
    let (_, message) = mcp_err(&s, &t, "get_task", json!({"task_id": "nope"})).await;
    assert!(message.contains("ZUN-42"), "{message}");
    let (code, _) = mcp_err(
        &s,
        &t,
        "get_task",
        json!({"task_id": "01929c3e-0000-7000-8000-000000000001"}),
    )
    .await;
    assert_eq!(code, "not_found");

    // Bug in a dev project is fine; moving it to a standard project is not.
    let bug = create(
        &s,
        &t,
        json!({"title": "Absturz", "type": "bug", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    let (code, _) = mcp_err(
        &s,
        &t,
        "move_task",
        json!({"task_id": bug, "location": {"kind": "project", "id": std_project}}),
    )
    .await;
    assert_eq!(code, "dev_only");
}

#[tokio::test]
async fn feedback_is_a_dev_status() {
    let (s, t) = setup().await;
    let (_, dev, std_project) = structure(&s, &t).await;

    // An agent asks and hands the task to the owner.
    let task = create(
        &s,
        &t,
        json!({"title": "Entwurf", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "ask_summary": "Entwurf so freigeben?"}),
    )
    .await;
    assert_eq!(
        titles(&mcp_ok(&s, &t, "filter_tasks", json!({"status": ["feedback"]})).await),
        ["Entwurf"]
    );

    // Outside a dev project there is nobody's board to ask on.
    let (code, message) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Frage", "status": "feedback", "location": {"kind": "project", "id": std_project}}),
    )
    .await;
    assert_eq!(code, "dev_only");
    assert!(message.contains("feedback"), "{message}");
}

#[tokio::test]
async fn feedback_needs_a_summary() {
    let (s, t) = setup().await;
    let (_, dev, _) = structure(&s, &t).await;
    let task = create(
        &s,
        &t,
        json!({"title": "Entwurf", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback"}),
    )
    .await;
    assert_eq!(code, "ask_summary_missing");
    assert!(message.contains("ask_summary"), "{message}");
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": task})).await;
    assert_eq!(r["task"]["status"], "open");

    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "ask_summary": "Postgres oder SQLite?"}),
    )
    .await;
    assert_eq!(r["task"]["ask_summary"], "Postgres oder SQLite?");

    // Already waiting: no new summary needed.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback"}),
    )
    .await;

    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Frage", "status": "feedback", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    assert_eq!(code, "ask_summary_missing");
    // A subtask lands where its root is: in the dev project.
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Teilfrage", "status": "feedback", "parent_id": task}),
    )
    .await;
    assert_eq!(code, "ask_summary_missing");
}

#[tokio::test]
async fn review_needs_a_sure_agent() {
    let (s, t) = setup().await;
    let (_, dev, std_project) = structure(&s, &t).await;
    let task = create(
        &s,
        &t,
        json!({"title": "Umbau", "status": "in_progress", "location": {"kind": "project", "id": dev}}),
    )
    .await;

    // Without a statement, or with doubts, nothing changes (the plan neither).
    for confidence in [Value::Null, json!("medium"), json!("low")] {
        let (code, message) = mcp_err(
            &s,
            &t,
            "update_task",
            json!({"task_id": task, "status": "review", "plan": "Fertig?", "review_confidence": confidence}),
        )
        .await;
        assert_eq!(code, "review_unsure");
        assert!(message.contains("review_confidence"), "{message}");
        assert!(message.contains("feedback"), "{message}");
    }
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "review", "review_confidence": "ja"}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    // `force` is for open subtasks; it does not stand in for the statement.
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "review", "force": true}),
    )
    .await;
    assert_eq!(code, "review_unsure");
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": task})).await;
    assert_eq!(r["task"]["status"], "in_progress");
    assert_eq!(r["task"]["plan"], Value::Null);

    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "review", "review_confidence": "high"}),
    )
    .await;
    assert_eq!(r["task"]["status"], "review");
    // Already in review: repeating the status needs no new statement.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "review", "plan": "PR offen"}),
    )
    .await;

    // New tasks and subtasks are no way around it.
    for args in [
        json!({"title": "Neu", "status": "review", "location": {"kind": "project", "id": dev}}),
        json!({"title": "Teil", "status": "review", "parent_id": task}),
    ] {
        let (code, _) = mcp_err(&s, &t, "create_task", args).await;
        assert_eq!(code, "review_unsure");
    }
    let (code, _) = mcp_err(
        &s,
        &t,
        "decompose_task",
        json!({"task_id": task, "subtasks": [{"title": "A"}, {"title": "B", "status": "review"}]}),
    )
    .await;
    assert_eq!(code, "review_unsure");
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": task})).await;
    assert_eq!(r["task"]["subtasks"], json!([]));

    // Outside a dev project the reason stays `dev_only`.
    let plain = json!({"kind": "project", "id": std_project});
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Plan", "status": "review", "location": plain}),
    )
    .await;
    assert_eq!(code, "dev_only");
    let other = create(&s, &t, json!({"title": "Plan", "location": plain})).await;
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": other, "status": "review"}),
    )
    .await;
    assert_eq!(code, "dev_only");
}

#[tokio::test]
async fn pr_urls_on_create_update_and_filter() {
    let (s, t) = setup().await;
    let (_, dev, _) = structure(&s, &t).await;
    let main = "https://github.com/o/app/pull/1";
    let web = "https://github.com/o/web/pull/2";
    let api = "https://github.com/o/api/pull/3";
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Zwei Repos", "location": {"kind": "project", "id": dev}, "pr_url": main, "pr_urls": [web]}),
    )
    .await;
    assert_eq!(r["task"]["pr_url"], main);
    assert_eq!(r["task"]["pr_urls"], json!([web]));
    let task = r["task"]["id"].as_str().unwrap().to_owned();
    let plain = create(&s, &t, json!({"title": "Ohne"})).await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": plain})).await;
    assert_eq!(r["task"]["pr_urls"], json!([]));

    // update_task replaces the whole list; pr_url stays untouched.
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "pr_urls": [api, web]}),
    )
    .await;
    assert_eq!(r["task"]["pr_urls"], json!([api, web]));
    assert_eq!(r["task"]["pr_url"], main);
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"project_id": dev})).await;
    assert_eq!(titles(&r), ["Zwei Repos"]);
    assert_eq!(r["tasks"][0]["pr_urls"], json!([api, web]));

    for bad in [json!([web, web]), json!(["kein-link"]), json!(web)] {
        let (code, _) = mcp_err(
            &s,
            &t,
            "update_task",
            json!({"task_id": task, "pr_urls": bad}),
        )
        .await;
        assert!(!code.is_empty());
    }
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": task})).await;
    assert_eq!(r["task"]["pr_urls"], json!([api, web]));

    for clear in [json!([]), Value::Null] {
        mcp_ok(
            &s,
            &t,
            "update_task",
            json!({"task_id": task, "pr_urls": [web]}),
        )
        .await;
        let r = mcp_ok(
            &s,
            &t,
            "update_task",
            json!({"task_id": task, "pr_urls": clear}),
        )
        .await;
        assert_eq!(r["task"]["pr_urls"], json!([]));
    }
}

#[tokio::test]
async fn session_url_on_claim_and_update() {
    let (s, t) = setup().await;
    let (_, dev, _) = structure(&s, &t).await;
    let task = create(
        &s,
        &t,
        json!({"title": "Chat", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    let r = mcp_ok(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "claude-code@laptop", "session_url": "https://claude.ai/code/session_x"}),
    )
    .await;
    assert_eq!(r["task"]["session_url"], "https://claude.ai/code/session_x");
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "session_url": null}),
    )
    .await;
    assert!(r["task"]["session_url"].is_null());
    let (code, _) = mcp_err(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "claude-code@laptop", "session_url": "kein-link"}),
    )
    .await;
    assert!(!code.is_empty());
}

#[tokio::test]
async fn structure_tools() {
    let (s, t) = setup().await;
    let (area, dev, std_project) = structure(&s, &t).await;
    create(&s, &t, json!({"title": "Inbox 1"})).await;
    create(
        &s,
        &t,
        json!({"title": "Lose", "location": {"kind": "loose"}}),
    )
    .await;
    create(
        &s,
        &t,
        json!({"title": "Im Bereich", "location": {"kind": "area", "id": area}}),
    )
    .await;
    create(
        &s,
        &t,
        json!({"title": "Feature", "type": "feature", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    create(
        &s,
        &t,
        json!({"title": "Erledigt", "status": "done", "location": {"kind": "project", "id": dev}}),
    )
    .await;

    let listed = mcp_ok(&s, &t, "list_structure", json!({})).await;
    assert_eq!(listed["inbox_open"], 1);
    assert_eq!(listed["loose_open"], 1);
    let areas = listed["areas"].as_array().unwrap();
    assert_eq!(areas.len(), 1);
    assert_eq!(areas[0]["name"], "Arbeit");
    assert_eq!(areas[0]["open_tasks"], 1);
    let projects = areas[0]["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2);
    let zunder = projects.iter().find(|p| p["id"] == dev.as_str()).unwrap();
    assert_eq!(zunder["kind"], "dev");
    assert_eq!(zunder["view"], "board");
    assert_eq!(zunder["repo"], "beispiel/zunder");
    assert_eq!(zunder["open_tasks"], 1);
    assert_eq!(zunder["area_name"], "Arbeit");

    let r = mcp_ok(
        &s,
        &t,
        "update_project",
        json!({"project_id": std_project, "status": "completed", "description": "Fertig"}),
    )
    .await;
    assert_eq!(r["project"]["status"], "completed");
    let listed = mcp_ok(&s, &t, "list_structure", json!({})).await;
    assert_eq!(listed["areas"][0]["projects"].as_array().unwrap().len(), 1);
    let listed = mcp_ok(&s, &t, "list_structure", json!({"include_archived": true})).await;
    assert_eq!(listed["areas"][0]["projects"].as_array().unwrap().len(), 2);

    let r = mcp_ok(
        &s,
        &t,
        "update_area",
        json!({"area_id": area, "name": "Beruf", "vault_path": "Bereiche/Beruf.md"}),
    )
    .await;
    assert_eq!(r["area"]["name"], "Beruf");
    assert_eq!(r["area"]["vault_path"], "Bereiche/Beruf.md");
    let r = mcp_ok(
        &s,
        &t,
        "update_area",
        json!({"area_id": area, "vault_path": null}),
    )
    .await;
    assert_eq!(r["area"]["vault_path"], Value::Null);

    // Explicit IDs (zunder_id from the vault) and their uniqueness.
    let wanted = "tz4a98xxat96iws9zmbrgj3a";
    let r = mcp_ok(&s, &t, "create_area", json!({"name": "Haus", "id": wanted})).await;
    assert_eq!(r["area"]["id"], wanted);
    // A zunder_id from before CUID2 becomes its fixed ID.
    let legacy = "01929c3e-0000-7000-8000-0000000000ab";
    let r = mcp_ok(&s, &t, "create_area", json!({"name": "Alt", "id": legacy})).await;
    let converted = zunder_core::ids::Id::parse_any(legacy).unwrap().to_string();
    assert_eq!(r["area"]["id"], converted.as_str());
    let r = mcp_ok(
        &s,
        &t,
        "update_area",
        json!({"area_id": legacy, "name": "Alt 2"}),
    )
    .await;
    assert_eq!(r["area"]["id"], converted.as_str());
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_area",
        json!({"name": "Doppelt", "id": wanted}),
    )
    .await;
    assert_eq!(code, "conflict");

    // dev → standard is refused while dev tasks exist.
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_project",
        json!({"project_id": dev, "kind": "standard", "repo": null}),
    )
    .await;
    assert_eq!(code, "dev_tasks_present");
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_project",
        json!({"name": "Repo", "area_id": area, "repo": "a/b"}),
    )
    .await;
    assert_eq!(code, "dev_only");
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_area",
        json!({"area_id": "01929c3e-0000-7000-8000-000000000001", "name": "X"}),
    )
    .await;
    assert_eq!(code, "not_found");

    // Effective location carries resolved names.
    let task = create(
        &s,
        &t,
        json!({"title": "Kisten", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    let got = mcp_ok(&s, &t, "get_task", json!({"task_id": task})).await;
    assert_eq!(
        got["task"]["location"],
        json!({"kind": "project", "id": dev, "name": "Zunder", "area_id": area, "area_name": "Beruf"})
    );
}

#[tokio::test]
async fn clickup_ids_resolve() {
    let (s, t) = setup().await;
    // An imported task, pushed via the sync API like zunder-import does.
    let mut clock = Clock::new(NodeId::new("import").unwrap());
    let id = zunder_core::ids::clickup_entity_id(zunder_core::EntityKind::Task, "86abc123");
    let pushed = ops(&mut clock, |b| {
        b.create_task(NewTask {
            id: Some(id),
            clickup_id: Some("86abc123".into()),
            ..NewTask::new("Importiert")
        });
    });
    assert_eq!(
        s.push(Auth::Bearer(BOOTSTRAP), &pushed).await.status,
        StatusCode::OK
    );

    let got = mcp_ok(&s, &t, "get_task", json!({"clickup_id": "86abc123"})).await;
    assert_eq!(got["task"]["id"], id.to_string());
    assert_eq!(got["task"]["clickup_id"], "86abc123");

    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"clickup_id": "86abc123", "status": "done"}),
    )
    .await;
    assert_eq!(r["task"]["status"], "done");
    let r = mcp_ok(
        &s,
        &t,
        "claim_task",
        json!({"clickup_id": "86abc123", "agent": "a"}),
    )
    .await;
    assert_eq!(r["task"]["claimed_by"], "a");
    let hits = mcp_ok(&s, &t, "search", json!({"query": "86abc123"})).await;
    assert_eq!(hits["hits"][0]["id"], id.to_string());

    let (code, message) = mcp_err(&s, &t, "get_task", json!({"clickup_id": "unbekannt"})).await;
    assert_eq!(code, "not_found");
    assert!(message.contains("unbekannt"));
    let (_, message) = mcp_err(
        &s,
        &t,
        "get_task",
        json!({"clickup_id": "86abc123", "task_id": id.to_string()}),
    )
    .await;
    assert!(message.contains("nicht beides"), "{message}");

    let history = mcp_ok(
        &s,
        &t,
        "get_task_history",
        json!({"clickup_id": "86abc123"}),
    )
    .await;
    let sources: Vec<&str> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["source"].as_str().unwrap())
        .collect();
    assert!(sources.contains(&"api:bootstrap"));
    assert!(sources.contains(&"mcp:claude"));
}

#[tokio::test]
async fn claims_conflict_and_release() {
    let (s, t) = setup().await;
    let task = create(&s, &t, json!({"title": "Sync bauen"})).await;

    let r = mcp_ok(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "agent-a", "ttl_minutes": 30}),
    )
    .await;
    assert_eq!(r["task"]["claimed_by"], "agent-a");
    assert_eq!(r["task"]["claim_active"], true);
    let expires = r["task"]["claim_expires_at"].as_str().unwrap().to_owned();

    let (code, message) = mcp_err(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "agent-b"}),
    )
    .await;
    assert_eq!(code, "conflict");
    assert!(message.contains("agent-a"), "{message}");

    // The holder may extend.
    let r = mcp_ok(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "agent-a"}),
    )
    .await;
    assert!(r["task"]["claim_expires_at"].as_str().unwrap() > expires.as_str());

    let filtered = mcp_ok(&s, &t, "filter_tasks", json!({"claimed_by": "agent-a"})).await;
    assert_eq!(filtered["count"], 1);

    let (code, _) = mcp_err(
        &s,
        &t,
        "release_task",
        json!({"task_id": task, "agent": "agent-b"}),
    )
    .await;
    assert_eq!(code, "conflict");
    let (code, _) = mcp_err(&s, &t, "release_task", json!({"task_id": task})).await;
    assert_eq!(code, "invalid_arguments");
    let r = mcp_ok(
        &s,
        &t,
        "release_task",
        json!({"task_id": task, "agent": "agent-a"}),
    )
    .await;
    assert_eq!(r["released"], true);
    assert_eq!(r["task"]["claimed_by"], Value::Null);
    let r = mcp_ok(
        &s,
        &t,
        "release_task",
        json!({"task_id": task, "agent": "agent-a"}),
    )
    .await;
    assert_eq!(r["released"], false);

    // force releases a foreign claim
    mcp_ok(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "agent-a"}),
    )
    .await;
    let r = mcp_ok(
        &s,
        &t,
        "release_task",
        json!({"task_id": task, "agent": "agent-b", "force": true}),
    )
    .await;
    assert_eq!(r["released"], true);

    // An expired foreign claim can be taken over.
    let id: zunder_core::ids::Id = task.parse().unwrap();
    // Client clock slightly ahead, so its writes win over the server's.
    let mut clock = common::client_clock();
    let mut batch = OpBatch::new(&mut clock, zunder_core::hlc::system_time_ms() + 5_000);
    batch.set_task(id, "claimed_by", "agent-a");
    batch.set_task(id, "claim_expires_at", "2020-01-01T00:00:00Z");
    s.push(Auth::Bearer(BOOTSTRAP), &batch.into_ops()).await;
    let filtered = mcp_ok(&s, &t, "filter_tasks", json!({"claimed_by": "agent-a"})).await;
    assert_eq!(filtered["count"], 0);
    let r = mcp_ok(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "agent-b"}),
    )
    .await;
    assert_eq!(r["task"]["claimed_by"], "agent-b");
    let (code, _) = mcp_err(
        &s,
        &t,
        "claim_task",
        json!({"task_id": task, "agent": "agent-c", "ttl_minutes": 0}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
}

#[tokio::test]
async fn decompose_is_atomic_and_builds_a_tree() {
    let (s, t) = setup().await;
    let (_, dev, _) = structure(&s, &t).await;
    let parent = create(
        &s,
        &t,
        json!({"title": "Sync", "location": {"kind": "project", "id": dev}}),
    )
    .await;

    let r = mcp_ok(
        &s,
        &t,
        "decompose_task",
        json!({
            "task_id": parent,
            "subtasks": [
                {"title": "HLC"},
                {"title": "Merge", "type": "feature", "plan": "LWW je Feld"},
                {"title": "Tests", "status": "done"},
            ],
        }),
    )
    .await;
    assert_eq!(r["created"].as_array().unwrap().len(), 3);
    let task = &r["task"];
    assert_eq!(task["progress"], json!({"done": 1, "total": 3}));
    let subtasks = task["subtasks"].as_array().unwrap();
    assert_eq!(subtasks.len(), 3);
    let hlc = subtasks.iter().find(|t| t["title"] == "HLC").unwrap();
    assert_eq!(hlc["type"], "aufgabe");
    assert_eq!(hlc["parent_id"], parent.as_str());
    assert_eq!(hlc["location"]["id"], dev.as_str());
    assert_eq!(hlc["subtasks"], json!([]));

    // Nested: decompose a subtask; get_task shows the whole tree.
    let hlc_id = hlc["id"].as_str().unwrap();
    mcp_ok(
        &s,
        &t,
        "decompose_task",
        json!({"task_id": hlc_id, "subtasks": [{"title": "Zähler"}]}),
    )
    .await;
    let got = mcp_ok(&s, &t, "get_task", json!({"task_id": parent})).await;
    let hlc = got["task"]["subtasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["title"] == "HLC")
        .unwrap()
        .clone();
    assert_eq!(hlc["subtasks"][0]["title"], "Zähler");

    // One invalid subtask aborts all of them.
    let inbox = create(&s, &t, json!({"title": "Inbox-Eltern"})).await;
    let (code, _) = mcp_err(
        &s,
        &t,
        "decompose_task",
        json!({"task_id": inbox, "subtasks": [{"title": "Gut"}, {"title": "Schlecht", "type": "bug"}]}),
    )
    .await;
    assert_eq!(code, "dev_only");
    let got = mcp_ok(&s, &t, "get_task", json!({"task_id": inbox})).await;
    assert_eq!(got["task"]["subtasks"], json!([]));

    let (_, message) = mcp_err(
        &s,
        &t,
        "decompose_task",
        json!({"task_id": inbox, "subtasks": [{"title": "A", "foo": 1}]}),
    )
    .await;
    assert!(message.starts_with("Unteraufgabe 1:"), "{message}");
    let (code, _) = mcp_err(
        &s,
        &t,
        "decompose_task",
        json!({"task_id": inbox, "subtasks": []}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");

    // Closing with open subtasks is refused without force; nothing changes.
    for status in ["done", "dropped"] {
        let (code, message) = mcp_err(
            &s,
            &t,
            "update_task",
            json!({"task_id": parent, "status": status, "plan": "Fertig?"}),
        )
        .await;
        assert_eq!(code, "open_subtasks");
        assert!(message.contains("2 offene Unteraufgaben"), "{message}");
        assert!(
            message.contains("„HLC“") && message.contains("„Merge“"),
            "{message}"
        );
        assert!(!message.contains("„Tests“"), "{message}");
        assert!(message.contains("force: true"), "{message}");
    }
    let got = mcp_ok(&s, &t, "get_task", json!({"task_id": parent})).await;
    assert_eq!(got["task"]["status"], "open");
    assert_eq!(got["task"]["plan"], Value::Null);

    // Other changes and non-closing statuses need no force.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": parent, "status": "in_progress"}),
    )
    .await;

    // A second call with force closes it; the core still warns.
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": parent, "status": "done", "force": true}),
    )
    .await;
    assert_eq!(r["task"]["status"], "done");
    assert_eq!(r["warnings"][0]["code"], "open_subtasks");

    // Without open subtasks no force is needed.
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": parent, "force": "ja"}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": inbox, "status": "dropped"}),
    )
    .await;
    assert_eq!(r["task"]["status"], "dropped");
}

/// Pushes a task that was closed `days_ago` days ago (client clock in the
/// past).
async fn closed_task(s: &TestServer, title: &str, status: TaskStatus, days_ago: u64) {
    let mut clock = Clock::new(NodeId::new("web-alt").unwrap());
    let past = zunder_core::hlc::system_time_ms() - days_ago * DAY_MS;
    let mut batch = OpBatch::new(&mut clock, past);
    batch.create_task(NewTask::new(title).with_status(status));
    let r = s.push(Auth::Bearer(BOOTSTRAP), &batch.into_ops()).await;
    assert!(r.json()["rejected"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn search_and_filter_closed_tasks() {
    let (s, t) = setup().await;
    create(&s, &t, json!({"title": "Rechnung bezahlen"})).await;
    closed_task(&s, "Rechnung archivieren", TaskStatus::Done, 5).await;
    closed_task(&s, "Rechnung prüfen", TaskStatus::Dropped, 1).await;

    let r = mcp_ok(&s, &t, "filter_tasks", json!({})).await;
    let mut got = titles(&r);
    got.sort();
    assert_eq!(got, ["Rechnung bezahlen", "Rechnung prüfen"]);
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"include_closed": true})).await;
    assert_eq!(r["count"], 3);

    let hits = mcp_ok(&s, &t, "search", json!({"query": "rechnung"})).await;
    assert_eq!(hits["count"], 3);
    let archived = hits["hits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["title"] == "Rechnung archivieren")
        .unwrap();
    assert_eq!(archived["entity"], "task");
    assert_eq!(archived["status"], "done");
    assert_eq!(archived["location"]["kind"], "inbox");

    let hits = mcp_ok(&s, &t, "search", json!({"query": "prufen", "limit": 1})).await;
    assert_eq!(hits["hits"][0]["title"], "Rechnung prüfen");
    let (code, _) = mcp_err(&s, &t, "search", json!({"query": " "})).await;
    assert_eq!(code, "invalid_arguments");

    // Projects and areas are hits too.
    structure(&s, &t).await;
    let hits = mcp_ok(&s, &t, "search", json!({"query": "zunder"})).await;
    assert_eq!(hits["hits"][0]["entity"], "project");
    assert_eq!(hits["hits"][0]["kind"], "dev");
}

#[tokio::test]
async fn filter_tasks_filters() {
    let (s, t) = setup().await;
    let (area, dev, std_project) = structure(&s, &t).await;
    let in_area = create(
        &s,
        &t,
        json!({"title": "A", "location": {"kind": "area", "id": area}, "due": "2026-10-15"}),
    )
    .await;
    let bug = create(
        &s,
        &t,
        json!({"title": "B", "type": "bug", "status": "review", "review_confidence": "high", "location": {"kind": "project", "id": dev}, "due": "2026-10-12T18:00:00+02:00"}),
    )
    .await;
    create(
        &s,
        &t,
        json!({"title": "C", "location": {"kind": "project", "id": std_project}, "phoenix": {"role": "feuer_schritt", "fire": "2026-W42"}}),
    )
    .await;
    create(
        &s,
        &t,
        json!({"title": "D", "location": {"kind": "loose"}, "status": "blocked"}),
    )
    .await;
    create(&s, &t, json!({"title": "E", "parent_id": bug})).await;

    let f = |args: Value| {
        let s = &s;
        let t = &t;
        async move { titles(&mcp_ok(s, t, "filter_tasks", args).await) }
    };
    assert_eq!(f(json!({"location": "area"})).await, ["A"]);
    assert_eq!(f(json!({"location": "loose"})).await, ["D"]);
    assert_eq!(f(json!({"area_id": area})).await, ["B", "A", "C", "E"]);
    assert_eq!(f(json!({"project_id": dev})).await, ["B", "E"]);
    assert_eq!(
        f(json!({"status": ["review", "blocked"]})).await,
        ["B", "D"]
    );
    assert_eq!(f(json!({"type": ["bug"]})).await, ["B"]);
    assert_eq!(f(json!({"phoenix_role": "feuer_schritt"})).await, ["C"]);
    assert_eq!(f(json!({"phoenix_fire": "2026-W42"})).await, ["C"]);
    assert!(f(json!({"phoenix_fire": "2026-W43"})).await.is_empty());
    assert_eq!(f(json!({"due_before": "2026-10-12"})).await, ["B"]);
    assert_eq!(f(json!({"due_after": "2026-10-13"})).await, ["A"]);
    assert_eq!(
        f(json!({"due_after": "2026-10-01", "due_before": "2026-10-31"})).await,
        ["B", "A"]
    );
    assert_eq!(f(json!({"parent_id": bug})).await, ["E"]);

    let r = mcp_ok(&s, &t, "filter_tasks", json!({"limit": 2})).await;
    assert_eq!(r["count"], 2);
    assert_eq!(r["total"], 5);
    assert_eq!(r["truncated"], true);
    assert_eq!(r["tasks"][0]["id"], bug.as_str());
    assert_eq!(r["tasks"][1]["id"], in_area.as_str());

    for bad in [
        json!({"status": ["fertig"]}),
        json!({"location": "irgendwo"}),
        json!({"due_before": "bald"}),
        json!({"phoenix_fire": "2026-42"}),
        json!({"limit": 0}),
        json!({"include_closed": "ja"}),
    ] {
        let (code, _) = mcp_err(&s, &t, "filter_tasks", bad.clone()).await;
        assert_eq!(code, "invalid_arguments", "{bad}");
    }
}

#[tokio::test]
async fn agents_comment_on_tasks() {
    let (s, t) = setup().await;
    let id = create(
        &s,
        &t,
        json!({"title": "Server umziehen", "description": "Plan"}),
    )
    .await;

    let first = mcp_ok(
        &s,
        &t,
        "add_comment",
        json!({"task_id": id, "body": "Stand: Backup läuft."}),
    )
    .await;
    // Without `author`, the token name signs the comment.
    assert_eq!(first["comment"]["author"], "claude");
    assert_eq!(first["comment"]["task_id"], id.as_str());
    assert_eq!(first["comment"]["body"], "Stand: Backup läuft.");
    assert!(first["comment"]["created_at"]
        .as_str()
        .unwrap()
        .ends_with('Z'));
    let second = mcp_ok(
        &s,
        &t,
        "add_comment",
        json!({"task_id": id, "body": "Fertig, DNS umgestellt.", "author": " claude-code@laptop "}),
    )
    .await;
    assert_eq!(second["comment"]["author"], "claude-code@laptop");

    // get_task lists them oldest first; the description is untouched.
    let got = mcp_ok(&s, &t, "get_task", json!({"task_id": id})).await;
    assert_eq!(got["task"]["description"], "Plan");
    let comments = got["task"]["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0]["id"], first["comment"]["id"]);
    assert_eq!(comments[1]["id"], second["comment"]["id"]);
    // Other views of the task carry no comments.
    let listed = mcp_ok(&s, &t, "filter_tasks", json!({})).await;
    assert!(listed["tasks"][0].get("comments").is_none());

    let (code, _) = mcp_err(&s, &t, "add_comment", json!({"task_id": id, "body": "  "})).await;
    assert_eq!(code, "invalid_value");
    let (code, _) = mcp_err(&s, &t, "add_comment", json!({"task_id": id})).await;
    assert_eq!(code, "invalid_arguments");
    let (code, _) = mcp_err(
        &s,
        &t,
        "add_comment",
        json!({"task_id": id, "body": "x", "author": "a".repeat(201)}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");

    // Deleting the task hides its comments; new ones are refused.
    delete_task(&s, &id).await;
    let (code, _) = mcp_err(
        &s,
        &t,
        "add_comment",
        json!({"task_id": id, "body": "zu spät"}),
    )
    .await;
    assert_eq!(code, "not_found");
}

#[tokio::test]
async fn move_and_delete() {
    let (s, t) = setup().await;
    let (area, _, std_project) = structure(&s, &t).await;
    let parent = create(
        &s,
        &t,
        json!({"title": "Eltern", "location": {"kind": "project", "id": std_project}}),
    )
    .await;
    let child = create(&s, &t, json!({"title": "Kind"})).await;

    // Become a subtask: effective location is the parent's.
    let r = mcp_ok(
        &s,
        &t,
        "move_task",
        json!({"task_id": child, "parent_id": parent}),
    )
    .await;
    assert_eq!(r["task"]["parent_id"], parent.as_str());
    assert_eq!(r["task"]["location"]["id"], std_project.as_str());

    // Detach: keeps the effective location.
    let r = mcp_ok(
        &s,
        &t,
        "move_task",
        json!({"task_id": child, "parent_id": null}),
    )
    .await;
    assert_eq!(r["task"]["parent_id"], Value::Null);
    assert_eq!(r["task"]["location"]["id"], std_project.as_str());

    // Move by location (detaches from a parent).
    mcp_ok(
        &s,
        &t,
        "move_task",
        json!({"task_id": child, "parent_id": parent}),
    )
    .await;
    let r = mcp_ok(
        &s,
        &t,
        "move_task",
        json!({"task_id": child, "location": {"kind": "area", "id": area}}),
    )
    .await;
    assert_eq!(r["task"]["parent_id"], Value::Null);
    assert_eq!(r["task"]["location"]["kind"], "area");

    let (code, _) = mcp_err(
        &s,
        &t,
        "move_task",
        json!({"task_id": parent, "parent_id": parent}),
    )
    .await;
    assert_eq!(code, "cycle");
    let (code, _) = mcp_err(&s, &t, "move_task", json!({"task_id": parent})).await;
    assert_eq!(code, "invalid_arguments");

    // Delete cascades to subtasks.
    mcp_ok(
        &s,
        &t,
        "move_task",
        json!({"task_id": child, "parent_id": parent}),
    )
    .await;
    // Agents cannot delete (ZUN-68): the refusal names the way via dropped,
    // and nothing changes.
    let (code, message) = mcp_err(&s, &t, "delete_task", json!({"task_id": parent})).await;
    assert_eq!(code, "delete_not_allowed");
    assert!(message.contains("dropped"), "{message}");
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": parent})).await;
    assert_eq!(r["task"]["progress"]["total"], 1);
    // Deleting in the app cascades to subtasks.
    assert_eq!(delete_task(&s, &parent).await.len(), 2);
    let (code, message) = mcp_err(&s, &t, "get_task", json!({"task_id": child})).await;
    assert_eq!(code, "not_found");
    assert!(message.contains("gelöscht"));
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"include_closed": true})).await;
    assert_eq!(r["count"], 0);
    // History of deleted tasks stays readable.
    let history = mcp_ok(&s, &t, "get_task_history", json!({"task_id": parent})).await;
    assert!(history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["field"] == "deleted" && e["value"] == true));
}

#[tokio::test]
async fn create_task_with_client_ref_is_idempotent() {
    let (s, t) = setup().await;
    let key = "cockpit-capture:mail.inbox:42_a-b";

    let first = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Rechnung prüfen", "client_ref": key}),
    )
    .await;
    assert_eq!(first["existing"], false);
    assert_eq!(first["deleted"], false);
    let id = first["task"]["id"].as_str().unwrap().to_owned();

    // The repeat writes nothing and returns the task created first, even
    // with other parameters.
    let cursor = s.app.cursor();
    let again = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Anders", "status": "done", "client_ref": key}),
    )
    .await;
    assert_eq!(again["existing"], true);
    assert_eq!(again["deleted"], false);
    assert_eq!(again["task"]["id"], id.as_str());
    assert_eq!(again["task"]["title"], "Rechnung prüfen");
    assert_eq!(again["task"]["status"], "open");
    assert_eq!(again["warnings"], json!([]));
    assert_eq!(s.app.cursor(), cursor);

    // Two calls at the same time create one task.
    let (a, b) = tokio::join!(
        mcp_ok(
            &s,
            &t,
            "create_task",
            json!({"title": "Parallel", "client_ref": "p"})
        ),
        mcp_ok(
            &s,
            &t,
            "create_task",
            json!({"title": "Parallel", "client_ref": "p"})
        ),
    );
    assert_eq!(a["task"]["id"], b["task"]["id"]);
    assert_ne!(a["existing"], b["existing"]);

    // Without a key nothing changes: every call creates, no extra fields.
    let plain = mcp_ok(&s, &t, "create_task", json!({"title": "Rechnung prüfen"})).await;
    assert_ne!(plain["task"]["id"], id.as_str());
    assert!(plain.get("existing").is_none());
    assert!(plain.get("deleted").is_none());
    let nulled = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Rechnung prüfen", "client_ref": null}),
    )
    .await;
    assert!(nulled.get("existing").is_none());
    let r = mcp_ok(&s, &t, "filter_tasks", json!({})).await;
    assert_eq!(r["count"], 4);

    // A rejected call keeps the key free.
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "   ", "client_ref": "frei"}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Jetzt", "client_ref": "frei"}),
    )
    .await;
    assert_eq!(r["existing"], false);

    // A deleted task stays the answer to its key.
    delete_task(&s, &id).await;
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Rechnung prüfen", "client_ref": key}),
    )
    .await;
    assert_eq!(r["existing"], true);
    assert_eq!(r["deleted"], true);
    assert_eq!(r["task"]["id"], id.as_str());

    let long = "a".repeat(129);
    for bad in [
        json!(""),
        json!("a b"),
        json!("ä"),
        json!("a/b"),
        json!(long),
        json!(3),
    ] {
        let (code, _) = mcp_err(
            &s,
            &t,
            "create_task",
            json!({"title": "X", "client_ref": bad}),
        )
        .await;
        assert_eq!(code, "invalid_arguments", "{bad}");
    }
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Lang", "client_ref": "a".repeat(128)}),
    )
    .await;
    assert_eq!(r["existing"], false);
}

#[tokio::test]
async fn mcp_changes_reach_sync_clients() {
    let (s, t) = setup().await;
    let before = s.app.cursor();
    let mut events = s.app.subscribe();
    let id = create(&s, &t, json!({"title": "Neu"})).await;
    assert!(events.try_recv().unwrap() > before);
    let pulled = s
        .get(
            &format!("/api/sync/pull?since={before}"),
            Auth::Bearer(BOOTSTRAP),
        )
        .await
        .json();
    let ops = pulled["ops"].as_array().unwrap();
    assert!(!ops.is_empty());
    assert!(ops.iter().all(|o| o["op"]["entity_id"] == id.as_str()));
    assert!(ops
        .iter()
        .all(|o| o["op"]["hlc"].as_str().unwrap().ends_with(":server")));
}

#[tokio::test]
async fn tool_errors_do_not_break_batches() {
    let (s, t) = setup().await;
    let r = mcp_post(
        &s,
        &t,
        json!([
            rpc(
                1,
                "tools/call",
                json!({"name": "get_task", "arguments": {}})
            ),
            rpc(
                2,
                "tools/call",
                json!({"name": "create_task", "arguments": {"title": "Ok"}})
            ),
        ]),
    )
    .await;
    let replies = r.json();
    let replies = replies.as_array().unwrap();
    tool_err(&replies[0]["result"]);
    assert_eq!(replies[1]["result"]["isError"], false);
    let result = mcp_call(&s, &t, "list_structure", json!({})).await;
    assert_eq!(result["isError"], false);
}

/// Pushes an imported task with a ClickUp ID like zunder-import does.
async fn imported_task(s: &TestServer, clickup_id: &str, title: &str) -> String {
    let mut clock = Clock::new(NodeId::new("import").unwrap());
    let id = zunder_core::ids::clickup_entity_id(zunder_core::EntityKind::Task, clickup_id);
    let pushed = ops(&mut clock, |b| {
        b.create_task(NewTask {
            id: Some(id),
            clickup_id: Some(clickup_id.into()),
            ..NewTask::new(title)
        });
    });
    assert_eq!(
        s.push(Auth::Bearer(BOOTSTRAP), &pushed).await.status,
        StatusCode::OK
    );
    id.to_string()
}

#[tokio::test]
async fn parent_id_accepts_clickup_ids() {
    let (s, t) = setup().await;
    let parent = imported_task(&s, "86abc1", "Importierte Eltern").await;

    let child = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Kind", "parent_id": "86abc1"}),
    )
    .await;
    assert_eq!(child["task"]["parent_id"], parent.as_str());

    let loose = create(&s, &t, json!({"title": "Lose"})).await;
    let moved = mcp_ok(
        &s,
        &t,
        "move_task",
        json!({"task_id": loose, "parent_id": "86abc1"}),
    )
    .await;
    assert_eq!(moved["task"]["parent_id"], parent.as_str());

    let r = mcp_ok(&s, &t, "filter_tasks", json!({"parent_id": "86abc1"})).await;
    let mut got = titles(&r);
    got.sort();
    assert_eq!(got, ["Kind", "Lose"]);
    // The UUID still works and an unknown ClickUp ID simply matches nothing.
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"parent_id": parent})).await;
    assert_eq!(r["count"], 2);
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"parent_id": "unbekannt"})).await;
    assert_eq!(r["count"], 0);

    let (code, message) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "X", "parent_id": "unbekannt"}),
    )
    .await;
    assert_eq!(code, "not_found");
    assert!(message.contains("unbekannt"), "{message}");
    let (code, _) = mcp_err(
        &s,
        &t,
        "move_task",
        json!({"task_id": loose, "parent_id": "unbekannt"}),
    )
    .await;
    assert_eq!(code, "not_found");
    // A missing parent given as UUID is still checked by the core.
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "X", "parent_id": "01929c3e-0000-7000-8000-000000000001"}),
    )
    .await;
    assert_eq!(code, "invalid_reference");
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "X", "parent_id": " "}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
}

#[tokio::test]
async fn task_reference_errors_are_invalid_arguments() {
    let (s, t) = setup().await;
    let id = create(&s, &t, json!({"title": "Ziel"})).await;
    for (tool, args) in [
        ("get_task", json!({})),
        ("get_task", json!({"task_id": id, "clickup_id": "86abc1"})),
        ("get_task", json!({"clickup_id": ""})),
        ("update_task", json!({"title": "Neu"})),
        ("start_flame", json!({})),
    ] {
        let (code, message) = mcp_err(&s, &t, tool, args.clone()).await;
        assert_eq!(code, "invalid_arguments", "{tool} {args}: {message}");
    }
}

#[tokio::test]
async fn filter_tasks_pages_orders_and_filters_by_closing_date() {
    let (s, t) = setup().await;
    for days in [10, 9, 8, 2, 1] {
        closed_task(&s, &format!("D{days}"), TaskStatus::Done, days).await;
    }
    create(&s, &t, json!({"title": "Offen"})).await;
    let base = json!({"include_closed": true, "status": ["done"], "limit": 2});
    let page = |offset: u64| {
        let mut args = base.clone();
        args["offset"] = json!(offset);
        let (s, t) = (&s, &t);
        async move { mcp_ok(s, t, "filter_tasks", args).await }
    };
    let r = page(0).await;
    assert_eq!(titles(&r), ["D10", "D9"]);
    assert_eq!(r["total"], 5);
    assert_eq!(r["truncated"], true);
    assert_eq!(r["next_offset"], 2);
    let r = page(2).await;
    assert_eq!(titles(&r), ["D8", "D2"]);
    assert_eq!(r["next_offset"], 4);
    let r = page(4).await;
    assert_eq!(titles(&r), ["D1"]);
    assert_eq!(r["truncated"], false);
    assert_eq!(r["next_offset"], Value::Null);
    assert!(titles(&page(10).await).is_empty());

    // Newest completions first.
    let r = mcp_ok(
        &s,
        &t,
        "filter_tasks",
        json!({"include_closed": true, "status": ["done"], "order_by": "status_changed", "reverse": true, "limit": 3}),
    )
    .await;
    assert_eq!(titles(&r), ["D1", "D2", "D8"]);

    // Closing dates imply include_closed and only match closed tasks.
    let now = zunder_core::hlc::system_time_ms();
    let ago = |days: u64| zunder_server::app::format_ms((now - days * DAY_MS) as i64);
    let f = |args: Value| {
        let (s, t) = (&s, &t);
        async move { titles(&mcp_ok(s, t, "filter_tasks", args).await) }
    };
    assert_eq!(f(json!({"closed_after": ago(3)})).await, ["D2", "D1"]);
    assert_eq!(
        f(json!({"closed_before": ago(5)})).await,
        ["D10", "D9", "D8"]
    );
    assert_eq!(
        f(json!({"closed_after": ago(9), "closed_before": ago(5)})).await,
        ["D8"]
    );
    assert_eq!(f(json!({"closed_after": "2000-01-01"})).await.len(), 5);
    assert!(f(json!({"closed_before": "2000-01-01"})).await.is_empty());

    for bad in [
        json!({"offset": -1}),
        json!({"order_by": "titel"}),
        json!({"reverse": "ja"}),
        json!({"closed_after": "neulich"}),
    ] {
        let (code, _) = mcp_err(&s, &t, "filter_tasks", bad.clone()).await;
        assert_eq!(code, "invalid_arguments", "{bad}");
    }
}

#[tokio::test]
async fn running_flame_can_be_found_and_stopped_without_its_task() {
    let (s, t) = setup().await;
    let (code, message) = mcp_err(&s, &t, "stop_flame", json!({})).await;
    assert_eq!(code, "conflict");
    assert!(message.contains("keine Flamme"), "{message}");

    let a = create(&s, &t, json!({"title": "A"})).await;
    create(&s, &t, json!({"title": "B"})).await;
    mcp_ok(&s, &t, "start_flame", json!({"task_id": a})).await;
    // Closing the task does not hide its running flame.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": a, "status": "done"}),
    )
    .await;
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"flame_running": true})).await;
    assert_eq!(titles(&r), ["A"]);
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"flame_running": false})).await;
    assert_eq!(titles(&r), ["B"]);

    let r = mcp_ok(&s, &t, "stop_flame", json!({})).await;
    assert_eq!(r["running"], false);
    assert_eq!(r["task"]["id"], a.as_str());
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"flame_running": true})).await;
    assert_eq!(r["count"], 0);
    let (code, _) = mcp_err(&s, &t, "stop_flame", json!({})).await;
    assert_eq!(code, "conflict");
}

#[tokio::test]
async fn undated_tasks_can_be_acknowledged() {
    let (s, t) = setup().await;
    let open = create(&s, &t, json!({"title": "A"})).await;
    let marked = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "B", "undated_ack": true}),
    )
    .await;
    assert!(marked["task"]["undated_ack"].is_string());
    create(&s, &t, json!({"title": "C", "due": "2026-10-20"})).await;
    // A mark from 20 weeks ago (client clock and value in the past).
    let old = create(&s, &t, json!({"title": "D"})).await;
    let long_ago = zunder_core::hlc::system_time_ms() - 20 * 7 * DAY_MS;
    let mut clock = Clock::new(NodeId::new("web-alt").unwrap());
    let mut batch = OpBatch::new(&mut clock, long_ago);
    batch.set_task(
        zunder_core::ids::parse_id(&old).unwrap(),
        "undated_ack",
        zunder_core::model::format_rfc3339(
            time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(long_ago) * 1_000_000)
                .unwrap(),
        ),
    );
    let r = s.push(Auth::Bearer(BOOTSTRAP), &batch.into_ops()).await;
    assert!(r.json()["rejected"].as_array().unwrap().is_empty());

    let f = |args: Value| {
        let s = &s;
        let t = &t;
        // Sorted: the old mark makes D the oldest task (smallest HLC).
        async move {
            let mut got = titles(&mcp_ok(s, t, "filter_tasks", args).await);
            got.sort();
            got
        }
    };
    assert_eq!(f(json!({"has_due": true})).await, ["C"]);
    assert_eq!(f(json!({"has_due": false})).await, ["A", "B", "D"]);
    assert_eq!(f(json!({"undated_ack": true})).await, ["B", "D"]);
    assert_eq!(
        f(json!({"has_due": false, "undated_ack": false})).await,
        ["A"]
    );
    // Wiedervorlage: an old mark counts as expired.
    assert_eq!(
        f(json!({"has_due": false, "undated_ack": false, "undated_ack_weeks": 12})).await,
        ["A", "D"]
    );
    assert_eq!(
        f(json!({"undated_ack": true, "undated_ack_weeks": 12})).await,
        ["B"]
    );
    assert_eq!(
        f(json!({"undated_ack": true, "undated_ack_weeks": 21})).await,
        ["B", "D"]
    );

    // true marks now (and renews an old mark), false and null remove it.
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": open, "undated_ack": true}),
    )
    .await;
    assert!(r["task"]["undated_ack"].is_string());
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": old, "undated_ack": true}),
    )
    .await;
    let renewed = r["task"]["undated_ack"].as_str().unwrap();
    let renewed =
        time::OffsetDateTime::parse(renewed, &time::format_description::well_known::Rfc3339)
            .unwrap();
    assert!(renewed.unix_timestamp_nanos() / 1_000_000 > i128::from(long_ago));
    assert_eq!(
        f(json!({"undated_ack": true, "undated_ack_weeks": 1})).await,
        ["A", "B", "D"]
    );
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": open, "undated_ack": false}),
    )
    .await;
    assert_eq!(r["task"]["undated_ack"], Value::Null);
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": old, "undated_ack": null}),
    )
    .await;
    assert_eq!(r["task"]["undated_ack"], Value::Null);
    assert_eq!(f(json!({"undated_ack": true})).await, ["B"]);

    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": open, "undated_ack": "2026-10-12T09:00:00Z"}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    for bad in [
        json!({"undated_ack_weeks": 4}),
        json!({"undated_ack": false, "undated_ack_weeks": 0}),
        json!({"undated_ack": false, "undated_ack_weeks": 521}),
        json!({"has_due": "nein"}),
    ] {
        let (code, _) = mcp_err(&s, &t, "filter_tasks", bad.clone()).await;
        assert_eq!(code, "invalid_arguments", "{bad}");
    }
}

#[tokio::test]
async fn blocked_by_in_both_directions() {
    let (s, t) = setup().await;
    let (_, _, project) = structure(&s, &t).await;
    mcp_ok(
        &s,
        &t,
        "update_project",
        json!({"project_id": project, "key": "UMZ"}),
    )
    .await;
    let offer = create(
        &s,
        &t,
        json!({"title": "Angebot einholen", "location": {"kind": "project", "id": project}}),
    )
    .await;
    let imported = imported_task(&s, "86blk1", "Kartons").await;

    // References, ClickUp IDs and IDs are resolved; repeats dropped.
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Vertrag", "blocked_by": ["umz-1", "86blk1", offer]}),
    )
    .await;
    let contract = r["task"]["id"].as_str().unwrap().to_owned();
    let blockers = r["task"]["blocked_by"].as_array().unwrap();
    assert_eq!(blockers.len(), 2);
    assert_eq!(blockers[0]["id"], offer.as_str());
    assert_eq!(blockers[0]["ref"], "UMZ-1");
    assert_eq!(blockers[0]["title"], "Angebot einholen");
    assert_eq!(blockers[0]["status"], "open");
    assert_eq!(blockers[1]["id"], imported.as_str());

    // The reverse direction is derived.
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": "UMZ-1"})).await;
    assert_eq!(r["task"]["blocks"][0]["id"], contract.as_str());
    assert_eq!(r["task"]["blocked_by"], json!([]));
    let r = mcp_ok(&s, &t, "filter_tasks", json!({"location": "project"})).await;
    let listed = r["tasks"].as_array().unwrap();
    assert_eq!(listed[0]["blocks"][0]["title"], "Vertrag");

    // Waiting for each other is refused with the core's message.
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": offer, "blocked_by": [contract]}),
    )
    .await;
    assert_eq!(code, "cycle");
    assert!(message.contains("Vertrag"), "{message}");
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": offer, "blocked_by": ["UMZ-99"]}),
    )
    .await;
    assert_eq!(code, "not_found");
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": offer, "blocked_by": "UMZ-1"}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");

    // A deleted blocker no longer blocks; null clears the list.
    delete_task(&s, "86blk1").await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": contract})).await;
    assert_eq!(r["task"]["blocked_by"].as_array().unwrap().len(), 1);
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": contract, "blocked_by": null}),
    )
    .await;
    assert_eq!(r["task"]["blocked_by"], json!([]));
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": "UMZ-1"})).await;
    assert_eq!(r["task"]["blocks"], json!([]));
}

#[tokio::test]
async fn status_follows_blockers() {
    let (s, t) = setup().await;
    let first = create(&s, &t, json!({"title": "Angebot einholen"})).await;
    let second = create(&s, &t, json!({"title": "Kartons kaufen"})).await;

    // A task with open blockers starts blocked; the server writes the status.
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Vertrag", "blocked_by": [first, second]}),
    )
    .await;
    assert_eq!(r["task"]["status"], "blocked");
    let contract = r["task"]["id"].as_str().unwrap().to_owned();
    let r = mcp_ok(&s, &t, "get_task_history", json!({"task_id": contract})).await;
    let last = r["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["field"], "status");
    assert_eq!(last["value"], "blocked");
    assert_eq!(last["source"], "server");

    // Resolving one blocker is not enough, the last one opens it.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": first, "status": "done"}),
    )
    .await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": contract})).await;
    assert_eq!(r["task"]["status"], "blocked");
    delete_task(&s, &second).await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": contract})).await;
    assert_eq!(r["task"]["status"], "open");

    // Reopening a blocker blocks it again.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": first, "status": "open"}),
    )
    .await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": contract})).await;
    assert_eq!(r["task"]["status"], "blocked");
}

#[tokio::test]
async fn parent_status_follows_subtasks() {
    let (s, t) = setup().await;
    let (_, dev, _) = structure(&s, &t).await;
    let epic = create(
        &s,
        &t,
        json!({"title": "Epic", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    let a = create(&s, &t, json!({"title": "A", "parent_id": epic})).await;
    let b = create(&s, &t, json!({"title": "B", "parent_id": epic})).await;
    let status = |id: String| {
        let s = &s;
        let t = &t;
        async move {
            mcp_ok(s, t, "get_task", json!({"task_id": id})).await["task"]["status"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };

    // Starting a subtask (here: an agent asking first) starts the epic.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": a, "status": "feedback", "ask_summary": "Welche Variante?"}),
    )
    .await;
    assert_eq!(status(epic.clone()).await, "in_progress");
    let r = mcp_ok(&s, &t, "get_task_history", json!({"task_id": epic})).await;
    let last = r["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["field"], "status");
    assert_eq!(last["source"], "server");

    // Closing one is not enough, the last one completes it.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": a, "status": "done"}),
    )
    .await;
    assert_eq!(status(epic.clone()).await, "in_progress");
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": b, "status": "dropped"}),
    )
    .await;
    assert_eq!(status(epic.clone()).await, "done");
}

// ----- weight, for whom, "Heute nicht" ------------------------------------------------------

#[tokio::test]
async fn weight_and_for_whom_are_optional_and_filterable() {
    let (s, t) = setup().await;
    let plain = mcp_ok(&s, &t, "create_task", json!({"title": "Ohne Einteilung"})).await;
    assert_eq!(plain["task"]["weight"], Value::Null);
    assert_eq!(plain["task"]["for_whom"], Value::Null);
    assert_eq!(plain["task"]["deferrals"], 0);
    let tax = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Steuererklärung", "weight": "glut", "for_whom": "mich"}),
    )
    .await;
    assert_eq!(tax["task"]["weight"], "glut");
    assert_eq!(tax["task"]["for_whom"], "mich");
    create(
        &s,
        &t,
        json!({"title": "Paket für Mama", "weight": "rauch", "for_whom": "andere"}),
    )
    .await;

    let f = |args: Value| {
        let (s, t) = (&s, &t);
        async move { titles(&mcp_ok(s, t, "filter_tasks", args).await) }
    };
    assert_eq!(f(json!({"weight": ["glut"]})).await, ["Steuererklärung"]);
    assert_eq!(
        f(json!({"weight": ["glut", "rauch"]})).await,
        ["Steuererklärung", "Paket für Mama"]
    );
    assert_eq!(f(json!({"for_whom": ["andere"]})).await, ["Paket für Mama"]);
    assert_eq!(f(json!({"has_weight": false})).await, ["Ohne Einteilung"]);
    let (code, _) = mcp_err(&s, &t, "filter_tasks", json!({"weight": ["hoch"]})).await;
    assert_eq!(code, "invalid_arguments");

    // null removes the weighing again.
    let id = tax["task"]["id"].as_str().unwrap();
    let cleared = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "weight": null, "for_whom": "uns"}),
    )
    .await;
    assert_eq!(cleared["task"]["weight"], Value::Null);
    assert_eq!(cleared["task"]["for_whom"], "uns");
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "weight": "wichtig"}),
    )
    .await;
    assert_eq!(code, "invalid_value", "{message}");
}

/// Today in the server's time zone (the tests run with the process's `TZ`).
fn local_today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

#[tokio::test]
async fn defer_task_moves_counts_and_asks_for_a_decision() {
    let (s, t) = setup().await;
    let id = create(
        &s,
        &t,
        json!({"title": "Keller aufräumen", "due": "2020-01-06", "undated_ack": true}),
    )
    .await;
    let tomorrow = (local_today() + chrono::Days::new(1)).to_string();

    let first = mcp_ok(&s, &t, "defer_task", json!({"task_id": id})).await;
    assert_eq!(first["task"]["due"], tomorrow);
    assert_eq!(first["task"]["deferrals"], 1);
    assert_eq!(first["task"]["undated_ack"], Value::Null);
    assert_eq!(first["decision_due_next"], false);

    // Already tomorrow: nothing to put off, nothing counted.
    let (code, _) = mcp_err(&s, &t, "defer_task", json!({"task_id": id})).await;
    assert_eq!(code, "invalid_value");

    // Back into the past, so "next week" moves even on a Sunday (tomorrow is Monday then).
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "due": "2020-01-06"}),
    )
    .await;
    let second = mcp_ok(
        &s,
        &t,
        "defer_task",
        json!({"task_id": id, "until": "next_week"}),
    )
    .await;
    let monday =
        chrono::NaiveDate::parse_from_str(second["task"]["due"].as_str().unwrap(), "%Y-%m-%d")
            .unwrap();
    assert_eq!(chrono::Datelike::weekday(&monday), chrono::Weekday::Mon);
    assert!(monday > local_today() && monday <= local_today() + chrono::Days::new(7));
    assert_eq!(second["task"]["deferrals"], 2);
    assert_eq!(second["decision_due_next"], true);

    // The third deferral is a decision: refused without force, nothing changes.
    let later = (monday + chrono::Days::new(10)).to_string();
    let (code, message) =
        mcp_err(&s, &t, "defer_task", json!({"task_id": id, "until": later})).await;
    assert_eq!(code, "decision_due");
    assert!(message.contains("streichen"), "{message}");
    let unchanged = mcp_ok(&s, &t, "get_task", json!({"task_id": id})).await;
    assert_eq!(unchanged["task"]["deferrals"], 2);

    let forced = mcp_ok(
        &s,
        &t,
        "defer_task",
        json!({"task_id": id, "until": later, "force": true}),
    )
    .await;
    assert_eq!(forced["task"]["due"], later);
    assert_eq!(forced["task"]["deferrals"], 3);
    assert_eq!(
        titles(&mcp_ok(&s, &t, "filter_tasks", json!({"min_deferrals": 3})).await),
        ["Keller aufräumen"]
    );

    // Cut anew: the counter starts over.
    let reset = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "deferrals": 0}),
    )
    .await;
    assert_eq!(reset["task"]["deferrals"], 0);
}

#[tokio::test]
async fn defer_task_moves_planned_on() {
    let (s, t) = setup().await;
    let today = local_today().to_string();
    let tomorrow = (local_today() + chrono::Days::new(1)).to_string();
    let later = (local_today() + chrono::Days::new(14)).to_string();
    let planned = create(&s, &t, json!({"title": "Geplant", "planned_on": today})).await;
    let r = mcp_ok(&s, &t, "defer_task", json!({"task_id": planned})).await;
    assert_eq!(r["task"]["planned_on"], tomorrow);
    assert_eq!(r["task"]["due"], tomorrow);
    assert_eq!(r["task"]["deferrals"], 1);

    // Due later anyway: only the plan moves, and it counts (as in the web UI).
    let deadline = create(
        &s,
        &t,
        json!({"title": "Frist", "planned_on": today, "due": later}),
    )
    .await;
    let r = mcp_ok(&s, &t, "defer_task", json!({"task_id": deadline})).await;
    assert_eq!(r["task"]["planned_on"], tomorrow);
    assert_eq!(r["task"]["due"], later);
    assert_eq!(r["task"]["deferrals"], 1);
    // Now nothing lies before tomorrow: refused, nothing counted.
    let (code, message) = mcp_err(&s, &t, "defer_task", json!({"task_id": deadline})).await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("Tagesplan"), "{message}");
    assert_eq!(task_json(&s, &t, &deadline).await["deferrals"], 1);
}

#[tokio::test]
async fn defer_task_keeps_the_time_and_refuses_bad_targets() {
    let (s, t) = setup().await;
    let id = create(
        &s,
        &t,
        json!({
            "title": "Anrufen",
            "due": "2020-03-02T18:30:00+01:00",
            "remind_at": "2020-03-02T09:00:00+01:00",
        }),
    )
    .await;
    let day = (local_today() + chrono::Days::new(3)).to_string();
    let r = mcp_ok(&s, &t, "defer_task", json!({"task_id": id, "until": day})).await;
    assert_eq!(r["task"]["due"], format!("{day}T18:30:00+01:00"));
    assert_eq!(r["task"]["remind_at"], format!("{day}T09:00:00+01:00"));

    for until in [local_today().to_string(), "morgen".to_owned()] {
        let (code, _) = mcp_err(&s, &t, "defer_task", json!({"task_id": id, "until": until})).await;
        assert_eq!(code, "invalid_arguments", "{until}");
    }
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "status": "done"}),
    )
    .await;
    let (code, _) = mcp_err(
        &s,
        &t,
        "defer_task",
        json!({"task_id": id, "until": "next_week"}),
    )
    .await;
    assert_eq!(code, "invalid_value");
}

// ----- waiting on someone (Zurückgeben) -------------------------------------------------------

#[tokio::test]
async fn waiting_on_blocks_reopens_and_filters() {
    let (s, t) = setup().await;
    // Trimmed; setting it blocks an open task (the server writes the status).
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Bericht für Anna", "weight": "rauch", "waiting_on": "  Anna "}),
    )
    .await;
    assert_eq!(r["task"]["waiting_on"], "Anna");
    assert_eq!(r["task"]["status"], "blocked");
    let report = r["task"]["id"].as_str().unwrap().to_owned();
    let r = mcp_ok(&s, &t, "get_task_history", json!({"task_id": report})).await;
    let last = r["entries"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (last["field"].as_str(), last["source"].as_str()),
        (Some("status"), Some("server"))
    );

    let plain = create(&s, &t, json!({"title": "Folien"})).await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": plain, "waiting_on": "Ben"}),
    )
    .await;
    assert_eq!(r["task"]["status"], "blocked");
    create(&s, &t, json!({"title": "Ohne Wartende"})).await;

    let f = |args: Value| {
        let (s, t) = (&s, &t);
        async move { titles(&mcp_ok(s, t, "filter_tasks", args).await) }
    };
    assert_eq!(
        f(json!({"has_waiting_on": true})).await,
        ["Bericht für Anna", "Folien"]
    );
    assert_eq!(f(json!({"has_waiting_on": false})).await, ["Ohne Wartende"]);
    assert_eq!(f(json!({"waiting_on": "anna"})).await, ["Bericht für Anna"]);
    assert!(f(json!({"waiting_on": "Ann"})).await.is_empty());
    let (code, _) = mcp_err(&s, &t, "filter_tasks", json!({"waiting_on": " "})).await;
    assert_eq!(code, "invalid_arguments");

    // A blank name is null: the answer is there, the task opens again.
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": report, "waiting_on": ""}),
    )
    .await;
    assert_eq!(r["task"]["waiting_on"], Value::Null);
    assert_eq!(r["task"]["status"], "open");
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": plain, "waiting_on": null}),
    )
    .await;
    assert_eq!(r["task"]["status"], "open");

    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": plain, "waiting_on": 7}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": plain, "waiting_on": "x".repeat(501)}),
    )
    .await;
    assert_eq!(code, "invalid_value", "{message}");
}

#[tokio::test]
async fn waiting_on_and_blockers_hold_together() {
    let (s, t) = setup().await;
    let offer = create(&s, &t, json!({"title": "Angebot einholen"})).await;
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Vertrag", "blocked_by": [offer], "waiting_on": "Vermieterin"}),
    )
    .await;
    assert_eq!(r["task"]["status"], "blocked");
    let contract = r["task"]["id"].as_str().unwrap().to_owned();

    // The last blocker done: still waiting on someone, still blocked.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": offer, "status": "done"}),
    )
    .await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": contract})).await;
    assert_eq!(r["task"]["status"], "blocked");

    // Reopened blocker, then the answer: the open blocker still holds it.
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": offer, "status": "open"}),
    )
    .await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": contract, "waiting_on": null}),
    )
    .await;
    assert_eq!(r["task"]["status"], "blocked");
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": offer, "status": "done"}),
    )
    .await;
    let r = mcp_ok(&s, &t, "get_task", json!({"task_id": contract})).await;
    assert_eq!(r["task"]["status"], "open");
}

/// ISO week of a local date (`JJJJ-Www`).
fn iso_week(day: chrono::NaiveDate) -> String {
    let w = chrono::Datelike::iso_week(&day);
    format!("{:04}-W{:02}", w.year(), w.week())
}

#[tokio::test]
async fn week_balance_counts_done_tasks_by_weight_and_for_whom() {
    let (s, t) = setup().await;
    let (_, dev, project) = structure(&s, &t).await;
    let today = local_today();
    let monday = today
        - chrono::Days::new(u64::from(
            chrono::Datelike::weekday(&today).num_days_from_monday(),
        ));

    // Nothing done yet: the current week in the server's zone, all groups at 0.
    let empty = mcp_ok(&s, &t, "week_balance", json!({})).await;
    assert_eq!(empty["week"], iso_week(today));
    assert_eq!(empty["from"], monday.to_string());
    assert_eq!(empty["to"], (monday + chrono::Days::new(6)).to_string());
    assert_eq!(empty["total"], 0);
    assert_eq!(
        empty["by_weight"],
        json!({"brand": 0, "glut": 0, "rauch": 0, "asche": 0, "none": 0})
    );
    assert_eq!(
        empty["by_for_whom"],
        json!({"mich": 0, "uns": 0, "andere": 0, "none": 0})
    );

    let done = |id: String| {
        let s = &s;
        let t = &t;
        async move {
            mcp_ok(
                s,
                t,
                "update_task",
                json!({"task_id": id, "status": "done", "force": true}),
            )
            .await;
        }
    };
    let laufen = create(
        &s,
        &t,
        json!({"title": "Laufen", "weight": "glut", "for_whom": "mich",
               "location": {"kind": "project", "id": project}}),
    )
    .await;
    let schuhe = create(
        &s,
        &t,
        json!({"title": "Schuhe", "weight": "rauch", "parent_id": laufen}),
    )
    .await;
    done(schuhe).await;
    done(laufen).await;
    done(
        create(
            &s,
            &t,
            json!({"title": "Rede", "weight": "rauch", "for_whom": "andere"}),
        )
        .await,
    )
    .await;
    done(create(&s, &t, json!({"title": "Ohne Einteilung"})).await).await;
    // Not counted: dropped, open, dev projects.
    let dropped = create(&s, &t, json!({"title": "Verworfen", "weight": "brand"})).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": dropped, "status": "dropped"}),
    )
    .await;
    create(&s, &t, json!({"title": "Offen", "weight": "glut"})).await;
    let ticket = create(
        &s,
        &t,
        json!({"title": "Ticket", "weight": "rauch", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    done(ticket).await;
    // Done a week ago: the previous week.
    closed_task(&s, "Vorwoche", TaskStatus::Done, 7).await;

    let r = mcp_ok(&s, &t, "week_balance", json!({})).await;
    assert_eq!(r["total"], 4, "{r}");
    assert_eq!(
        r["by_weight"],
        json!({"brand": 0, "glut": 1, "rauch": 2, "asche": 0, "none": 1})
    );
    assert_eq!(
        r["by_for_whom"],
        json!({"mich": 1, "uns": 0, "andere": 1, "none": 2})
    );
    assert_eq!(
        mcp_ok(&s, &t, "week_balance", json!({"week": iso_week(today)})).await,
        r
    );
    let before = mcp_ok(
        &s,
        &t,
        "week_balance",
        json!({"week": iso_week(today - chrono::Days::new(7))}),
    )
    .await;
    assert_eq!(before["total"], 1);
    assert_eq!(before["by_weight"]["none"], 1);
    assert_eq!(before["from"], (monday - chrono::Days::new(7)).to_string());

    for bad in [
        json!({"week": "2025-W53"}),
        json!({"week": "2026W44"}),
        json!({"week": 44}),
    ] {
        let (code, message) = mcp_err(&s, &t, "week_balance", bad.clone()).await;
        assert_eq!(code, "invalid_arguments", "{bad}: {message}");
    }
    let (code, _) = mcp_err(&s, &t, "week_balance", json!({"from": "2026-10-26"})).await;
    assert_eq!(code, "invalid_arguments");
}

// ----- Ziele, Tagesplan, Ziel-Input, Logbuch ----------------------------------------------

async fn goal(s: &TestServer, t: &str, args: Value) -> String {
    let r = mcp_ok(s, t, "create_goal", args).await;
    r["goal"]["id"].as_str().unwrap().to_owned()
}

async fn task_json(s: &TestServer, t: &str, id: &str) -> Value {
    mcp_ok(s, t, "get_task", json!({"task_id": id})).await["task"].clone()
}

/// Writes a finished flame of `minutes` at local noon of `day` (as the
/// server does when a flame ends).
async fn flame_at_noon(s: &TestServer, id: &str, flames: &[(chrono::NaiveDate, i64)]) {
    use chrono::TimeZone;
    let log: Vec<Value> = flames
        .iter()
        .map(|(day, minutes)| {
            let start = chrono::Local
                .from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap())
                .earliest()
                .unwrap();
            let end = start + chrono::Duration::minutes(*minutes);
            json!({"start": start.to_rfc3339(), "end": end.to_rfc3339()})
        })
        .collect();
    let id = zunder_core::ids::parse_id(id).unwrap();
    let log = Value::Array(log);
    let (_, result) = s
        .app
        .mutate(zunder_server::Source::Server, move |_state, batch| {
            batch.set_task(id, "flame_log", log);
            Ok(())
        })
        .await
        .unwrap();
    assert!(result.is_fully_accepted());
}

#[tokio::test]
async fn create_and_list_goals() {
    let (s, t) = setup().await;
    let fit = mcp_ok(
        &s,
        &t,
        "create_goal",
        json!({"name": "Fit bleiben", "emoji": "🏃", "lead": "Laufen", "lead_per_week": 3,
               "storm": "Bequemlichkeit", "starts_on": "2026-01-05", "ends_on": "2026-12-31",
               "rank": "b"}),
    )
    .await;
    let g = &fit["goal"];
    assert_eq!(g["name"], "Fit bleiben");
    assert_eq!(g["emoji"], "🏃");
    assert_eq!(g["lead"], "Laufen");
    assert_eq!(g["lead_per_week"], 3);
    assert_eq!(g["storm"], "Bequemlichkeit");
    assert_eq!(g["starts_on"], "2026-01-05");
    assert_eq!(g["ends_on"], "2026-12-31");
    assert_eq!(g["state"], "active");
    assert_eq!(g["rank"], "b");
    assert_eq!(g["deleted"], false);

    let blog = goal(&s, &t, json!({"name": "Blog", "rank": "a"})).await;
    let r = mcp_ok(&s, &t, "list_goals", json!({})).await;
    let names: Vec<&str> = r["goals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Blog", "Fit bleiben"]);
    assert_eq!(r["goals"][0]["id"], blog.as_str());

    for (args, tool) in [
        (json!({"emoji": "x"}), "create_goal"),
        (json!({"name": "A", "unbekannt": 1}), "create_goal"),
    ] {
        let (code, _) = mcp_err(&s, &t, tool, args).await;
        assert_eq!(code, "invalid_arguments");
    }
    for bad in [
        json!({"name": "A", "lead_per_week": 0}),
        json!({"name": "A", "lead_per_week": 100}),
        json!({"name": "A", "starts_on": "morgen"}),
    ] {
        let (code, _) = mcp_err(&s, &t, "create_goal", bad.clone()).await;
        assert!(
            ["invalid_value", "invalid_arguments"].contains(&code.as_str()),
            "{bad}"
        );
    }
    assert_eq!(
        mcp_ok(&s, &t, "list_goals", json!({})).await["goals"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "rejected goals leave nothing behind"
    );
}

#[tokio::test]
async fn update_goal_closes() {
    let (s, t) = setup().await;
    let id = goal(
        &s,
        &t,
        json!({"name": "Blog", "emoji": "🎤", "lead_per_week": 2}),
    )
    .await;
    let r = mcp_ok(
        &s,
        &t,
        "update_goal",
        json!({"goal_id": id, "emoji": null, "lead_per_week": null, "storm": "Zeit", "state": "closed"}),
    )
    .await;
    assert_eq!(r["goal"]["state"], "closed");
    assert_eq!(r["goal"]["emoji"], Value::Null);
    assert_eq!(r["goal"]["lead_per_week"], Value::Null);
    assert_eq!(r["goal"]["storm"], "Zeit");

    let open = mcp_ok(&s, &t, "list_goals", json!({})).await;
    assert!(open["goals"].as_array().unwrap().is_empty());
    let all = mcp_ok(&s, &t, "list_goals", json!({"include_closed": true})).await;
    assert_eq!(all["goals"][0]["id"], id.as_str());

    let reopened = mcp_ok(
        &s,
        &t,
        "update_goal",
        json!({"goal_id": id, "state": "active"}),
    )
    .await;
    assert_eq!(reopened["goal"]["state"], "active");

    let (code, _) = mcp_err(&s, &t, "update_goal", json!({"goal_id": id})).await;
    assert_eq!(code, "invalid_arguments");
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_goal",
        json!({"goal_id": zunder_core::ids::new_id().to_string(), "name": "X"}),
    )
    .await;
    assert_eq!(code, "not_found");
}

#[tokio::test]
async fn plan_day_orders_and_clears_leftovers() {
    let (s, t) = setup().await;
    let today = local_today();
    let yesterday = (today - chrono::Days::new(1)).to_string();
    let today_s = today.to_string();
    let a = create(&s, &t, json!({"title": "A"})).await;
    let b = create(&s, &t, json!({"title": "B"})).await;
    let c = create(&s, &t, json!({"title": "C"})).await;
    let old = create(&s, &t, json!({"title": "Rest", "planned_on": yesterday})).await;
    let done = create(&s, &t, json!({"title": "Erledigt", "planned_on": today_s})).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": done, "status": "done"}),
    )
    .await;
    let closed_old = create(
        &s,
        &t,
        json!({"title": "Alt erledigt", "planned_on": yesterday}),
    )
    .await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": closed_old, "status": "dropped"}),
    )
    .await;

    let r = mcp_ok(&s, &t, "plan_day", json!({"task_ids": [c, a]})).await;
    assert_eq!(r["date"], today_s.as_str());
    let items: Vec<&str> = r["today"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(items, ["C", "A"]);
    assert_eq!(r["today"]["focus"]["title"], "C");
    assert_eq!(r["today"]["has_plan"], true);
    assert_eq!(r["today"]["plan_done"], false);

    assert_eq!(task_json(&s, &t, &c).await["planned_on"], today_s.as_str());
    assert_eq!(task_json(&s, &t, &c).await["day_rank"], "00005");
    assert_eq!(task_json(&s, &t, &a).await["day_rank"], "00015");
    // Not in the list: the leftover falls out of Heute, B was never planned.
    let rest = task_json(&s, &t, &old).await;
    assert_eq!(rest["planned_on"], Value::Null);
    assert_eq!(rest["day_rank"], Value::Null);
    assert_eq!(task_json(&s, &t, &b).await["planned_on"], Value::Null);
    // Closed tasks keep their day.
    assert_eq!(
        task_json(&s, &t, &done).await["planned_on"],
        today_s.as_str()
    );
    assert_eq!(
        task_json(&s, &t, &closed_old).await["planned_on"],
        yesterday.as_str()
    );

    // A new call decides the whole day again.
    let r = mcp_ok(
        &s,
        &t,
        "plan_day",
        json!({"task_ids": [b, a], "date": today_s}),
    )
    .await;
    assert_eq!(r["today"]["items"][0]["id"], b.as_str());
    assert_eq!(r["today"]["items"][1]["id"], a.as_str());
    assert_eq!(r["today"]["items"].as_array().unwrap().len(), 2);
    assert_eq!(task_json(&s, &t, &c).await["planned_on"], Value::Null);

    // An empty list clears the open plan.
    let r = mcp_ok(&s, &t, "plan_day", json!({"task_ids": []})).await;
    assert!(r["today"]["items"].as_array().unwrap().is_empty());
    assert_eq!(task_json(&s, &t, &a).await["planned_on"], Value::Null);
    assert_eq!(
        task_json(&s, &t, &done).await["planned_on"],
        today_s.as_str()
    );
}

#[tokio::test]
async fn plan_day_rejects_unknown_or_closed_task_and_writes_nothing() {
    let (s, t) = setup().await;
    let ok = create(&s, &t, json!({"title": "Gut"})).await;
    let leftover = create(&s, &t, json!({"title": "Rest", "planned_on": "2020-01-01"})).await;
    let done = create(&s, &t, json!({"title": "Fertig"})).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": done, "status": "done"}),
    )
    .await;
    let dropped = create(&s, &t, json!({"title": "Verworfen"})).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": dropped, "status": "dropped"}),
    )
    .await;
    let gone = create(&s, &t, json!({"title": "Gelöscht"})).await;
    delete_task(&s, &gone).await;
    let unknown = zunder_core::ids::new_id().to_string();

    let cases = [
        (json!({"task_ids": [ok, unknown]}), "unknown id"),
        (
            json!({"task_ids": [ok, "ZUN-999"]}),
            "unresolvable reference",
        ),
        (json!({"task_ids": [ok, gone]}), "deleted"),
        (json!({"task_ids": [ok, done]}), "done"),
        (json!({"task_ids": [ok, dropped]}), "dropped"),
        (json!({"task_ids": [ok, ok]}), "duplicate"),
        (json!({"task_ids": [ok], "date": "morgen"}), "bad date"),
        (json!({"task_ids": [ok], "date": ""}), "empty date"),
        (json!({"task_ids": "A"}), "not a list"),
        (json!({"task_ids": [ok, ""]}), "empty entry"),
    ];
    for (args, what) in cases {
        let (code, message) = mcp_err(&s, &t, "plan_day", args).await;
        assert!(!code.is_empty() && !message.is_empty(), "{what}");
        let planned = task_json(&s, &t, &ok).await;
        assert_eq!(
            planned["planned_on"],
            Value::Null,
            "{what}: nothing written"
        );
        assert_eq!(planned["day_rank"], Value::Null, "{what}: nothing written");
        assert_eq!(
            task_json(&s, &t, &leftover).await["planned_on"],
            "2020-01-01",
            "{what}: leftover untouched"
        );
    }
    let (code, message) = mcp_err(&s, &t, "plan_day", json!({"task_ids": [ok, done]})).await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("Fertig"), "{message}");
    let (code, _) = mcp_err(&s, &t, "plan_day", json!({"task_ids": [unknown]})).await;
    assert_eq!(code, "not_found");
    let (code, _) = mcp_err(&s, &t, "plan_day", json!({})).await;
    assert_eq!(code, "invalid_arguments");
}

#[tokio::test]
async fn goal_input_counts_done_and_flames() {
    let (s, t) = setup().await;
    let today = local_today();
    let g = goal(
        &s,
        &t,
        json!({"name": "Blog", "emoji": "🎤", "lead_per_week": 2, "rank": "a"}),
    )
    .await;
    let other = goal(&s, &t, json!({"name": "Fit", "rank": "b"})).await;
    let first = create(&s, &t, json!({"title": "Gliederung", "goal_id": g})).await;
    let root = create(&s, &t, json!({"title": "Artikel", "goal_id": g})).await;
    let child = create(&s, &t, json!({"title": "Entwurf", "parent_id": root})).await;
    // Still open: the root stays open instead of following its last subtask to done.
    create(&s, &t, json!({"title": "Bilder", "parent_id": root})).await;
    let loose = create(&s, &t, json!({"title": "Ohne Ziel"})).await;
    for id in [&first, &child, &loose] {
        mcp_ok(
            &s,
            &t,
            "update_task",
            json!({"task_id": id, "status": "done"}),
        )
        .await;
    }
    flame_at_noon(&s, &first, &[(today, 25)]).await;
    flame_at_noon(&s, &root, &[(today, 10)]).await;
    flame_at_noon(&s, &loose, &[(today, 99)]).await;

    let r = mcp_ok(&s, &t, "goal_input", json!({})).await;
    assert_eq!(r["week"], iso_week(today));
    let goals = r["goals"].as_array().unwrap();
    assert_eq!(goals.len(), 2);
    assert_eq!(goals[0]["goal_id"], g.as_str());
    assert_eq!(goals[0]["name"], "Blog");
    assert_eq!(goals[0]["emoji"], "🎤");
    assert_eq!(goals[0]["done"], 2, "own task and inherited subtask");
    assert_eq!(goals[0]["minutes"], 35);
    assert_eq!(goals[0]["lead_per_week"], 2);
    assert_eq!(goals[0]["reached"], true);
    assert_eq!(goals[1]["goal_id"], other.as_str());
    assert_eq!(goals[1]["done"], 0);
    assert_eq!(goals[1]["minutes"], 0);
    assert_eq!(goals[1]["reached"], false);

    let last = iso_week(today - chrono::Days::new(7));
    let before = mcp_ok(&s, &t, "goal_input", json!({"week": last})).await;
    assert_eq!(before["week"], last.as_str());
    assert_eq!(before["goals"][0]["done"], 0);
    assert_eq!(before["goals"][0]["minutes"], 0);

    let (code, _) = mcp_err(&s, &t, "goal_input", json!({"week": "2026W44"})).await;
    assert_eq!(code, "invalid_arguments");
}

#[tokio::test]
async fn done_log_lists_done_and_worked() {
    let (s, t) = setup().await;
    let today = local_today();
    let (area, dev, _) = structure(&s, &t).await;
    let keyed = mcp_ok(
        &s,
        &t,
        "create_project",
        json!({"name": "Logbuch", "area_id": area, "key": "LOG"}),
    )
    .await["project"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let g = goal(&s, &t, json!({"name": "Fit", "emoji": "🏃"})).await;
    let done = create(
        &s,
        &t,
        json!({"title": "Krafttraining", "goal_id": g, "location": {"kind": "project", "id": keyed}}),
    )
    .await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": done, "status": "done"}),
    )
    .await;
    let worked = create(&s, &t, json!({"title": "Funkgeräte prüfen"})).await;
    let ticket = create(
        &s,
        &t,
        json!({"title": "Ticket", "location": {"kind": "project", "id": dev}}),
    )
    .await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": ticket, "status": "done"}),
    )
    .await;
    flame_at_noon(&s, &done, &[(today, 15)]).await;
    flame_at_noon(
        &s,
        &worked,
        &[(today, 20), (today - chrono::Days::new(2), 5)],
    )
    .await;

    let r = mcp_ok(&s, &t, "done_log", json!({})).await;
    assert_eq!(r["to"], today.to_string());
    assert_eq!(r["from"], (today - chrono::Days::new(13)).to_string());
    let days = r["days"].as_array().unwrap();
    assert_eq!(days.len(), 2, "{r}");
    let day = &days[0];
    assert_eq!(day["date"], today.to_string());
    assert_eq!(day["minutes"], 35);
    let done_entries = day["done"].as_array().unwrap();
    assert_eq!(done_entries.len(), 1, "dev project task left out: {r}");
    assert_eq!(done_entries[0]["task_id"], done.as_str());
    assert_eq!(done_entries[0]["title"], "Krafttraining");
    assert_eq!(done_entries[0]["ref"], "LOG-1");
    assert_eq!(done_entries[0]["minutes"], 15);
    assert_eq!(done_entries[0]["goal"]["emoji"], "🏃");
    assert_eq!(done_entries[0]["goal"]["name"], "Fit");
    assert_eq!(done_entries[0]["goal"]["id"], g.as_str());
    let worked_entries = day["worked"].as_array().unwrap();
    assert_eq!(worked_entries[0]["title"], "Funkgeräte prüfen");
    assert_eq!(worked_entries[0]["ref"], Value::Null);
    assert_eq!(worked_entries[0]["minutes"], 20);
    assert_eq!(worked_entries[0]["goal"], Value::Null);
    assert_eq!(days[1]["date"], (today - chrono::Days::new(2)).to_string());
    assert_eq!(days[1]["worked"][0]["minutes"], 5);

    let one = mcp_ok(
        &s,
        &t,
        "done_log",
        json!({"from": today.to_string(), "to": today.to_string()}),
    )
    .await;
    assert_eq!(one["days"].as_array().unwrap().len(), 1);
    // Exactly 92 days are fine, 93 are too many.
    let span = |days: u64| json!({"from": (today - chrono::Days::new(days - 1)).to_string(), "to": today.to_string()});
    mcp_ok(&s, &t, "done_log", span(92)).await;
    for bad in [
        span(93),
        json!({"from": "2026-11-23", "to": "2026-11-22"}),
        json!({"from": "gestern"}),
    ] {
        let (code, message) = mcp_err(&s, &t, "done_log", bad.clone()).await;
        assert_eq!(code, "invalid_arguments", "{bad}: {message}");
    }
}

#[tokio::test]
async fn filter_tasks_by_goal_none() {
    let (s, t) = setup().await;
    let today_s = local_today().to_string();
    let g = goal(&s, &t, json!({"name": "Blog", "emoji": "🎤"})).await;
    let a = create(&s, &t, json!({"title": "A", "goal_id": g})).await;
    let child = create(&s, &t, json!({"title": "B", "parent_id": a})).await;
    create(&s, &t, json!({"title": "C"})).await;
    let created = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "D", "planned_on": today_s, "day_rank": "00005"}),
    )
    .await;
    assert_eq!(created["task"]["planned_on"], today_s.as_str());
    assert_eq!(created["task"]["day_rank"], "00005");
    assert_eq!(created["task"]["goal"], Value::Null);

    let mut with_goal = titles(&mcp_ok(&s, &t, "filter_tasks", json!({"goal_id": g})).await);
    with_goal.sort();
    assert_eq!(with_goal, ["A", "B"], "the subtask inherits the goal");
    let mut without = titles(&mcp_ok(&s, &t, "filter_tasks", json!({"goal_id": "none"})).await);
    without.sort();
    assert_eq!(without, ["C", "D"]);
    let planned = mcp_ok(&s, &t, "filter_tasks", json!({"planned_on": today_s})).await;
    assert_eq!(titles(&planned), ["D"]);

    let view = task_json(&s, &t, &child).await;
    assert_eq!(view["goal_id"], Value::Null);
    assert_eq!(
        view["goal"],
        json!({"id": g, "name": "Blog", "emoji": "🎤"})
    );

    // null removes the goal; the filter follows.
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": a, "goal_id": null}),
    )
    .await;
    assert_eq!(r["task"]["goal"], Value::Null);
    assert!(titles(&mcp_ok(&s, &t, "filter_tasks", json!({"goal_id": g})).await).is_empty());
    mcp_ok(&s, &t, "update_task", json!({"task_id": a, "goal_id": g})).await;
    assert_eq!(
        titles(&mcp_ok(&s, &t, "filter_tasks", json!({"goal_id": g})).await).len(),
        2
    );

    for bad in [
        json!({"goal_id": "irgendwas"}),
        json!({"planned_on": "heute"}),
    ] {
        let (code, _) = mcp_err(&s, &t, "filter_tasks", bad.clone()).await;
        assert_eq!(code, "invalid_arguments", "{bad}");
    }
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": a, "goal_id": zunder_core::ids::new_id().to_string()}),
    )
    .await;
    assert!(!code.is_empty());
}

#[tokio::test]
async fn update_task_rejects_flame_log() {
    let (s, t) = setup().await;
    let id = create(&s, &t, json!({"title": "A"})).await;
    let log = json!([{"start": "2026-11-23T10:00:00Z", "end": "2026-11-23T10:30:00Z"}]);
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "flame_log": log}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("Flammen-Historie"), "{message}");
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "B", "flame_log": log}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert!(task_json(&s, &t, &id).await["flame_log"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn update_task_patches_description_and_plan() {
    let (s, t) = setup().await;
    let id = create(
        &s,
        &t,
        json!({"title": "A", "description": "## Kontext\nalt\n\n## Zu tun\n- eins", "plan": "Stand 1"}),
    )
    .await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": id,
            "description_patch": [
                {"op": "replace", "old": "alt", "new": "neu"},
                {"op": "append", "text": "## Notizen\n- 11.12.: ja"}
            ],
            "plan_patch": [{"op": "replace", "old": "Stand 1", "new": "Stand 2"}]}),
    )
    .await;
    assert_eq!(
        r["task"]["description"],
        "## Kontext\nneu\n\n## Zu tun\n- eins\n\n## Notizen\n- 11.12.: ja"
    );
    assert_eq!(r["task"]["plan"], "Stand 2");

    // A missed anchor (absent or ambiguous) writes nothing, not even the other steps.
    for old in ["fehlt", "\n"] {
        let (code, message) = mcp_err(
            &s,
            &t,
            "update_task",
            json!({"task_id": id, "title": "B",
                "plan_patch": [{"op": "append", "text": "mehr"}],
                "description_patch": [{"op": "replace", "old": old, "new": "x"}]}),
        )
        .await;
        assert_eq!(code, "patch_miss");
        assert!(message.contains("Lies die Aufgabe neu"), "{message}");
    }
    let task = task_json(&s, &t, &id).await;
    assert_eq!(task["title"], "A");
    assert_eq!(task["plan"], "Stand 2");

    // Not next to the whole field, and append onto an empty field.
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": id, "plan": "x", "plan_patch": [{"op": "append", "text": "y"}]}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    let other = create(&s, &t, json!({"title": "C"})).await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": other, "plan_patch": [{"op": "append", "text": "erst"}]}),
    )
    .await;
    assert_eq!(r["task"]["plan"], "erst");
    let (code, _) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": other, "plan_patch": [{"op": "replace", "old": "erst"}]}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
}

// ----- structured questions (ask) --------------------------------------------------------

/// A task in the dev project of [`structure`].
async fn dev_task(s: &TestServer, t: &str, title: &str) -> String {
    let (_, dev, _) = structure(s, t).await;
    create(
        s,
        t,
        json!({"title": title, "location": {"kind": "project", "id": dev}}),
    )
    .await
}

fn two_questions() -> Value {
    json!([
        {"header": "Backend", "question": "Welches Backend für den Cache?",
         "options": [{"label": "SQLite", "description": "liegt schon im Projekt"},
                     {"label": "Postgres", "description": "skaliert, braucht Container"}],
         "recommended": 0},
        {"question": "Alte Einträge migrieren?", "options": [{"label": "Ja"}, {"label": "Nein"}],
         "multi": true},
    ])
}

async fn comments(s: &TestServer, t: &str, id: &str) -> Vec<Value> {
    task_json(s, t, id).await["comments"]
        .as_array()
        .unwrap()
        .clone()
}

#[tokio::test]
async fn structured_feedback_writes_the_question_comment() {
    let (s, t) = setup().await;
    let task = dev_task(&s, &t, "Cache").await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "questions": two_questions(),
               "context": "Hintergrund"}),
    )
    .await;
    assert_eq!(r["task"]["status"], "feedback");
    assert_eq!(r["task"]["ask_summary"], "Welches Backend für den Cache?");
    assert!(r["answer_wait"]["token"]
        .as_str()
        .unwrap()
        .starts_with("za_"));

    let all = comments(&s, &t, &task).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let c = &all[0];
    assert_eq!(c["ask"]["questions"], two_questions());
    assert_eq!(c["ask"]["context"], "Hintergrund");
    assert_eq!(c["ask"]["kind"], "questions");
    // Signed like add_comment without author.
    assert_eq!(c["author"], "claude");
    assert!(c.get("answers").is_none(), "{c}");
    let body = c["body"].as_str().unwrap();
    for part in [
        "Hintergrund",
        "Welches Backend für den Cache?",
        "SQLite (empfohlen)",
        "liegt schon im Projekt",
        "Alte Einträge migrieren?",
        "Nein",
    ] {
        assert!(body.contains(part), "{part:?} not in {body}");
    }
    assert!(body.find("Hintergrund") < body.find("Welches Backend"));

    // A plain comment carries no ask.
    let plain = mcp_ok(
        &s,
        &t,
        "add_comment",
        json!({"task_id": task, "body": "Nachtrag"}),
    )
    .await;
    assert!(plain["comment"].get("ask").is_none(), "{plain}");

    // Asking again while it waits: a new question comment and a fresh token.
    let again = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback",
               "questions": [{"question": "Doch Redis?", "options": [{"label": "Ja"}, {"label": "Nein"}]}]}),
    )
    .await;
    assert_eq!(again["task"]["ask_summary"], "Doch Redis?");
    assert_ne!(again["answer_wait"]["token"], r["answer_wait"]["token"]);
    let all = comments(&s, &t, &task).await;
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(all[2]["ask"]["questions"][0]["question"], "Doch Redis?");
    assert!(all[2]["ask"].get("context").is_none(), "{}", all[2]);
}

#[tokio::test]
async fn structured_feedback_on_create() {
    let (s, t) = setup().await;
    let (_, dev, std_project) = structure(&s, &t).await;
    let r = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Cache", "status": "feedback", "questions": two_questions(),
               "location": {"kind": "project", "id": dev}}),
    )
    .await;
    let id = r["task"]["id"].as_str().unwrap().to_owned();
    assert_eq!(r["task"]["ask_summary"], "Welches Backend für den Cache?");
    assert!(r["answer_wait"]["token"].as_str().is_some(), "{r}");
    let all = comments(&s, &t, &id).await;
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["ask"]["questions"], two_questions());
    assert_eq!(all[0]["author"], "claude");

    // Outside a dev project the core still says dev_only, nothing is written.
    let (code, _) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Frage", "status": "feedback", "questions": two_questions(),
               "location": {"kind": "project", "id": std_project}}),
    )
    .await;
    assert_eq!(code, "dev_only");
    let listed = mcp_ok(&s, &t, "filter_tasks", json!({})).await;
    assert_eq!(titles(&listed), ["Cache"]);
}

#[tokio::test]
async fn approval_feedback() {
    let (s, t) = setup().await;
    let task = dev_task(&s, &t, "ADR").await;
    let draft = "# ADR-0129\n\nGEHEIMER ENTWURFSTEXT";
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback",
               "approval": {
                   "document": {"title": "ADR-0129 Freigaben je Server", "markdown": draft},
                   "decisions": [{"text": "Ablehnung wird gemerkt"},
                                 {"text": "Update mit mehreren Servern: je Server fragen"}],
                   "notes": ["HUEL-02 läuft unabhängig davon schon."]}}),
    )
    .await;
    assert_eq!(
        r["task"]["ask_summary"],
        "Entwurf freigeben: ADR-0129 Freigaben je Server"
    );
    assert!(r["answer_wait"]["token"].as_str().is_some(), "{r}");
    let all = comments(&s, &t, &task).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let c = &all[0];
    assert_eq!(c["ask"]["kind"], "approval");
    // The agent wrote the draft: get_task hands back its length, not the text.
    assert!(c["ask"]["document"].get("markdown").is_none(), "{c}");
    assert_eq!(
        c["ask"]["document"]["markdown_chars"],
        draft.chars().count()
    );
    assert_eq!(
        c["ask"]["document"]["title"],
        "ADR-0129 Freigaben je Server"
    );
    // Sync clients (the web) still get the whole draft.
    let snap = s.get("/api/snapshot", Auth::Bearer(BOOTSTRAP)).await.json();
    let stored = snap["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["entity"] == "comment" && e["entity_id"] == c["id"])
        .unwrap();
    assert_eq!(
        stored["fields"]["ask"]["value"]["document"]["markdown"],
        draft
    );
    assert_eq!(
        c["ask"]["decisions"][1]["text"],
        "Update mit mehreren Servern: je Server fragen"
    );
    assert_eq!(
        c["ask"]["notes"][0],
        "HUEL-02 läuft unabhängig davon schon."
    );
    let body = c["body"].as_str().unwrap();
    for part in [
        "ADR-0129 Freigaben je Server",
        "Ablehnung wird gemerkt",
        "Update mit mehreren Servern: je Server fragen",
        "HUEL-02 läuft unabhängig davon schon.",
    ] {
        assert!(body.contains(part), "{part:?} not in {body}");
    }
    assert!(!body.contains("GEHEIMER ENTWURFSTEXT"), "{body}");

    // A long title is cut to one line of 120 characters.
    let other = create(&s, &t, json!({"title": "Lang", "parent_id": task})).await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": other, "status": "feedback",
               "approval": {"document": {"title": "T".repeat(120), "url": "https://example.org/adr"}}}),
    )
    .await;
    let summary = r["task"]["ask_summary"].as_str().unwrap();
    assert_eq!(summary.chars().count(), 120, "{summary}");
    assert!(summary.starts_with("Entwurf freigeben: TTT"), "{summary}");
    assert!(summary.ends_with('…'), "{summary}");
    let body = comments(&s, &t, &other).await[0]["body"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(body.contains("https://example.org/adr"), "{body}");
}

#[tokio::test]
async fn explicit_summary_wins() {
    let (s, t) = setup().await;
    let task = dev_task(&s, &t, "Cache").await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "questions": two_questions(),
               "ask_summary": "Cache-Backend wählen"}),
    )
    .await;
    assert_eq!(r["task"]["ask_summary"], "Cache-Backend wählen");

    // The first question becomes one line of at most 120 characters.
    let long = format!("Zeile eins\nZeile zwei {}", "x".repeat(200));
    let other = create(&s, &t, json!({"title": "Lang", "parent_id": task})).await;
    let r = mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": other, "status": "feedback", "ask_summary": null,
               "questions": [{"question": long, "options": [{"label": "A"}, {"label": "B"}]}]}),
    )
    .await;
    let summary = r["task"]["ask_summary"].as_str().unwrap();
    assert_eq!(summary.chars().count(), 120, "{summary}");
    assert!(summary.starts_with("Zeile eins Zeile zwei xx"), "{summary}");
    assert!(summary.ends_with('…'), "{summary}");
}

#[tokio::test]
async fn invalid_questions_change_nothing() {
    let (s, t) = setup().await;
    let task = dev_task(&s, &t, "Cache").await;
    let five = json!(vec![
        json!({"question": "F?", "options": [{"label": "A"}, {"label": "B"}]});
        5
    ]);
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "questions": five}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("höchstens 4 Fragen"), "{message}");

    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "approval": {"decisions": []}}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert!(message.contains("„document“"), "{message}");

    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback",
               "approval": {"document": {"title": "T", "markdown": "M"}, "questions": []}}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    assert!(message.contains("questions"), "{message}");

    let got = task_json(&s, &t, &task).await;
    assert_eq!(got["status"], "open");
    assert!(got["ask_summary"].is_null(), "{got}");
    assert!(got["comments"].as_array().unwrap().is_empty(), "{got}");
}

#[tokio::test]
async fn questions_only_when_entering_feedback() {
    let (s, t) = setup().await;
    let task = dev_task(&s, &t, "Cache").await;
    for args in [
        json!({"task_id": task, "questions": two_questions()}),
        json!({"task_id": task, "status": "in_progress", "questions": two_questions()}),
        json!({"task_id": task, "approval": {"document": {"title": "T", "markdown": "M"}}}),
        json!({"task_id": task, "context": "Hintergrund"}),
    ] {
        let (code, message) = mcp_err(&s, &t, "update_task", args.clone()).await;
        assert_eq!(code, "invalid_arguments", "{args}");
        assert!(
            message.contains("nur zusammen mit status: feedback"),
            "{message}"
        );
    }
    let (code, message) = mcp_err(
        &s,
        &t,
        "create_task",
        json!({"title": "Frage", "questions": two_questions()}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    assert!(
        message.contains("nur zusammen mit status: feedback"),
        "{message}"
    );
    // Background alone is no question.
    let (code, message) = mcp_err(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback", "ask_summary": "Frage?", "context": "Hintergrund"}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    assert!(message.contains("context"), "{message}");

    let got = task_json(&s, &t, &task).await;
    assert_eq!(got["status"], "open");
    assert!(got["comments"].as_array().unwrap().is_empty(), "{got}");
}

#[tokio::test]
async fn large_document_fits() {
    let (s, t) = setup().await;
    let task = dev_task(&s, &t, "Entwurf").await;
    let draft = "x".repeat(200_000);
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "feedback",
               "approval": {"document": {"title": "Großer Entwurf", "markdown": draft}},
               "context": "y".repeat(20_000)}),
    )
    .await;
    let c = &comments(&s, &t, &task).await[0];
    assert_eq!(c["ask"]["document"]["markdown_chars"], 200_000);
    assert!(c["ask"]["document"].get("markdown").is_none(), "{c}");
    assert!(c["body"].as_str().unwrap().len() < 25_000);
}
