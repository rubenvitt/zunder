//! Claude's proposals over MCP (ZUN-74): `suggest_goal`, `plan_day` with
//! `entries` and their follow rate in the settings (design 2026-12-11, 7).

mod common;

use axum::http::{Method, StatusCode};
use serde_json::{json, Value};

use common::{api_token, mcp_err, mcp_ok, Auth, TestServer};

async fn setup() -> (TestServer, String) {
    let s = TestServer::new().await;
    let token = api_token(&s, "claude").await;
    (s, token)
}

async fn create(s: &TestServer, t: &str, args: Value) -> String {
    let r = mcp_ok(s, t, "create_task", args).await;
    r["task"]["id"].as_str().unwrap().to_owned()
}

async fn goal(s: &TestServer, t: &str, name: &str) -> String {
    let r = mcp_ok(s, t, "create_goal", json!({"name": name})).await;
    r["goal"]["id"].as_str().unwrap().to_owned()
}

async fn task_json(s: &TestServer, t: &str, id: &str) -> Value {
    mcp_ok(s, t, "get_task", json!({"task_id": id})).await["task"].clone()
}

async fn suggest(s: &TestServer, t: &str, task: &str, goal: &str, confidence: f64) -> Value {
    mcp_ok(
        s,
        t,
        "suggest_goal",
        json!({
            "task_id": task,
            "goal_id": goal,
            "confidence": confidence,
            "reason": "Titel passt zum Ziel.",
            "agent": "claude-code@test",
        }),
    )
    .await
}

fn local_today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

async fn flame_at_noon(s: &TestServer, id: &str, day: chrono::NaiveDate) {
    use chrono::TimeZone;
    let start = chrono::Local
        .from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap())
        .earliest()
        .unwrap();
    let end = start + chrono::Duration::minutes(20);
    let log = json!([{"start": start.to_rfc3339(), "end": end.to_rfc3339()}]);
    let id = zunder_core::ids::parse_id(id).unwrap();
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

