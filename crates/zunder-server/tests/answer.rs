//! Waiting for the owner's answer (`GET /ask/v1/answer`): an agent that sets
//! a task to `feedback` gets a narrow, expiring token and a ready shell loop;
//! the long poll ends when the task leaves `feedback`.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;
use zunder_core::ids::Id;

use common::{api_token, client_clock, mcp_err, mcp_ok, mcp_post, ops, Auth, TestServer};

struct Setup {
    s: TestServer,
    /// API token of the agent.
    api: String,
    dev: String,
}

async fn setup() -> Setup {
    let s = TestServer::new().await;
    let api = api_token(&s, "claude").await;
    let area = mcp_ok(&s, &api, "create_area", json!({"name": "Arbeit"})).await;
    let area_id = area["area"]["id"].as_str().unwrap().to_owned();
    let dev = mcp_ok(
        &s,
        &api,
        "create_project",
        json!({"name": "Zunder", "area_id": area_id, "kind": "dev", "repo": "beispiel/zunder"}),
    )
    .await;
    let dev = dev["project"]["id"].as_str().unwrap().to_owned();
    Setup { s, api, dev }
}

impl Setup {
    async fn task(&self, title: &str) -> String {
        let r = mcp_ok(
            &self.s,
            &self.api,
            "create_task",
            json!({"title": title, "location": {"kind": "project", "id": self.dev}}),
        )
        .await;
        r["task"]["id"].as_str().unwrap().to_owned()
    }

    async fn update(&self, args: Value) -> Value {
        mcp_ok(&self.s, &self.api, "update_task", args).await
    }

    /// Asks the owner a question on `task` and returns `answer_wait`.
    async fn ask(&self, task: &str) -> Value {
        mcp_ok(
            &self.s,
            &self.api,
            "add_comment",
            json!({"task_id": task, "body": "Postgres oder SQLite?"}),
        )
        .await;
        let r = self
            .update(
                json!({"task_id": task, "status": "feedback", "ask_summary": "Welche Datenbank?"}),
            )
            .await;
        r["answer_wait"].clone()
    }

    async fn answer(&self, token: &str, wait: u64) -> common::TestResponse {
        self.s
            .get(&format!("/ask/v1/answer?wait={wait}"), Auth::Bearer(token))
            .await
    }
}

fn token_of(wait: &Value) -> String {
    wait["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn feedback_returns_answer_wait() {
    let t = setup().await;
    let task = t.task("Entwurf").await;

    // Changes that do not enter `feedback` carry no token.
    let r = t
        .update(json!({"task_id": task, "status": "in_progress"}))
        .await;
    assert!(r.get("answer_wait").is_none(), "{r}");

    let wait = t.ask(&task).await;
    let url = wait["url"].as_str().unwrap();
    assert!(url.ends_with("/ask/v1/answer"), "{url}");
    let token = token_of(&wait);
    assert!(token.starts_with("za_"), "{token}");
    assert!(wait["expires_at"].as_str().is_some(), "{wait}");
    let command = wait["command"].as_str().unwrap();
    assert!(command.contains(url), "{command}");
    assert!(command.contains(&token), "{command}");
    assert!(command.contains("wait=300"), "{command}");

    // Other changes while waiting carry no token.
    let r = t
        .update(json!({"task_id": task, "ask_summary": "Welche Datenbank genau?"}))
        .await;
    assert!(r.get("answer_wait").is_none(), "{r}");
    assert_eq!(t.answer(&token, 1).await.status, StatusCode::NO_CONTENT);

    // A second question replaces the token.
    t.update(json!({"task_id": task, "status": "in_progress"}))
        .await;
    let second = token_of(&t.ask(&task).await);
    assert_ne!(second, token);
    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.text());
    assert_eq!(r.error_code(), "gone");
    assert_eq!(t.answer(&second, 1).await.status, StatusCode::NO_CONTENT);

    // A task created in feedback gets a token as well.
    let r = mcp_ok(
        &t.s,
        &t.api,
        "create_task",
        json!({"title": "Frage", "status": "feedback", "ask_summary": "Welche Variante?",
               "location": {"kind": "project", "id": t.dev}}),
    )
    .await;
    assert!(token_of(&r["answer_wait"]).starts_with("za_"), "{r}");

    // Only the hash is stored; the token is no API token in the settings.
    let conn = rusqlite::Connection::open(t.s.app.config().db_path()).unwrap();
    let hashes: Vec<String> = conn
        .prepare("SELECT token_hash FROM answer_tokens")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(hashes.len(), 3);
    assert!(hashes.iter().all(|h| h.len() == 64 && !h.contains("za_")));
    let session = t.s.session().await;
    let r = t.s.get("/api/tokens", Auth::Web(&session)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!r.text().contains("za_"), "{}", r.text());
    assert_eq!(r.json().as_array().unwrap().len(), 1, "{}", r.text());
}

