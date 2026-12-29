//! `/api` handlers (all behind [`crate::auth::middleware::require_auth`]).

use std::collections::HashMap;
use std::convert::Infallible;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE, VARY};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::{stream, Stream, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_stream::wrappers::BroadcastStream;
use zunder_core::Op;

use super::extract::{parse_id, parse_uuid, ApiJson, ApiQuery};
use crate::app::{
    AgentLogPage, App, CreatedToken, HistoryEntry, PullPage, PushResult, Snapshot, TokenInfo,
};
use crate::auth::{Principal, PrincipalKind};
use crate::calendar::{CalendarSettings, CreatedCalendarFeed};
use crate::error::{AppError, AppResult};
use crate::files::{self, FileInfo};
use crate::flame::{self, FlameOutcome};
use crate::focus::{FocusSettings, FocusUpdate};
use crate::intake::{ChannelInfo, CreatedChannel};
use crate::oauth;
use crate::settings::{
    GithubCheck, GithubSettings, GithubUpdate, TimingCheck, TimingSettings, TimingUpdate,
};
use crate::suggest::{EvalRequest, JevEval, JevSettings, JevUpdate, Suggestion};
use crate::timing::TimingProject;
use crate::week_focus::WeekFocus;

/// Body limit of `/api` requests except push.
pub const API_BODY_LIMIT: usize = 64 * 1024;
/// Body limit of `POST /api/sync/push` (imports send large batches).
pub const PUSH_BODY_LIMIT: usize = 8 * 1024 * 1024;
/// Maximum length of `client_id`.
const MAX_CLIENT_ID_CHARS: usize = 128;

/// The `/api` routes (without auth layer).
pub fn routes() -> Router<App> {
    Router::new()
        .route("/me", get(me))
        .route("/snapshot", get(snapshot))
        .route(
            "/sync/push",
            post(push).layer(DefaultBodyLimit::max(PUSH_BODY_LIMIT)),
        )
        .route("/sync/pull", get(pull))
        .route("/sync/events", get(events))
        .route("/tasks/{id}/history", get(history))
        .route("/agent-log", get(agent_log))
        .route("/tasks/{id}/flame/start", post(flame_start))
        .route("/tasks/{id}/flame/stop", post(flame_stop))
        .route("/tokens", get(list_tokens).post(create_token))
        .route("/tokens/{id}", delete(revoke_token))
        .route("/oauth/clients", get(list_oauth_clients))
        .route("/oauth/clients/{id}", delete(revoke_oauth_client))
        .route(
            "/settings/timing",
            get(timing_settings)
                .put(update_timing_settings)
                .delete(reset_timing_settings),
        )
        .route("/settings/timing/check", post(check_timing))
        .route(
            "/settings/github",
            get(github_settings)
                .put(update_github_settings)
                .delete(reset_github_settings),
        )
        .route("/settings/github/check", post(check_github))
        .route(
            "/settings/jev",
            get(jev_settings)
                .put(update_jev_settings)
                .delete(reset_jev_settings),
        )
        .route("/settings/jev/eval", post(eval_jev))
        .route("/settings/ki", get(ki_settings).put(update_ki_settings))
        .route("/tasks/{id}/proposals", get(task_proposals))
        .route("/today/proposals", get(day_proposals))
        .route("/jev", get(jev_status))
        .route("/pr-status", post(pr_status))
        .route("/goal-hours", get(goal_hours))
        .route("/day-hours", get(day_hours))
        .route("/week-focus", get(week_focus))
        .route(
            "/files",
            post(upload_file).layer(DefaultBodyLimit::max(files::MAX_FILE_BYTES)),
        )
        .route("/files/{id}", get(get_file))
        .route("/ask-attachments/{id}", get(get_ask_attachment))
        .route(
            "/tasks/{id}/suggestion",
            get(task_suggestion).post(suggest_task),
        )
        .route("/settings/timing/projects", get(timing_projects))
        .route(
            "/settings/focus",
            get(focus_settings).put(update_focus_settings),
        )
        .route(
            "/settings/calendar",
            get(calendar_settings)
                .post(create_calendar_feed)
                .delete(disable_calendar_feed),
        )
        .route("/calendar.ics", get(super::calendar::api_feed))
        .route("/devices", get(list_devices))
        .route("/devices/{id}", delete(revoke_device))
        .route(
            "/intake/channels",
            get(list_intake_channels).post(create_intake_channel),
        )
        .route("/intake/channels/{id}", delete(revoke_intake_channel))
        .layer(DefaultBodyLimit::max(API_BODY_LIMIT))
}

async fn me(State(app): State<App>, principal: Principal) -> AppResult<Json<serde_json::Value>> {
    let user = app
        .user(principal.user_id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    Ok(Json(json!({
        "user_id": user.id,
        "name": user.name,
        "email": user.email,
    })))
}

/// Content coding of a snapshot response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coding {
    Br,
    Gzip,
    Identity,
}

impl Coding {
    /// Brotli before gzip before identity, per `Accept-Encoding` (`q=0`
    /// refuses a coding).
    fn negotiate(headers: &HeaderMap) -> Self {
        let (mut br, mut gzip) = (false, false);
        let items = headers
            .get_all(ACCEPT_ENCODING)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','));
        for item in items {
            let mut parts = item.split(';').map(str::trim);
            let coding = parts.next().unwrap_or_default();
            let refused = parts.any(|p| {
                p.split_once('=').is_some_and(|(k, q)| {
                    k.trim().eq_ignore_ascii_case("q")
                        && q.trim().parse::<f32>().is_ok_and(|q| q <= 0.0)
                })
            });
            if refused {
                continue;
            }
            br |= coding.eq_ignore_ascii_case("br");
            gzip |= coding.eq_ignore_ascii_case("gzip");
        }
        match (br, gzip) {
            (true, _) => Coding::Br,
            (false, true) => Coding::Gzip,
            _ => Coding::Identity,
        }
    }

    fn header(self) -> Option<HeaderValue> {
        match self {
            Coding::Br => Some(HeaderValue::from_static("br")),
            Coding::Gzip => Some(HeaderValue::from_static("gzip")),
            Coding::Identity => None,
        }
    }

    /// Serializes `snapshot` as JSON in this coding.
    fn encode(self, snapshot: &Snapshot) -> std::io::Result<Vec<u8>> {
        use std::io::Write;
        match self {
            Coding::Identity => Ok(serde_json::to_vec(snapshot)?),
            Coding::Gzip => {
                let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
                serde_json::to_writer(&mut w, snapshot)?;
                w.finish()
            }
            Coding::Br => {
                // Quality 5 compresses large JSON well at a fraction of the
                // time of higher levels.
                let mut w = brotli::CompressorWriter::new(Vec::new(), 64 * 1024, 5, 22);
                serde_json::to_writer(&mut w, snapshot)?;
                w.flush()?;
                Ok(w.into_inner())
            }
        }
    }
}