async fn ki_settings(s: &TestServer) -> Value {
    let session = s.session().await;
    let r = s.get("/api/settings/ki", Auth::Web(&session)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    r.json()
}

async fn set_thresholds(s: &TestServer, body: Value) -> Value {
    let session = s.session().await;
    let r = s
        .request(
            Method::PUT,
            "/api/settings/ki",
            Auth::Web(&session),
            Some(body),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    r.json()
}

fn rows(tally: &Value) -> Vec<(f64, u64, u64)> {
    tally["by_threshold"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["min_probability"].as_f64().unwrap(),
                r["decided"].as_u64().unwrap(),
                r["followed"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn suggest_goal_sets_only_empty_fields_from_the_threshold() {
    let (s, t) = setup().await;
    let steuer = goal(&s, &t, "Finanzen Q1").await;
    let fit = goal(&s, &t, "Fit").await;

    // Sure and empty: set, marked auto.
    let a = create(&s, &t, json!({"title": "Steuer 2026"})).await;
    let r = suggest(&s, &t, &a, &steuer, 0.95).await;
    assert_eq!(r["applied"], true);
    assert_eq!(r["min_confidence"], 0.9);
    assert_eq!(r["proposal"]["auto"], true);
    assert_eq!(r["task"]["goal_id"], steuer.as_str());
    let task = task_json(&s, &t, &a).await;
    assert_eq!(task["goal_proposal"]["value"], steuer.as_str());
    assert_eq!(task["goal_proposal"]["confidence"], 0.95);
    assert_eq!(task["goal_proposal"]["reason"], "Titel passt zum Ziel.");
    assert_eq!(task["goal_proposal"]["agent"], "claude-code@test");

    // Never overwrites a set goal, however sure; the proposal is stored.
    let r = suggest(&s, &t, &a, &fit, 1.0).await;
    assert_eq!(r["applied"], false);
    assert_eq!(task_json(&s, &t, &a).await["goal_id"], steuer.as_str());
    assert_eq!(
        task_json(&s, &t, &a).await["goal_proposal"]["value"],
        fit.as_str()
    );

    // Below the threshold: only a hint.
    let b = create(&s, &t, json!({"title": "Laufen"})).await;
    let r = suggest(&s, &t, &b, &fit, 0.5).await;
    assert_eq!(r["applied"], false);
    assert_eq!(task_json(&s, &t, &b).await["goal_id"], Value::Null);

    // A subtask counts for its root's goal: that field is not empty.
    let child = create(&s, &t, json!({"title": "Belege", "parent_id": a})).await;
    let r = suggest(&s, &t, &child, &fit, 0.99).await;
    assert_eq!(r["applied"], false);
    assert_eq!(task_json(&s, &t, &child).await["goal_id"], Value::Null);

    // "none" never sets anything; "unclear" needs no confidence.
    let c = create(&s, &t, json!({"title": "Irgendwas"})).await;
    let r = suggest(&s, &t, &c, "none", 0.99).await;
    assert_eq!(r["applied"], false);
    assert_eq!(r["proposal"]["value"], "none");
    let r = mcp_ok(
        &s,
        &t,
        "suggest_goal",
        json!({"task_id": c, "goal_id": "unclear", "reason": "Titel sagt nichts.", "agent": "x"}),
    )
    .await;
    assert_eq!(r["applied"], false);
    assert_eq!(r["proposal"]["value"], Value::Null);
    assert_eq!(r["proposal"]["confidence"], Value::Null);
    assert_eq!(task_json(&s, &t, &c).await["goal_id"], Value::Null);

    // A lower threshold in the settings applies to the next call.
    let settings = set_thresholds(&s, json!({"goal_min_confidence": 0.4})).await;
    assert_eq!(settings["goal_min_confidence"], 0.4);
    assert_eq!(settings["day_min_confidence"], 0.9);
    let r = suggest(&s, &t, &b, &fit, 0.5).await;
    assert_eq!(r["applied"], true);
    assert_eq!(task_json(&s, &t, &b).await["goal_id"], fit.as_str());
    let settings = set_thresholds(&s, json!({"goal_min_confidence": null})).await;
    assert_eq!(settings["goal_min_confidence"], 0.9);
}

#[tokio::test]
async fn suggest_goal_refuses_missing_reason_and_unknown_or_closed_goals() {
    let (s, t) = setup().await;
    let g = goal(&s, &t, "Blog").await;
    let closed = goal(&s, &t, "Alt").await;
    mcp_ok(
        &s,
        &t,
        "update_goal",
        json!({"goal_id": closed, "state": "closed"}),
    )
    .await;
    let task = create(&s, &t, json!({"title": "Artikel"})).await;
    let done = create(&s, &t, json!({"title": "Fertig"})).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": done, "status": "done"}),
    )
    .await;
    let base = json!({"task_id": task, "goal_id": g, "confidence": 0.95, "reason": "Passt.", "agent": "x"});
    let with = |key: &str, value: Value| {
        let mut args = base.clone();
        if value.is_null() {
            args.as_object_mut().unwrap().remove(key);
        } else {
            args[key] = value;
        }
        args
    };
    let cases = [
        (
            with("reason", Value::Null),
            "invalid_arguments",
            "no reason",
        ),
        (
            with("reason", json!("   ")),
            "invalid_arguments",
            "blank reason",
        ),
        (
            with("reason", json!("x".repeat(301))),
            "invalid_arguments",
            "long reason",
        ),
        (
            with("confidence", Value::Null),
            "invalid_arguments",
            "no confidence",
        ),
        (
            with("confidence", json!(1.5)),
            "invalid_arguments",
            "confidence > 1",
        ),
        (
            with("goal_id", json!("irgendwas")),
            "invalid_arguments",
            "bad goal",
        ),
        (
            with("goal_id", json!(closed)),
            "invalid_value",
            "closed goal",
        ),
        (
            with("goal_id", json!(zunder_core::ids::new_id().to_string())),
            "invalid_value",
            "unknown goal",
        ),
        (with("task_id", json!(done)), "invalid_value", "closed task"),
        (with("agent", Value::Null), "invalid_arguments", "no agent"),
    ];
    for (args, code, what) in cases {
        let (got, message) = mcp_err(&s, &t, "suggest_goal", args).await;
        assert_eq!(got, code, "{what}: {message}");
    }
    let view = task_json(&s, &t, &task).await;
    assert_eq!(view["goal_id"], Value::Null, "nothing set");
    assert_eq!(view["goal_proposal"], Value::Null, "nothing stored");
}

#[tokio::test]
async fn plan_day_with_entries_plans_from_the_threshold() {
    let (s, t) = setup().await;
    let today = local_today().to_string();
    let a = create(&s, &t, json!({"title": "A"})).await;
    let b = create(&s, &t, json!({"title": "B"})).await;
    let c = create(&s, &t, json!({"title": "C"})).await;
    let rest = create(&s, &t, json!({"title": "Rest", "planned_on": today})).await;
    let entry = |id: &str, confidence: f64| json!({"task_id": id, "confidence": confidence, "reason": format!("Grund {id}")});

    let r = mcp_ok(
        &s,
        &t,
        "plan_day",
        json!({"entries": [entry(&a, 0.95), entry(&b, 0.5), entry(&c, 0.9)], "agent": "claude-code@test"}),
    )
    .await;
    let items: Vec<&str> = r["today"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert_eq!(items, ["A", "C"]);
    assert_eq!(r["min_confidence"], 0.9);
    assert_eq!(r["proposals"].as_array().unwrap().len(), 1);
    assert_eq!(r["proposals"][0]["task_id"], b.as_str());
    assert_eq!(r["proposals"][0]["title"], "B");
    assert_eq!(r["proposals"][0]["reason"], format!("Grund {b}"));
    assert_eq!(task_json(&s, &t, &b).await["planned_on"], Value::Null);
    // The whole day as before: the leftover falls out.
    assert_eq!(task_json(&s, &t, &rest).await["planned_on"], Value::Null);
    assert_eq!(task_json(&s, &t, &c).await["day_rank"], "00015");

    let session = s.session().await;
    let day = s
        .get(
            &format!("/api/today/proposals?date={today}"),
            Auth::Web(&session),
        )
        .await
        .json();
    assert_eq!(day["date"], today.as_str());
    let got: Vec<(String, bool)> = day["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["task_id"].as_str().unwrap().to_owned(),
                e["auto"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [(a.clone(), true), (b.clone(), false), (c.clone(), true)]
    );
    assert_eq!(day["entries"][1]["value"], "1");
    assert_eq!(day["entries"][1]["agent"], "claude-code@test");

    // task_ids stays without a record; a new entries call replaces the day's proposals.
    mcp_ok(&s, &t, "plan_day", json!({"task_ids": [b]})).await;
    let r = mcp_ok(&s, &t, "plan_day", json!({"entries": [entry(&c, 0.2)]})).await;
    assert!(r["today"]["items"].as_array().unwrap().is_empty());
    let day = s.get("/api/today/proposals", Auth::Bearer(&t)).await.json();
    assert_eq!(day["entries"].as_array().unwrap().len(), 1);
    assert_eq!(day["entries"][0]["task_id"], c.as_str());
    assert_eq!(day["entries"][0]["agent"], "mcp:claude");
}

#[tokio::test]
async fn plan_day_refuses_both_forms_and_bad_entries() {
    let (s, t) = setup().await;
    let a = create(&s, &t, json!({"title": "A"})).await;
    let cases = [
        (
            json!({"task_ids": [a], "entries": [{"task_id": a, "confidence": 1, "reason": "x"}]}),
            "both",
        ),
        (
            json!({"entries": [{"task_id": a, "confidence": 1}]}),
            "no reason",
        ),
        (
            json!({"entries": [{"task_id": a, "confidence": 1, "reason": " "}]}),
            "blank reason",
        ),
        (
            json!({"entries": [{"task_id": a, "reason": "x"}]}),
            "no confidence",
        ),
        (
            json!({"entries": [{"task_id": a, "confidence": 2, "reason": "x"}]}),
            "confidence > 1",
        ),
        (
            json!({"entries": [{"task_id": a, "confidence": 1, "reason": "x", "rank": 1}]}),
            "unknown key",
        ),
        (
            json!({"entries": [
                {"task_id": a, "confidence": 1, "reason": "x"},
                {"task_id": a, "confidence": 1, "reason": "y"}
            ]}),
            "duplicate",
        ),
        (json!({}), "neither"),
    ];
    for (args, what) in cases {
        let (code, message) = mcp_err(&s, &t, "plan_day", args).await;
        assert!(!code.is_empty() && !message.is_empty(), "{what}");
        assert_eq!(
            task_json(&s, &t, &a).await["planned_on"],
            Value::Null,
            "{what}: nothing written"
        );
    }
    let day = s.get("/api/today/proposals", Auth::Bearer(&t)).await.json();
    assert!(
        day["entries"].as_array().unwrap().is_empty(),
        "nothing stored"
    );
}

#[tokio::test]
async fn follow_rate_counts_goal_and_day_per_threshold() {
    let (s, t) = setup().await;
    let g1 = goal(&s, &t, "Eins").await;
    let g2 = goal(&s, &t, "Zwei").await;

    // Goal: followed, not followed, "none" on a closed task, auto kept,
    // auto changed; unclear and undecided ones do not count.
    let followed = create(&s, &t, json!({"title": "gefolgt"})).await;
    suggest(&s, &t, &followed, &g1, 0.6).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": followed, "goal_id": g1}),
    )
    .await;
    let other = create(&s, &t, json!({"title": "anders"})).await;
    suggest(&s, &t, &other, &g1, 0.7).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": other, "goal_id": g2}),
    )
    .await;
    let none = create(&s, &t, json!({"title": "keins"})).await;
    suggest(&s, &t, &none, "none", 0.8).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": none, "status": "done"}),
    )
    .await;
    let kept = create(&s, &t, json!({"title": "auto"})).await;
    suggest(&s, &t, &kept, &g1, 0.95).await;
    let changed = create(&s, &t, json!({"title": "auto geändert"})).await;
    suggest(&s, &t, &changed, &g1, 0.95).await;
    mcp_ok(
        &s,
        &t,
        "update_task",
        json!({"task_id": changed, "goal_id": g2}),
    )
    .await;
    let open = create(&s, &t, json!({"title": "offen"})).await;
    suggest(&s, &t, &open, &g2, 0.5).await;

    // Heute: yesterday's last call counts, today's not yet.
    let yesterday = local_today() - chrono::Days::new(1);
    let did = create(&s, &t, json!({"title": "gemacht"})).await;
    let left = create(&s, &t, json!({"title": "liegen gelassen"})).await;
    let taken = create(&s, &t, json!({"title": "angehängt"})).await;
    let entry =
        |id: &str, confidence: f64| json!({"task_id": id, "confidence": confidence, "reason": "x"});
    // An earlier call of the same day is replaced by the last one.
    mcp_ok(
        &s,
        &t,
        "plan_day",
        json!({"date": yesterday.to_string(), "entries": [entry(&left, 0.1)]}),
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    mcp_ok(
        &s,
        &t,
        "plan_day",
        json!({"date": yesterday.to_string(), "entries": [entry(&did, 0.95), entry(&left, 0.92), entry(&taken, 0.5)]}),
    )
    .await;
    flame_at_noon(&s, &did, yesterday).await;
    flame_at_noon(&s, &taken, yesterday).await;
    mcp_ok(&s, &t, "plan_day", json!({"entries": [entry(&left, 0.99)]})).await;

    let stats = ki_settings(&s).await["stats"].clone();
    assert_eq!(stats["goal_asked"], 6);
    assert_eq!(stats["goal"]["decided"], 3);
    assert_eq!(stats["goal"]["followed"], 2);
    assert_eq!(stats["goal"]["auto_set"], 2);
    assert_eq!(stats["goal"]["auto_changed"], 1);
    assert_eq!(
        rows(&stats["goal"]),
        [
            (0.0, 3, 2),
            (0.5, 3, 2),
            (0.6, 3, 2),
            (0.7, 2, 1),
            (0.8, 1, 1),
            (0.9, 0, 0)
        ]
    );
    assert_eq!(stats["day_asked"], 3);
    assert_eq!(stats["day"]["decided"], 3);
    assert_eq!(stats["day"]["followed"], 2);
    assert_eq!(
        rows(&stats["day"]),
        [
            (0.0, 3, 2),
            (0.5, 3, 2),
            (0.6, 2, 1),
            (0.7, 2, 1),
            (0.8, 2, 1),
            (0.9, 2, 1)
        ]
    );

    // Only the web UI reads the settings.
    assert_eq!(
        s.get("/api/settings/ki", Auth::Bearer(&t)).await.status,
        StatusCode::FORBIDDEN
    );
}