#[tokio::test]
async fn answer_wait_times_out_with_204() {
    let t = setup().await;
    let task = t.task("Entwurf").await;
    let token = token_of(&t.ask(&task).await);
    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.text());
    assert!(r.body.is_empty());
    // Waiting again with the same token works (it slid on).
    assert_eq!(t.answer(&token, 1).await.status, StatusCode::NO_CONTENT);
}

/// Starts `GET /ask/v1/answer?wait=…` in the background.
fn spawn_answer(
    s: &TestServer,
    token: &str,
    wait: u64,
) -> tokio::task::JoinHandle<(StatusCode, Vec<u8>)> {
    let router = s.router.clone();
    let req = Request::builder()
        .method(Method::GET)
        .uri(format!("/ask/v1/answer?wait={wait}"))
        .header(header::HOST, "localhost")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    tokio::spawn(async move {
        let response = router.oneshot(req).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, body.to_vec())
    })
}

#[tokio::test]
async fn answer_arrives_while_waiting() {
    let t = setup().await;
    let task = t.task("Entwurf").await;
    let task_id = Id::parse(&task).unwrap();
    // A note of the owner before the question is no answer.
    let session = t.s.session().await;
    let mut clock = client_clock();
    let r =
        t.s.push(
            Auth::Web(&session),
            &ops(&mut clock, |b| {
                b.add_comment(task_id, "Vorab: bitte klein halten", None);
            }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let token = token_of(&t.ask(&task).await);

    let pending = spawn_answer(&t.s, &token, 30);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!pending.is_finished(), "the request waits for the answer");

    // The owner answers in the web UI.
    let r =
        t.s.push(
            Auth::Web(&session),
            &ops(&mut clock, |b| {
                b.add_comment(task_id, "SQLite", None);
                b.set_task(task_id, "status", "in_progress");
            }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());

    let (status, body) = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .expect("the answer arrives within 5 s")
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["status"], "in_progress");
    let answer = body["answer"].as_array().unwrap();
    assert_eq!(answer.len(), 1, "{body}");
    assert_eq!(answer[0]["body"], "SQLite");
    assert!(answer[0]["author"].is_null());

    // The answer was delivered: the token is used up.
    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.text());
}

#[tokio::test]
async fn answer_after_close_or_delete() {
    let t = setup().await;
    let closed = t.task("Erledigt").await;
    let token = token_of(&t.ask(&closed).await);
    t.update(json!({"task_id": closed, "status": "done"})).await;
    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(r.json()["status"], "done");
    assert_eq!(r.json()["answer"], json!([]));

    let deleted = t.task("Gelöscht").await;
    let token = token_of(&t.ask(&deleted).await);
    mcp_ok(&t.s, &t.api, "delete_task", json!({"task_id": deleted})).await;
    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.text());
    assert_eq!(r.error_code(), "gone");
}

