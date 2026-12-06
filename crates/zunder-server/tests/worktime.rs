//! Flames bridged to r-worktime (`ZUNDER_WORKTIME_URL`) instead of Timing,
//! against a local mock of r-worktime's timer API.

mod common;

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use url::Url;
use zunder_server::config::TimingConfig;

use common::{api_token, mcp_ok, TestServer};

#[derive(Default)]
struct MockState {
    calls: Vec<String>,
    bodies: Vec<Value>,
    auth: Option<String>,
    running: Option<String>,
    next: u32,
}

#[derive(Clone, Default)]
struct Worktime(Arc<Mutex<MockState>>);

impl Worktime {
    async fn start() -> (Worktime, Url) {
        let mock = Worktime::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let router = Router::new()
            .route(
                "/api/tracking/timer",
                get(running).post(start_timer).delete(stop_timer),
            )
            .route("/api/tracking/projects", get(projects))
            .route("/api/tracking/summary", get(summary))
            .with_state(mock.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        (mock, base)
    }

    fn record(&self, call: &str, headers: &HeaderMap) -> std::sync::MutexGuard<'_, MockState> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(call.into());
        s.auth = headers
            .get(header::AUTHORIZATION)
            .map(|v| v.to_str().unwrap().to_owned());
        s
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().calls)
    }

    /// Somebody starts a timer in r-worktime itself.
    fn start_elsewhere(&self) {
        let mut s = self.0.lock().unwrap();
        s.next += 1;
        s.running = Some(format!("2026-12-06T10:0{}:00.000Z", s.next));
    }
}

fn timer(start: &str) -> Value {
    json!({"start": start, "minutes": 0, "title": "x", "notes": null, "projectPath": null})
}

async fn running(State(mock): State<Worktime>, headers: HeaderMap) -> Response {
    let s = mock.record("GET timer", &headers);
    Json(json!({"success": true, "data": s.running.as_deref().map(timer)})).into_response()
}

async fn start_timer(
    State(mock): State<Worktime>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let mut s = mock.record("POST timer", &headers);
    s.bodies.push(body);
    s.next += 1;
    let start = format!("2026-12-06T10:0{}:00.000Z", s.next);
    s.running = Some(start.clone());
    (
        StatusCode::CREATED,
        Json(json!({"success": true, "data": {"timer": timer(&start), "stoppedEntry": null}})),
    )
        .into_response()
}

async fn stop_timer(State(mock): State<Worktime>, headers: HeaderMap) -> Response {
    let mut s = mock.record("DELETE timer", &headers);
    let stopped = s.running.take().is_some();
    Json(json!({"success": true, "data": {"stopped": stopped, "entry": null}})).into_response()
}

async fn projects(State(mock): State<Worktime>, headers: HeaderMap) -> Response {
    drop(mock.record("GET projects", &headers));
    Json(json!({"success": true, "data": [
        {"path": "Arbeit ▸ Kunde", "kind": "work"},
        {"path": "Privat", "kind": "personal"},
        {"path": "Privat ▸ Blog", "kind": "personal"},
    ]}))
    .into_response()
}

async fn summary(State(mock): State<Worktime>, headers: HeaderMap) -> Response {
    drop(mock.record("GET summary", &headers));
    Json(
        json!({"success": true, "data": {"totalMinutes": 150, "byProject": {
            "Privat ▸ Blog": 90,
            "Privat ▸ Blog ▸ Entwürfe": 30,
            "Arbeit ▸ Kunde": 30,
        }}}),
    )
    .into_response()
}

async fn with_worktime() -> (TestServer, Worktime) {
    let (mock, base) = Worktime::start().await;
    let s = TestServer::with_config(move |c| {
        c.timing = Some(TimingConfig {
            token: "rwt_test".into(),
            project: Some("Arbeit ▸ Kunde".into()),
        });
        c.worktime_url = Some(base);
    })
    .await;
    (s, mock)
}