/// The full state. Copying, serializing and compressing it takes long for a
/// large state, so all of it runs on the blocking pool (the response carries
/// its own `Content-Encoding`, which the compression layer leaves alone).
async fn snapshot(
    State(app): State<App>,
    _principal: Principal,
    headers: HeaderMap,
) -> AppResult<Response> {
    let coding = Coding::negotiate(&headers);
    let body = tokio::task::spawn_blocking(move || coding.encode(&app.snapshot()))
        .await
        .map_err(|e| AppError::Internal(e.into()))?
        .map_err(|e| AppError::Internal(e.into()))?;
    let mut response = Response::new(axum::body::Body::from(body));
    let h = response.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    h.insert(VARY, HeaderValue::from_static("accept-encoding"));
    if let Some(value) = coding.header() {
        h.insert(CONTENT_ENCODING, value);
    }
    Ok(response)
}

#[derive(Deserialize)]
struct PushBody {
    #[serde(default)]
    client_id: Option<String>,
    ops: Vec<SentOp>,
}

/// An operation as sent, with its IDs in the form the client used. Clients
/// from before CUID2 send UUIDs; the server converts them, but answers with
/// the IDs it was given, so such a client recognizes its own operations.
struct SentOp {
    op: Op,
    op_id: String,
    entity_id: String,
}

impl<'de> Deserialize<'de> for SentOp {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = serde_json::Value::deserialize(deserializer)?;
        let text = |key: &str| {
            raw.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let (op_id, entity_id) = (text("op_id"), text("entity_id"));
        let op = Op::deserialize(raw).map_err(serde::de::Error::custom)?;
        Ok(SentOp {
            op,
            op_id,
            entity_id,
        })
    }
}