#[tokio::test]
async fn answer_token_is_scoped() {
    let t = setup().await;
    let task = t.task("Entwurf").await;
    let token = token_of(&t.ask(&task).await);

    // The waiting token opens neither /api nor /mcp.
    let r = t.s.get("/api/me", Auth::Bearer(&token)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());
    let r = mcp_post(
        &t.s,
        &token,
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());

    // /ask takes nothing but a waiting token.
    let r = t.answer(&t.api, 1).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());
    let r = t.answer(common::BOOTSTRAP, 1).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());
    let session = t.s.session().await;
    let r = t.s.get("/ask/v1/answer?wait=1", Auth::Web(&session)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());
    let r = t.s.get("/ask/v1/answer?wait=1", Auth::None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());
    let r = t.answer("za_unbekannt", 1).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.text());

    // A bad wait is a bad request; the wait is capped at 300 s.
    let r =
        t.s.get("/ask/v1/answer?wait=lang", Auth::Bearer(&token))
            .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.text());
    use zunder_server::http::ask::wait_secs;
    assert_eq!(wait_secs(Some(9999)), 300);
    assert_eq!(wait_secs(None), 300);
    assert_eq!(wait_secs(Some(0)), 1);
    assert_eq!(wait_secs(Some(42)), 42);
}

#[tokio::test]
async fn answer_wait_ends_on_shutdown() {
    let t = setup().await;
    let task = t.task("Entwurf").await;
    let token = token_of(&t.ask(&task).await);
    let pending = spawn_answer(&t.s, &token, 30);
    tokio::time::sleep(Duration::from_millis(200)).await;
    t.s.app.shutdown_token().cancel();
    let (status, _) = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .expect("the wait ends on shutdown")
        .unwrap();
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn lost_token_is_recovered_with_feedback_again() {
    let t = setup().await;
    let task = t.task("Entwurf").await;
    let old = token_of(&t.ask(&task).await);

    // The agent lost its token: setting feedback again (no new summary
    // needed) hands out a fresh one and retires the old.
    let r = t
        .update(json!({"task_id": task, "status": "feedback"}))
        .await;
    let fresh = token_of(&r["answer_wait"]);
    assert!(fresh.starts_with("za_"), "{r}");
    assert_ne!(fresh, old);
    assert_eq!(r["task"]["ask_summary"], "Welche Datenbank?");
    assert_eq!(t.answer(&fresh, 1).await.status, StatusCode::NO_CONTENT);
    let r = t.answer(&old, 1).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.text());
    // The 410 tells the agent how to recover.
    let message = r.json()["error"]["message"].as_str().unwrap().to_owned();
    assert_eq!(
        message,
        "Warte-Token abgelaufen oder Antwort schon ausgeliefert – Antwort mit get_task lesen; \
         einen neuen Token gibt update_task mit status: feedback (ohne questions/approval)."
    );
}