async fn task(s: &TestServer, t: &str, title: &str) -> String {
    let r = mcp_ok(s, t, "create_task", json!({"title": title})).await;
    r["task"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn flame_starts_and_stops_the_worktime_timer() {
    let (s, mock) = with_worktime().await;
    let t = api_token(&s, "claude").await;
    let a = task(&s, &t, "Sync bauen").await;

    let r = mcp_ok(&s, &t, "start_flame", json!({"task_id": a})).await;
    assert_eq!(r["timing"]["used"], true, "{r}");
    assert_eq!(r["task"]["timing_ref"], "2026-12-06T10:01:00.000Z");
    assert_eq!(mock.calls(), ["POST timer"]);
    {
        let st = mock.0.lock().unwrap();
        assert_eq!(st.auth.as_deref(), Some("Bearer rwt_test"));
        assert_eq!(
            st.bodies[0],
            json!({"title": "Sync bauen", "projectPath": "Arbeit ▸ Kunde"})
        );
    }

    let r = mcp_ok(&s, &t, "stop_flame", json!({"task_id": a})).await;
    assert_eq!(r["timing"]["used"], true, "{r}");
    assert_eq!(mock.calls(), ["GET timer", "DELETE timer"]);
    assert!(mock.0.lock().unwrap().running.is_none());
}

#[tokio::test]
async fn foreign_worktime_timer_is_not_stopped() {
    let (s, mock) = with_worktime().await;
    let t = api_token(&s, "claude").await;
    let a = task(&s, &t, "Lesen").await;
    mcp_ok(&s, &t, "start_flame", json!({"task_id": a})).await;
    mock.start_elsewhere();
    mock.calls();

    let r = mcp_ok(&s, &t, "stop_flame", json!({"task_id": a})).await;
    assert_eq!(r["running"], false);
    assert_eq!(mock.calls(), ["GET timer"]);
    assert!(mock.0.lock().unwrap().running.is_some());
}

#[tokio::test]
async fn worktime_projects_for_the_settings_view() {
    let (s, mock) = with_worktime().await;
    let projects = s.app.timing_projects().await.unwrap();
    assert_eq!(projects[0].self_ref, "Arbeit ▸ Kunde");
    assert_eq!(projects[0].title, "Kunde");
    assert_eq!(projects[0].title_chain, ["Arbeit", "Kunde"]);
    assert_eq!(mock.calls(), ["GET projects"]);
}

#[tokio::test]
async fn html_from_a_proxy_is_not_success() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let router = Router::new().fallback(|| async { "<html>Login</html>" });
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let s = TestServer::with_config(move |c| {
        c.timing = Some(TimingConfig {
            token: "rwt_test".into(),
            project: None,
        });
        c.worktime_url = Some(base);
    })
    .await;
    let check = s.app.check_timing().await.unwrap();
    assert!(!check.ok);
}

#[tokio::test]
async fn goal_hours_from_worktime_paths() {
    let (s, mock) = with_worktime().await;
    let t = api_token(&s, "claude").await;

    // Paths are normalized like r-worktime writes them.
    let r = mcp_ok(
        &s,
        &t,
        "create_goal",
        json!({"name": "Blog", "timing_projects": ["Privat▸Blog"]}),
    )
    .await;
    assert_eq!(r["goal"]["timing_projects"], json!(["Privat ▸ Blog"]));
    assert_eq!(r["warnings"], json!([]));
    let blog = r["goal"]["id"].as_str().unwrap().to_owned();

    // The flame project (a path in the settings) is refused.
    let (code, message) = common::mcp_err(
        &s,
        &t,
        "create_goal",
        json!({"name": "Flammen", "timing_projects": ["Arbeit ▸ Kunde"]}),
    )
    .await;
    assert_eq!(code, "invalid_arguments");
    assert!(message.contains("Flammen-Projekt"), "{message}");

    mock.calls();
    let r = mcp_ok(&s, &t, "goal_input", json!({})).await;
    assert_eq!(r["timing_status"], "ok", "{r}");
    let row = r["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["goal_id"] == blog)
        .unwrap()
        .clone();
    // Only the exact path counts, not its child project.
    assert_eq!(row["timing_minutes"], 90);
    assert!(mock.calls().contains(&"GET summary".to_owned()));
}