/// Writes IDs back in the form the client sent them (see [`SentOp`]).
fn echo_sent_ids(result: &PushResult, sent: &[SentOp]) -> serde_json::Result<Value> {
    let mut ops = HashMap::new();
    let mut entities = HashMap::new();
    for s in sent {
        if s.op.op_id.as_str() != s.op_id {
            ops.insert(s.op.op_id.to_string(), s.op_id.clone());
        }
        if s.op.entity_id.as_str() != s.entity_id {
            entities.insert(s.op.entity_id.to_string(), s.entity_id.clone());
        }
    }
    let mut value = serde_json::to_value(result)?;
    if ops.is_empty() && entities.is_empty() {
        return Ok(value);
    }
    let replace = |v: &mut Value, map: &HashMap<String, String>| {
        if let Some(original) = v.as_str().and_then(|s| map.get(s)) {
            *v = Value::String(original.clone());
        }
    };
    for v in value["accepted"].as_array_mut().into_iter().flatten() {
        replace(v, &ops);
    }
    for r in value["rejected"].as_array_mut().into_iter().flatten() {
        replace(&mut r["op_id"], &ops);
    }
    for w in value["warnings"].as_array_mut().into_iter().flatten() {
        replace(&mut w["entity_id"], &entities);
    }
    Ok(value)
}

async fn push(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<PushBody>,
) -> AppResult<Json<Value>> {
    if body
        .client_id
        .as_ref()
        .is_some_and(|c| c.chars().count() > MAX_CLIENT_ID_CHARS)
    {
        return Err(AppError::bad_request(format!(
            "client_id darf höchstens {MAX_CLIENT_ID_CHARS} Zeichen lang sein"
        )));
    }
    let ops = body.ops.iter().map(|s| s.op.clone()).collect();
    let result = app
        .push(ops, principal.sync_source(), body.client_id)
        .await?;
    let echoed = echo_sent_ids(&result, &body.ops).map_err(|e| AppError::Internal(e.into()))?;
    Ok(Json(echoed))
}

#[derive(Deserialize)]
struct PullQuery {
    #[serde(default)]
    since: i64,
    limit: Option<u32>,
}

async fn pull(
    State(app): State<App>,
    _principal: Principal,
    ApiQuery(q): ApiQuery<PullQuery>,
) -> AppResult<Json<PullPage>> {
    if q.since < 0 {
        return Err(AppError::bad_request("since darf nicht negativ sein"));
    }
    if q.limit == Some(0) {
        return Err(AppError::bad_request("limit muss mindestens 1 sein"));
    }
    let limit = q.limit.unwrap_or(crate::app::DEFAULT_PULL_LIMIT);
    Ok(Json(app.pull(q.since, limit).await?))
}

/// Server-Sent Events: `event: cursor` with the current cursor right away
/// and after every change. Ends on shutdown.
async fn events(State(app): State<App>, _principal: Principal) -> Response {
    // Subscribe before reading the cursor, so no change is missed.
    let rx = app.subscribe();
    let initial = app.cursor();
    let lagged_app = app.clone();
    let cursors =
        stream::once(async move { initial }).chain(BroadcastStream::new(rx).map(move |item| {
            match item {
                Ok(cursor) => cursor,
                // Missed notifications collapse into the current cursor.
                Err(_) => lagged_app.cursor(),
            }
        }));
    let events: std::pin::Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>> = Box::pin(
        cursors
            .map(|cursor| Ok(Event::default().event("cursor").data(cursor.to_string())))
            .take_until(app.shutdown_token().cancelled_owned()),
    );
    let mut response = Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response();
    // Ask reverse proxies not to buffer the stream.
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

async fn history(
    State(app): State<App>,
    _principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<HistoryEntry>>> {
    let id = parse_id(&id)?;
    Ok(Json(app.task_history(id).await?))
}

#[derive(Debug, Deserialize)]
struct AgentLogQuery {
    before: Option<i64>,
    limit: Option<u32>,
}

async fn agent_log(
    State(app): State<App>,
    _principal: Principal,
    ApiQuery(q): ApiQuery<AgentLogQuery>,
) -> AppResult<Json<AgentLogPage>> {
    if q.before.is_some_and(|b| b < 1) {
        return Err(AppError::bad_request("before muss mindestens 1 sein"));
    }
    if q.limit == Some(0) {
        return Err(AppError::bad_request("limit muss mindestens 1 sein"));
    }
    let limit = q.limit.unwrap_or(crate::app::DEFAULT_AGENT_LOG_LIMIT);
    Ok(Json(app.agent_log(q.before, limit).await?))
}

async fn flame_start(
    State(app): State<App>,
    _principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Json<FlameOutcome>> {
    let id = parse_id(&id)?;
    Ok(Json(flame::start(&app, id).await?))
}

async fn flame_stop(
    State(app): State<App>,
    _principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Json<FlameOutcome>> {
    let id = parse_id(&id)?;
    Ok(Json(flame::stop(&app, id).await?))
}

fn require_browser(principal: &Principal) -> AppResult<()> {
    if principal.is_browser() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "API-Tokens lassen sich nur mit einer Browser-Sitzung verwalten".into(),
        ))
    }
}

/// Settings hold credentials of other services, so like API tokens they are
/// managed with a browser session only.
fn require_browser_for_settings(principal: &Principal) -> AppResult<()> {
    if principal.is_browser() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "Einstellungen lassen sich nur mit einer Browser-Sitzung verwalten".into(),
        ))
    }
}