#[tokio::test]
async fn waiting_request_ends_when_a_new_token_is_issued() {
    let t = setup().await;
    let task = t.task("Entwurf").await;
    let old = token_of(&t.ask(&task).await);

    let pending = spawn_answer(&t.s, &old, 30);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!pending.is_finished(), "the request waits for the answer");

    // Asking again issues a new token and retires the old one: the request
    // still waiting with it ends instead of hanging on.
    let r = t
        .update(json!({"task_id": task, "status": "feedback"}))
        .await;
    let fresh = token_of(&r["answer_wait"]);
    assert_ne!(fresh, old);

    let (status, body) = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .expect("the old request ends within 5 s")
        .unwrap();
    assert_eq!(
        status,
        StatusCode::GONE,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        body["error"]["message"],
        "Warte-Token abgelaufen oder Antwort schon ausgeliefert – Antwort mit get_task lesen; \
         einen neuen Token gibt update_task mit status: feedback (ohne questions/approval)."
    );
    // The new token keeps waiting.
    assert_eq!(t.answer(&fresh, 1).await.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn create_task_retry_returns_answer_wait() {
    let t = setup().await;
    let args = json!({"title": "Frage", "status": "feedback", "ask_summary": "Welche Variante?",
                      "client_ref": "frage-1", "location": {"kind": "project", "id": t.dev}});
    let first = mcp_ok(&t.s, &t.api, "create_task", args.clone()).await;
    let first_token = token_of(&first["answer_wait"]);

    // The answer of the first call got lost; the retry finds the task and
    // hands out a fresh token.
    let retry = mcp_ok(&t.s, &t.api, "create_task", args.clone()).await;
    assert_eq!(retry["existing"], true, "{retry}");
    assert_eq!(retry["task"]["id"], first["task"]["id"]);
    let fresh = token_of(&retry["answer_wait"]);
    assert_ne!(fresh, first_token);
    assert_eq!(t.answer(&fresh, 1).await.status, StatusCode::NO_CONTENT);
    assert_eq!(t.answer(&first_token, 1).await.status, StatusCode::GONE);

    // Once the task left feedback, a retry carries no token.
    let id = first["task"]["id"].as_str().unwrap();
    t.update(json!({"task_id": id, "status": "in_progress"}))
        .await;
    let retry = mcp_ok(&t.s, &t.api, "create_task", args).await;
    assert_eq!(retry["existing"], true, "{retry}");
    assert!(retry.get("answer_wait").is_none(), "{retry}");
}

/// Asks a structured question on `task`; returns `answer_wait` and the ID
/// of the question comment.
async fn ask_structured(t: &Setup, task: &str) -> (Value, Id) {
    let r = t
        .update(json!({"task_id": task, "status": "feedback", "questions": [
            {"question": "Welches Backend?", "options": [{"label": "SQLite"}, {"label": "Postgres"}],
             "recommended": 0}]}))
        .await;
    let got = mcp_ok(&t.s, &t.api, "get_task", json!({"task_id": task})).await;
    let comments = got["task"]["comments"].as_array().unwrap();
    let id = Id::parse(comments.last().unwrap()["id"].as_str().unwrap()).unwrap();
    (r["answer_wait"].clone(), id)
}

#[tokio::test]
async fn answers_come_back_structured() {
    let t = setup().await;
    let task = t.task("Cache").await;
    let task_id = Id::parse(&task).unwrap();
    let (wait, question) = ask_structured(&t, &task).await;
    let token = token_of(&wait);

    let answers = json!({"ask_comment_id": question.to_string(),
                         "answers": [{"selected": ["SQLite"]}]});
    let session = t.s.session().await;
    let mut clock = client_clock();
    let r =
        t.s.push(
            Auth::Web(&session),
            &ops(&mut clock, |b| {
                let id = b.add_comment(task_id, "**Welches Backend?** SQLite", None);
                b.set_comment(id, "answers", answers.clone());
                b.set_task(task_id, "status", "in_progress");
            }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());

    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let body = r.json();
    let answer = body["answer"].as_array().unwrap();
    assert_eq!(answer.len(), 1, "{body}");
    assert_eq!(answer[0]["answers"], answers);
    assert!(answer[0].get("ask").is_none(), "{body}");
}

#[tokio::test]
async fn authored_answers_count_as_answer() {
    let t = setup().await;
    let task = t.task("Cache").await;
    let task_id = Id::parse(&task).unwrap();
    let (wait, question) = ask_structured(&t, &task).await;
    let token = token_of(&wait);

    // A client that signs its comments (an app, another agent) answers.
    let answers = json!({"ask_comment_id": question.to_string(),
                         "answers": [{"selected": ["Postgres"]}]});
    let session = t.s.session().await;
    let mut clock = client_clock();
    let r =
        t.s.push(
            Auth::Web(&session),
            &ops(&mut clock, |b| {
                let id = b.add_comment(task_id, "Postgres", Some("zunder-app".into()));
                b.set_comment(id, "answers", answers.clone());
                b.set_task(task_id, "status", "in_progress");
            }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());

    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let body = r.json();
    let answer = body["answer"].as_array().unwrap();
    assert_eq!(answer.len(), 1, "{body}");
    assert_eq!(answer[0]["author"], "zunder-app");
    assert_eq!(answer[0]["answers"], answers);
}

/// The task card (MCP Apps) answers through `answer_question` (ZUN-75): one
/// comment of the owner with `answers`, the task back to `in_progress`, and
/// the waiting agent gets the answer.
#[tokio::test]
async fn card_answers_through_mcp() {
    let t = setup().await;
    let task = t.task("Cache").await;
    let (wait, question) = ask_structured(&t, &task).await;
    let token = token_of(&wait);
    let qid = question.to_string();

    // What does not answer the question changes nothing.
    let (code, message) = mcp_err(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": qid, "answers": [{"selected": ["MySQL"]}]}),
    )
    .await;
    assert_eq!(code, "invalid_value", "{message}");
    assert!(message.contains("„MySQL“"), "{message}");
    let (code, _) = mcp_err(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": qid, "answers": [{"selected": ["SQLite"]}],
               "verdict": "approved"}),
    )
    .await;
    assert_eq!(code, "invalid_value");
    assert_eq!(t.answer(&token, 1).await.status, StatusCode::NO_CONTENT);

    let r = mcp_ok(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": qid,
               "answers": [{"selected": ["Postgres"], "other": " mit Replikat "}]}),
    )
    .await;
    assert_eq!(r["task"]["status"], "in_progress", "{r}");

    let r = t.answer(&token, 1).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let body = r.json();
    let answer = body["answer"].as_array().unwrap();
    assert_eq!(answer.len(), 1, "{body}");
    assert!(answer[0]["author"].is_null(), "{body}");
    assert_eq!(
        answer[0]["body"],
        "**Welches Backend?:** Postgres — mit Replikat"
    );
    assert_eq!(answer[0]["answers"]["ask_comment_id"], qid.as_str());
    assert_eq!(
        answer[0]["answers"]["answers"],
        json!([{"selected": ["Postgres"], "other": "mit Replikat"}])
    );

    // Answered once is answered.
    let (code, _) = mcp_err(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": qid, "answers": [{"selected": ["SQLite"]}]}),
    )
    .await;
    assert_eq!(code, "conflict");
}

