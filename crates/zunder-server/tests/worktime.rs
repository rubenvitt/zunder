//! Flames bridged to r-worktime (`ZUNDER_WORKTIME_URL`) instead of Timing,
//! against a local mock of r-worktime's timer API.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use serde_json::{json, Value};
use url::Url;
use zunder_server::config::TimingConfig;

use common::{api_token, mcp_ok, Auth, TestServer, BOOTSTRAP};
use zunder_core::ids::Id;
use zunder_core::EntityKind;

#[derive(Default)]
struct MockState {
    calls: Vec<String>,
    bodies: Vec<Value>,
    auth: Option<String>,
    running: Option<String>,
    next: u32,
    /// Bodies of `PUT /api/tracking/areas`, apart from `calls`: the pushes
    /// arrive in the background.
    areas: Vec<Value>,
    /// Answer areas pushes with 404, like r-worktime without the endpoint.
    no_areas_endpoint: bool,
    /// Bodies of `PUT /api/tracking/goals`.
    goals: Vec<Value>,
    /// Bodies of `PUT /api/tracking/phoenix`.
    phoenix: Vec<Value>,
    /// `from` of every summary asked.
    summaries: Vec<String>,
    /// Answer summaries with an error.
    summary_fails: bool,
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
            .route("/api/tracking/areas", put(push_areas))
            .route("/api/tracking/goals", put(push_goals))
            .route("/api/tracking/phoenix", put(push_phoenix))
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

/// Waits until the latest areas push satisfies `done` and returns it.
async fn pushed(mock: &Worktime, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Some(last) = mock.0.lock().unwrap().areas.last().filter(|b| done(b)) {
            return last.clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no matching areas push: {:?}", mock.0.lock().unwrap().areas);
}

/// Waits until the latest goals push satisfies `done` and returns it.
async fn pushed_goals(mock: &Worktime, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Some(last) = mock.0.lock().unwrap().goals.last().filter(|b| done(b)) {
            return last.clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no matching goals push: {:?}", mock.0.lock().unwrap().goals);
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

async fn summary(
    State(mock): State<Worktime>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let mut s = mock.record("GET summary", &headers);
    let from = q.get("from").cloned().unwrap_or_default();
    s.summaries.push(from.clone());
    if s.summary_fails {
        return (StatusCode::BAD_GATEWAY, Json(json!({"error": "kaputt"}))).into_response();
    }
    // 2026-12-27: only flames; every other day 120 private minutes, 30 of them flames.
    let flames_only = from == "2026-12-27";
    let personal = if flames_only { 30 } else { 120 };
    Json(json!({"success": true, "data": {"totalMinutes": 150,
    "byKind": {"work": 30, "personal": personal},
    "byProject": {
        "Privat ▸ Blog": 90,
        "Privat ▸ Blog ▸ Entwürfe": 30,
        "Arbeit ▸ Kunde": 30,
    }}}))
    .into_response()
}

async fn push_areas(
    State(mock): State<Worktime>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let mut s = mock.0.lock().unwrap();
    s.auth = headers
        .get(header::AUTHORIZATION)
        .map(|v| v.to_str().unwrap().to_owned());
    s.areas.push(body.clone());
    if s.no_areas_endpoint {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "Not Found"}))).into_response();
    }
    Json(json!({"success": true, "data": body["areas"]})).into_response()
}

async fn push_goals(State(mock): State<Worktime>, Json(body): Json<Value>) -> Response {
    mock.0.lock().unwrap().goals.push(body.clone());
    Json(json!({"success": true, "data": body["goals"]})).into_response()
}

async fn push_phoenix(State(mock): State<Worktime>, Json(body): Json<Value>) -> Response {
    mock.0.lock().unwrap().phoenix.push(body.clone());
    Json(json!({"success": true, "data": {"count": 0}})).into_response()
}