async fn timing_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<TimingSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.timing_settings()))
}

async fn update_timing_settings(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<TimingUpdate>,
) -> AppResult<Json<TimingSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.update_timing_settings(body).await?))
}

async fn reset_timing_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<TimingSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.reset_timing_settings().await?))
}

async fn github_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<GithubSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.github_settings()))
}

async fn update_github_settings(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<GithubUpdate>,
) -> AppResult<Json<GithubSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.update_github_settings(body).await?))
}

async fn reset_github_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<GithubSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.reset_github_settings().await?))
}

async fn check_github(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<GithubCheck>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.check_github().await?))
}

async fn jev_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<JevSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.jev_settings().await?))
}

async fn update_jev_settings(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<JevUpdate>,
) -> AppResult<Json<JevSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.update_jev_settings(body).await?))
}

/// Thresholds and follow rate of Claude's proposals (ZUN-74).
async fn ki_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<crate::proposals::KiSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.ki_settings().await?))
}

async fn update_ki_settings(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<crate::proposals::KiUpdate>,
) -> AppResult<Json<crate::proposals::KiSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.update_ki_settings(body).await?))
}

/// Claude's last goal proposal for a task.
async fn task_proposals(
    State(app): State<App>,
    _principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Json<crate::proposals::TaskProposals>> {
    let id = parse_id(&id)?;
    Ok(Json(app.task_proposals(id).await?))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DayProposalsQuery {
    date: Option<String>,
}

/// Claude's entries of the last `plan_day` call for a day (default today).
async fn day_proposals(
    State(app): State<App>,
    _principal: Principal,
    ApiQuery(q): ApiQuery<DayProposalsQuery>,
) -> AppResult<Json<crate::proposals::DayProposals>> {
    let date = match q.date.as_deref() {
        Some(s) => zunder_core::model::parse_plain_date(s)
            .ok_or_else(|| AppError::bad_request("„date“ muss ein Datum JJJJ-MM-TT sein."))?,
        None => crate::app::local_today(),
    };
    Ok(Json(app.day_proposals(date).await?))
}

async fn reset_jev_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<JevSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.reset_jev_settings().await?))
}

/// Eval run against already sorted tasks (ZUN-53); like the settings only
/// for the browser session, because it sends tasks out.
async fn eval_jev(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<EvalRequest>,
) -> AppResult<Json<JevEval>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.jev_eval(body).await?))
}

/// Whether Jev is set up (no key, no settings): for the browser and the app.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrStatusBody {
    urls: Vec<String>,
}

/// Stores a pasted image (raw bytes as body; the type comes from the bytes).
async fn upload_file(
    State(app): State<App>,
    principal: Principal,
    body: Result<axum::body::Bytes, axum::extract::rejection::BytesRejection>,
) -> AppResult<(StatusCode, Json<FileInfo>)> {
    let bytes = body.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            AppError::PayloadTooLarge(format!(
                "Das Bild ist zu groß (höchstens {} MB).",
                files::MAX_FILE_BYTES / (1024 * 1024)
            ))
        } else {
            AppError::bad_request(rejection.body_text())
        }
    })?;
    let info = app.store_file(principal.user_id, bytes.to_vec()).await?;
    Ok((StatusCode::CREATED, Json(info)))
}