#[tokio::test]
async fn card_answers_only_the_newest_question() {
    let t = setup().await;
    let task = t.task("Cache").await;
    let (_, first) = ask_structured(&t, &task).await;
    t.update(json!({"task_id": task, "status": "in_progress"}))
        .await;
    let (_, second) = ask_structured(&t, &task).await;
    assert_ne!(first, second);
    let (code, message) = mcp_err(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": first.to_string(),
               "answers": [{"selected": ["SQLite"]}]}),
    )
    .await;
    assert_eq!(code, "conflict", "{message}");
    assert!(message.contains("neuere Rückfrage"), "{message}");
}

#[tokio::test]
async fn card_approves_or_requests_changes() {
    let t = setup().await;
    let task = t.task("ADR").await;
    t.update(json!({"task_id": task, "status": "feedback", "approval": {
        "document": {"title": "ADR-0129", "markdown": "# Entwurf"},
        "decisions": [{"text": "Ablehnung wird gemerkt"}, {"text": "Je Server fragen"}]}}))
        .await;
    let got = mcp_ok(&t.s, &t.api, "get_task", json!({"task_id": task})).await;
    let qid = got["task"]["comments"].as_array().unwrap().last().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Approving with a rejected decision is refused.
    let (code, _) = mcp_err(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": qid, "verdict": "approved",
               "decisions": [{"ok": true}, {"ok": false, "note": "je Nutzer"}]}),
    )
    .await;
    assert_eq!(code, "invalid_value");

    let r = mcp_ok(
        &t.s,
        &t.api,
        "answer_question",
        json!({"task_id": task, "ask_comment_id": qid, "verdict": "changes",
               "decisions": [{"ok": true}, {"ok": false, "note": "je Nutzer"}]}),
    )
    .await;
    assert_eq!(r["task"]["status"], "in_progress", "{r}");
    let got = mcp_ok(&t.s, &t.api, "get_task", json!({"task_id": task})).await;
    let last = got["task"]["comments"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["answers"]["verdict"], "changes", "{last}");
    assert_eq!(
        last["body"],
        "**Änderungen angefordert**\n- Je Server fragen → je Nutzer"
    );
}
