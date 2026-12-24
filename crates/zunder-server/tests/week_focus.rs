//! Fokus der Woche (VCP-166): Laterne writes it with the MCP tool
//! `set_week_focus`, Heute reads it with `GET /api/week-focus` (only while
//! its week is the current one).

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::{mcp_err, mcp_ok, Auth, TestServer, BOOTSTRAP};

/// The current ISO week in the server's time zone, as the server sees it.
async fn current_week(s: &TestServer) -> String {
    let r = s.get("/api/goal-hours", Auth::Bearer(BOOTSTRAP)).await;
    r.json()["week"].as_str().unwrap().to_owned()
}

/// Another valid week than `week` (one year earlier).
fn other_week(week: &str) -> String {
    let year: i32 = week[..4].parse().unwrap();
    let w = &week[6..];
    let w = if w == "53" { "52" } else { w };
    format!("{}-W{w}", year - 1)
}

async fn shown(s: &TestServer, auth: Auth<'_>) -> Value {
    let r = s.get("/api/week-focus", auth).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    r.json()
}

#[tokio::test]
async fn set_week_focus_is_shown_in_its_week_only() {
    let s = TestServer::new().await;
    let week = current_week(&s).await;
    assert_eq!(shown(&s, Auth::Bearer(BOOTSTRAP)).await, Value::Null);

    let out = mcp_ok(
        &s,
        BOOTSTRAP,
        "set_week_focus",
        json!({
            "week": week,
            "text": "  Workshop am Mittwoch halten  ",
            "url": "https://laterne.test/?woche=x",
        }),
    )
    .await;
    let focus = &out["week_focus"];
    assert_eq!(focus["week"], week.as_str());
    assert_eq!(focus["text"], "Workshop am Mittwoch halten");
    assert_eq!(focus["url"], "https://laterne.test/?woche=x");
    assert!(focus["updated_at"].as_str().unwrap().ends_with('Z'));

    // Heute (browser session or token) sees the stored state.
    assert_eq!(&shown(&s, Auth::Bearer(BOOTSTRAP)).await, focus);
    let session = s.session().await;
    assert_eq!(&shown(&s, Auth::Web(&session)).await, focus);
    // Like every /api route: not without credentials.
    assert_eq!(
        s.get("/api/week-focus", Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );

    // Kept across a restart; overwritten by the next call (without url).
    let s = s.restart().await;
    assert_eq!(&shown(&s, Auth::Bearer(BOOTSTRAP)).await, focus);
    let out = mcp_ok(
        &s,
        BOOTSTRAP,
        "set_week_focus",
        json!({"week": week, "text": "Neuer Fokus"}),
    )
    .await;
    assert_eq!(out["week_focus"]["url"], Value::Null);
    assert_eq!(
        shown(&s, Auth::Bearer(BOOTSTRAP)).await["text"],
        "Neuer Fokus"
    );

    // Another week's focus is stored, but Heute shows nothing.
    let old = other_week(&week);
    let out = mcp_ok(
        &s,
        BOOTSTRAP,
        "set_week_focus",
        json!({"week": old, "text": "Vorjahr"}),
    )
    .await;
    assert_eq!(out["week_focus"]["week"], old.as_str());
    assert_eq!(shown(&s, Auth::Bearer(BOOTSTRAP)).await, Value::Null);

    // null or empty text removes it.
    mcp_ok(
        &s,
        BOOTSTRAP,
        "set_week_focus",
        json!({"week": week, "text": "wieder da"}),
    )
    .await;
    for removal in [Value::Null, json!("   ")] {
        let out = mcp_ok(
            &s,
            BOOTSTRAP,
            "set_week_focus",
            json!({"week": week, "text": removal}),
        )
        .await;
        assert_eq!(out, json!({"week_focus": null}));
        assert_eq!(shown(&s, Auth::Bearer(BOOTSTRAP)).await, Value::Null);
    }
}

#[tokio::test]
async fn set_week_focus_checks_its_arguments() {
    let s = TestServer::new().await;
    let cases = [
        (json!({"text": "x"}), "week"),
        (json!({"week": "2026-W52"}), "text"),
        (json!({"week": "2026-52", "text": "x"}), "ISO-Woche"),
        (
            json!({"week": "2026-W52", "text": "x".repeat(501)}),
            "500 Zeichen",
        ),
        (
            json!({"week": "2026-W52", "text": "x", "url": "javascript:alert(1)"}),
            "http",
        ),
        (
            json!({"week": "2026-W52", "text": "x", "farbe": "rot"}),
            "farbe",
        ),
    ];
    for (args, hint) in cases {
        let (code, message) = mcp_err(&s, BOOTSTRAP, "set_week_focus", args.clone()).await;
        assert_eq!(code, "invalid_arguments", "{args}");
        assert!(message.contains(hint), "{args}: {message}");
    }
    assert_eq!(shown(&s, Auth::Bearer(BOOTSTRAP)).await, Value::Null);
}