/// An attachment of a question (screenshot or mockup). Not cached: it is
/// deleted once the question is answered. A mockup runs sandboxed in its own
/// opaque origin without network ([`crate::ask_attachments::MOCKUP_CSP`]),
/// also when opened directly.
async fn get_ask_attachment(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let (mime, data) = app.ask_attachment(principal.user_id, id).await?;
    let csp = if mime.starts_with("text/html") {
        crate::ask_attachments::MOCKUP_CSP
    } else {
        "default-src 'none'; sandbox"
    };
    let mut response = data.into_response();
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_str(&mime).map_err(|e| AppError::Internal(e.into()))?,
    );
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    headers.insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

/// A stored image. Its ID is the hash of its bytes, so it never changes:
/// the browser may keep it (privately) for good.
async fn get_file(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let (mime, data) = app.file(principal.user_id, id).await?;
    let mut response = data.into_response();
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_str(&mime).map_err(|e| AppError::Internal(e.into()))?,
    );
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    headers.insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    Ok(response)
}

/// Status of the GitHub PRs behind the given links.
async fn pr_status(
    State(app): State<App>,
    _principal: Principal,
    ApiJson(body): ApiJson<PrStatusBody>,
) -> AppResult<Json<crate::app::PrStatuses>> {
    Ok(Json(app.pr_statuses(body.urls).await?))
}

#[derive(Deserialize)]
struct GoalHoursQuery {
    week: Option<String>,
}

/// Timing hours per active goal for an ISO week (default: this week).
async fn goal_hours(
    State(app): State<App>,
    _principal: Principal,
    ApiQuery(q): ApiQuery<GoalHoursQuery>,
) -> AppResult<Json<crate::goal_hours::GoalHours>> {
    let week = match q.week.as_deref() {
        Some(s) => zunder_core::IsoWeek::parse(s).ok_or_else(|| {
            AppError::bad_request("„week“ muss eine ISO-Woche JJJJ-Www sein, z. B. 2026-W48.")
        })?,
        None => zunder_core::IsoWeek::of(crate::app::local_today()),
    };
    Ok(Json(app.goal_hours(week).await))
}

#[derive(Deserialize)]
struct DayHoursQuery {
    from: String,
    to: String,
}

/// Private r-worktime minutes per day from `from` to `to` (logbook,
/// ZUN-67), at most 62 days.
async fn day_hours(
    State(app): State<App>,
    _principal: Principal,
    ApiQuery(q): ApiQuery<DayHoursQuery>,
) -> AppResult<Json<crate::day_hours::DayHours>> {
    let date = zunder_core::model::parse_plain_date;
    let days = date(&q.from)
        .zip(date(&q.to))
        .and_then(|(from, to)| crate::day_hours::days_between(from, to))
        .ok_or_else(|| {
            AppError::bad_request(
                "„from“ und „to“ müssen Tage JJJJ-MM-TT sein, „to“ nicht vor „from“, höchstens 62 Tage.",
            )
        })?;
    Ok(Json(app.day_hours(days).await))
}

/// Fokus der Woche for Heute (VCP-166): `null` unless it is the current
/// week's. Read-only; Laterne writes it with the MCP tool `set_week_focus`.
async fn week_focus(
    State(app): State<App>,
    _principal: Principal,
) -> AppResult<Json<Option<WeekFocus>>> {
    Ok(Json(app.current_week_focus().await?))
}

async fn jev_status(
    State(app): State<App>,
    _principal: Principal,
) -> AppResult<Json<crate::suggest::JevStatus>> {
    Ok(Json(app.jev_status().await?))
}

/// The stored proposal (`null` when there is none).
async fn task_suggestion(
    State(app): State<App>,
    _principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Json<Option<Suggestion>>> {
    let id = parse_id(&id)?;
    Ok(Json(app.task_suggestion(id).await?))
}

/// Asks the decision model; only browser sessions and the app's devices,
/// so an agent's token cannot send tasks out.
async fn suggest_task(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<Json<Suggestion>> {
    if !principal.is_browser() && !matches!(principal.kind, PrincipalKind::Device { .. }) {
        return Err(AppError::Forbidden(
            "Vorschläge holt nur die Oberfläche (Browser oder App)".into(),
        ));
    }
    let id = parse_id(&id)?;
    Ok(Json(app.suggest_task(id).await?))
}

async fn check_timing(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<TimingCheck>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.check_timing().await?))
}