/// Waits until the latest Phönix push satisfies `done` and returns it.
async fn pushed_phoenix(mock: &Worktime, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Some(last) = mock.0.lock().unwrap().phoenix.last().filter(|b| done(b)) {
            return last.clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!(
        "no matching phoenix push: {:?}",
        mock.0.lock().unwrap().phoenix
    );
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
    assert_eq!(r["timing_source"], "worktime");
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

#[tokio::test]
async fn day_hours_are_private_minutes_without_flames() {
    let (s, mock) = with_worktime().await;
    let r = s
        .get(
            "/api/day-hours?from=2026-12-27&to=2026-12-29",
            Auth::Bearer(BOOTSTRAP),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    // 120 private minutes less 30 flame minutes; a day with only flames is missing.
    assert_eq!(
        r.json(),
        json!({"status": "ok", "days": {"2026-12-28": 90, "2026-12-29": 90}})
    );
    let asked = std::mem::take(&mut mock.0.lock().unwrap().summaries);
    assert_eq!(asked, ["2026-12-27", "2026-12-28", "2026-12-29"]);

    // Asked again: from the cache.
    let r = s
        .get(
            "/api/day-hours?from=2026-12-28&to=2026-12-28",
            Auth::Bearer(BOOTSTRAP),
        )
        .await;
    assert_eq!(r.json()["days"], json!({"2026-12-28": 90}));
    assert!(mock.0.lock().unwrap().summaries.is_empty());

    // r-worktime fails: unavailable, no days.
    mock.0.lock().unwrap().summary_fails = true;
    let r = s
        .get(
            "/api/day-hours?from=2026-12-20&to=2026-12-20",
            Auth::Bearer(BOOTSTRAP),
        )
        .await;
    let body = r.json();
    assert_eq!(body["status"], "unavailable", "{body}");
    assert_eq!(body["days"], json!({}));
    assert!(body["message"].is_string());

    // Bad ranges are refused.
    for q in [
        "from=2026-12-29&to=2026-12-28",
        "from=2026-10-01&to=2026-12-29",
        "from=gestern&to=2026-12-29",
    ] {
        let r = s
            .get(&format!("/api/day-hours?{q}"), Auth::Bearer(BOOTSTRAP))
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{q}");
    }
}

#[tokio::test]
async fn goal_hours_name_worktime_as_source() {
    let (s, _mock) = with_worktime().await;
    let r = s.get("/api/goal-hours", Auth::Bearer(BOOTSTRAP)).await;
    assert_eq!(r.json()["source"], "worktime", "{}", r.text());
}

async fn area(s: &TestServer, t: &str, name: &str) -> String {
    let r = mcp_ok(s, t, "create_area", json!({"name": name})).await;
    r["area"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn areas_are_pushed_at_startup_and_after_every_change() {
    let (s, mock) = with_worktime().await;
    // At startup, still without areas.
    assert_eq!(pushed(&mock, |_| true).await, json!({"areas": []}));
    assert_eq!(
        mock.0.lock().unwrap().auth.as_deref(),
        Some("Bearer rwt_test")
    );

    let t = api_token(&s, "claude").await;
    let sport = area(&s, &t, "Sport").await;
    let familie = area(&s, &t, "Familie").await;
    // Sorted by name; `sort` is the position.
    let body = pushed(&mock, |b| b["areas"].as_array().unwrap().len() == 2).await;
    assert_eq!(
        body,
        json!({"areas": [
            {"zunderAreaId": familie, "name": "Familie", "sort": 0, "archived": false},
            {"zunderAreaId": sport, "name": "Sport", "sort": 1, "archived": false},
        ]})
    );

    // Renaming moves the area.
    mcp_ok(
        &s,
        &t,
        "update_area",
        json!({"area_id": sport, "name": "Bewegung"}),
    )
    .await;
    let body = pushed(&mock, |b| b["areas"][0]["name"] == "Bewegung").await;
    assert_eq!(body["areas"][0]["zunderAreaId"], sport.as_str());
    assert_eq!(body["areas"][1]["sort"], 1);

    // Archived areas stay in the list.
    mcp_ok(
        &s,
        &t,
        "update_area",
        json!({"area_id": familie, "state": "archived"}),
    )
    .await;
    let body = pushed(&mock, |b| b["areas"][1]["archived"] == true).await;
    assert_eq!(body["areas"][1]["zunderAreaId"], familie.as_str());

    // Deleted areas are left out; r-worktime archives them.
    let mut clock = common::client_clock();
    let ops = common::ops(&mut clock, |b| {
        b.delete(EntityKind::Area, Id::parse(&familie).unwrap());
    });
    assert_eq!(
        s.push(Auth::Bearer(BOOTSTRAP), &ops).await.status,
        StatusCode::OK
    );
    let body = pushed(&mock, |b| b["areas"].as_array().unwrap().len() == 1).await;
    assert_eq!(body["areas"][0]["zunderAreaId"], sport.as_str());
}

#[tokio::test]
async fn areas_push_without_the_endpoint_changes_nothing() {
    let (s, mock) = with_worktime().await;
    mock.0.lock().unwrap().no_areas_endpoint = true;
    let t = api_token(&s, "claude").await;
    let sport = area(&s, &t, "Sport").await;
    pushed(&mock, |b| b["areas"].as_array().unwrap().len() == 1).await;
    mcp_ok(
        &s,
        &t,
        "update_area",
        json!({"area_id": sport, "state": "archived"}),
    )
    .await;
    pushed(&mock, |b| b["areas"][0]["archived"] == true).await;
    let r = mcp_ok(&s, &t, "list_structure", json!({"include_archived": true})).await;
    assert_eq!(r["areas"][0]["state"], "archived", "{r}");
}

#[tokio::test]
async fn checking_the_connection_pushes_the_areas() {
    let (s, mock) = with_worktime().await;
    pushed(&mock, |_| true).await;
    mock.0.lock().unwrap().areas.clear();
    s.app.check_timing().await.unwrap();
    pushed(&mock, |_| true).await;
}

#[tokio::test]
async fn goals_are_pushed_with_their_moves_per_week() {
    let (s, mock) = with_worktime().await;
    assert_eq!(pushed_goals(&mock, |_| true).await, json!({"goals": []}));

    let t = api_token(&s, "claude").await;
    let r = mcp_ok(
        &s,
        &t,
        "create_goal",
        json!({"name": "Bloggen", "emoji": "✍️", "lead": "Artikel", "lead_per_week": 2,
               "timing_projects": ["Privat ▸ Blog"]}),
    )
    .await;
    let goal = r["goal"]["id"].as_str().unwrap().to_owned();
    let body = pushed_goals(&mock, |b| b["goals"].as_array().unwrap().len() == 1).await;
    assert_eq!(
        body["goals"][0],
        json!({"zunderGoalId": goal, "name": "Bloggen", "emoji": "✍️", "lead": "Artikel",
               "leadPerWeek": 2, "state": "active", "startsOn": null, "endsOn": null,
               "rank": null, "projects": ["Privat ▸ Blog"], "doneByWeek": {}})
    );

    // A finished task of the goal is a move in the current week.
    let task = mcp_ok(
        &s,
        &t,
        "create_task",
        json!({"title": "Entwurf", "goal_id": goal}),
    )
    .await;
    let task = task["task"]["id"].as_str().unwrap().to_owned();
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": task, "status": "done"}),
    )
    .await;
    let body = pushed_goals(&mock, |b| {
        b["goals"][0]["doneByWeek"]
            .as_object()
            .is_some_and(|w| !w.is_empty())
    })
    .await;
    let weeks = body["goals"][0]["doneByWeek"].as_object().unwrap();
    assert_eq!(weeks.len(), 1, "{body}");
    assert_eq!(weeks.values().next(), Some(&json!(1)));
    assert!(weeks.keys().next().unwrap().contains("-W"), "{body}");

    // Closed goals stay in the list.
    mcp_ok(
        &s,
        &t,
        "update_goal",
        json!({"goal_id": goal, "state": "closed"}),
    )
    .await;
    pushed_goals(&mock, |b| b["goals"][0]["state"] == "closed").await;
}

#[tokio::test]
async fn phoenix_is_pushed_per_fire() {
    let (s, mock) = with_worktime().await;
    assert_eq!(pushed_phoenix(&mock, |_| true).await, json!({"weeks": []}));

    let t = api_token(&s, "claude").await;
    for (title, role, status) in [
        ("Schritt", "feuer_schritt", "done"),
        ("Offen", "feuer_schritt", "open"),
        ("Flamme", "flamme", "open"),
    ] {
        mcp_ok(
            &s,
            &t,
            "create_task",
            json!({"title": title, "status": status,
                   "phoenix": {"role": role, "fire": "2026-W49"}}),
        )
        .await;
    }
    let body = pushed_phoenix(&mock, |b| b["weeks"][0]["flames"] == 1).await;
    assert_eq!(
        body,
        json!({"weeks": [{"week": "2026-W49", "steps": 2, "stepsDone": 1, "flames": 1,
                          "flamesDone": 0, "flameMinutes": 0}]})
    );
}