async fn timing_projects(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<Vec<TimingProject>>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.timing_projects().await?))
}

/// "Erst für dich" holds no credentials, only a day and a task ID, so
/// besides browsers the app's devices may read and write it (contract 5.1);
/// API and OAuth tokens may not.
fn require_browser_or_device(principal: &Principal) -> AppResult<()> {
    if principal.is_browser() || matches!(principal.kind, PrincipalKind::Device { .. }) {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "„Erst für dich“ gibt es nur mit einer Browser-Sitzung oder dem Geräte-Token der Zunder-App"
                .into(),
        ))
    }
}

async fn focus_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<FocusSettings>> {
    require_browser_or_device(&principal)?;
    Ok(Json(app.focus_settings().await?))
}

async fn update_focus_settings(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<FocusUpdate>,
) -> AppResult<Json<FocusSettings>> {
    require_browser_or_device(&principal)?;
    Ok(Json(app.update_focus_settings(body).await?))
}

async fn calendar_settings(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<CalendarSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.calendar_settings().await?))
}

async fn create_calendar_feed(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<(StatusCode, Json<CreatedCalendarFeed>)> {
    require_browser_for_settings(&principal)?;
    Ok((StatusCode::CREATED, Json(app.create_calendar_feed().await?)))
}

async fn disable_calendar_feed(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<CalendarSettings>> {
    require_browser_for_settings(&principal)?;
    Ok(Json(app.disable_calendar_feed().await?))
}

async fn list_tokens(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<Vec<TokenInfo>>> {
    require_browser(&principal)?;
    Ok(Json(app.list_tokens(principal.user_id).await?))
}

#[derive(Deserialize)]
struct CreateTokenBody {
    name: String,
}

async fn create_token(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<CreateTokenBody>,
) -> AppResult<(StatusCode, Json<CreatedToken>)> {
    require_browser(&principal)?;
    let token = app.create_token(principal.user_id, &body.name).await?;
    Ok((StatusCode::CREATED, Json(token)))
}

async fn revoke_token(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    require_browser(&principal)?;
    let id = parse_uuid(&id)?;
    app.revoke_token(principal.user_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_oauth_clients(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<Vec<oauth::ClientInfo>>> {
    require_browser(&principal)?;
    Ok(Json(
        oauth::connected_clients(&app, principal.user_id).await?,
    ))
}

async fn revoke_oauth_client(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    require_browser(&principal)?;
    oauth::revoke_client(&app, principal.user_id, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_devices(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<Vec<oauth::DeviceInfo>>> {
    require_browser(&principal)?;
    Ok(Json(oauth::devices(&app, principal.user_id).await?))
}

async fn revoke_device(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    require_browser(&principal)?;
    let id = parse_uuid(&id)?;
    oauth::revoke_device(&app, principal.user_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Intake channels carry a credential for another server, so like API
/// tokens they are managed with a browser session only.
fn require_browser_for_intake(principal: &Principal) -> AppResult<()> {
    if principal.is_browser() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "Eingänge lassen sich nur mit einer Browser-Sitzung verwalten".into(),
        ))
    }
}

async fn list_intake_channels(
    State(app): State<App>,
    principal: Principal,
) -> AppResult<Json<Vec<ChannelInfo>>> {
    require_browser_for_intake(&principal)?;
    Ok(Json(app.list_intake_channels(principal.user_id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateChannelBody {
    name: String,
    project_id: String,
}

async fn create_intake_channel(
    State(app): State<App>,
    principal: Principal,
    ApiJson(body): ApiJson<CreateChannelBody>,
) -> AppResult<(StatusCode, Json<CreatedChannel>)> {
    require_browser_for_intake(&principal)?;
    let channel = app
        .create_intake_channel(principal.user_id, &body.name, &body.project_id)
        .await?;
    Ok((StatusCode::CREATED, Json(channel)))
}

async fn revoke_intake_channel(
    State(app): State<App>,
    principal: Principal,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    require_browser_for_intake(&principal)?;
    let id = zunder_core::ids::Id::parse(&id)
        .ok_or_else(|| AppError::bad_request(format!("Ungültige ID: {id}")))?;
    app.revoke_intake_channel(principal.user_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
