//! Tool handlers. Every mutation goes through [`App::mutate_atomic`]
//! (validation, op log, broadcast) with the caller's source
//! (`mcp:<token-name>`); flames go through [`crate::flame`].

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{json, Map, Value};
use time::Date;
use uuid::Uuid;
use zunder_core::ask::{attachment_ids, validate_ask, Ask};
use zunder_core::balance;
use zunder_core::defer::{self, DeferTarget, FREE_DEFERRALS};
use zunder_core::hlc::system_time_ms;
use zunder_core::ids::Id;
use zunder_core::model::fields::{
    area as fa, comment as fc, goal as fg, project as fp, task as ft,
};
use zunder_core::model::{format_date, format_rfc3339, parse_plain_date, MAX_DEFERRALS};
use zunder_core::planning;
use zunder_core::search::search;
use zunder_core::{
    AreaState, Due, EntityKind, ForWhom, GoalState, IsoWeek, Location, OpBatch, PhoenixRole,
    ProjectStatus, Recurrence, State, TaskStatus, TaskType, Weight,
};

use rusqlite::Connection;

use super::args::Args;
use super::schema::{definitions, ToolDef};
use crate::app::{format_ms, now_ms, App, ServerZone, Source};
use crate::ask_text::{ask_markdown, default_summary};
use crate::db;
use crate::error::{AppError, AppResult};
use crate::flame;
use crate::goal_hours::{flame_project_ref, GoalHoursStatus, TIMING_TIMEOUT};
use crate::proposals::{self, GoalChoice, KIND_DAY, KIND_GOAL};
use crate::timing::project_path;
use crate::views::{
    claim_active, flame_running, location_kind, AreaView, CommentView, GoalRef, GoalView,
    ProjectView, TaskRef, TaskView, TodayListView,
};

/// Task fields that `create_task` and `update_task` pass through to the
/// core unchanged (besides `title`).
const TASK_FIELDS: &[&str] = &[
    ft::DESCRIPTION,
    ft::TYPE,
    ft::STATUS,
    ft::DUE,
    ft::REMIND_AT,
    ft::LINKS,
    ft::VAULT_LINKS,
    ft::PHOENIX,
    ft::WEIGHT,
    ft::FOR_WHOM,
    ft::RECURRENCE,
    ft::PLAN,
    ft::BRANCH,
    ft::PR_URL,
    ft::PR_URLS,
    ft::SESSION_URL,
    ft::ASK_SUMMARY,
    ft::GOAL_ID,
    ft::PLANNED_ON,
    ft::DAY_RANK,
];

/// Fields of a goal that `create_goal` and `update_goal` pass through to the
/// core unchanged (besides `name` and `state`).
const GOAL_FIELDS: &[&str] = &[
    fg::EMOJI,
    fg::LEAD,
    fg::LEAD_PER_WEEK,
    fg::STORM,
    fg::STARTS_ON,
    fg::ENDS_ON,
    fg::RANK,
];

/// Longest span of `done_log` in days and its default.
const MAX_LOG_DAYS: u64 = 92;
const DEFAULT_LOG_DAYS: u64 = 14;

/// Fields of a subtask in `decompose_task`.
const SUBTASK_FIELDS: &[&str] = &[
    ft::TITLE,
    ft::DESCRIPTION,
    ft::TYPE,
    ft::STATUS,
    ft::DUE,
    ft::REMIND_AT,
    ft::PLAN,
];

/// Highest accepted `undated_ack_weeks` of filter_tasks (ten years).
const MAX_UNDATED_ACK_WEEKS: u64 = 520;

const MAX_SUBTASKS: usize = 50;
const MAX_AGENT_CHARS: usize = 200;

/// Idempotency key of create_task (ZUN-57) and its maximum length.
const CLIENT_REF: &str = "client_ref";
const MAX_CLIENT_REF_CHARS: usize = 128;

/// How sure the agent is that a task is ready for review.
const REVIEW_CONFIDENCE: &str = "review_confidence";

fn tools() -> &'static [ToolDef] {
    static TOOLS: OnceLock<Vec<ToolDef>> = OnceLock::new();
    TOOLS.get_or_init(definitions)
}

/// The `tools/list` result.
pub fn list() -> Value {
    json!({"tools": tools().iter().map(ToolDef::to_json).collect::<Vec<_>>()})
}

/// Tool that agents could once call and no longer may (ZUN-68): deleting
/// cascades to all subtasks and cannot be undone over MCP, so it stays in the
/// app. Its name answers with a hint instead of „unknown tool“.
const REMOVED_DELETE_TASK: &str = "delete_task";

/// Runs a tool and returns the `tools/call` result (`None` for an unknown
/// tool). Errors become results with `isError: true`.
pub async fn call(
    app: &App,
    source: Source,
    user_id: Uuid,
    name: &str,
    args: Map<String, Value>,
) -> Option<Value> {
    if name == REMOVED_DELETE_TASK {
        return Some(tool_result(Err(AppError::BadRequest {
            code: "delete_not_allowed",
            message: "Agenten löschen keine Aufgaben: Setze sie stattdessen mit update_task auf \
                      status: dropped; endgültig löschen kann nur der Mensch in der App."
                .to_owned(),
        })));
    }
    let def = tools().iter().find(|t| t.name == name)?;
    let args = Args::new(args);
    let result = match refuse_server_fields(&args)
        .and_then(|()| args.check(def.properties(), def.required()))
    {
        Ok(()) => dispatch(app, source, user_id, name, &args).await,
        Err(e) => Err(e),
    };
    Some(tool_result(result))
}

/// `flame_log` is written by the server alone, whatever the tool.
fn refuse_server_fields(args: &Args) -> AppResult<()> {
    if args.raw(ft::FLAME_LOG).is_some() {
        return Err(AppError::BadRequest {
            code: "invalid_value",
            message: "Die Flammen-Historie („flame_log“) schreibt nur der Server, wenn eine \
                      Flamme endet; sie lässt sich nicht setzen."
                .to_owned(),
        });
    }
    Ok(())
}

fn tool_result(result: AppResult<Value>) -> Value {
    match result {
        Ok(value) => json!({
            "content": [{"type": "text", "text": value.to_string()}],
            "structuredContent": value,
            "isError": false,
        }),
        Err(e) => {
            if let AppError::Internal(inner) = &e {
                tracing::error!(error = ?inner, "MCP tool failed");
            }
            let message = e.to_string();
            json!({
                "content": [{"type": "text", "text": message}],
                "structuredContent": {"error": {"code": e.code(), "message": message}},
                "isError": true,
            })
        }
    }
}

async fn dispatch(
    app: &App,
    source: Source,
    user_id: Uuid,
    name: &str,
    args: &Args,
) -> AppResult<Value> {
    match name {
        "filter_tasks" => filter_tasks(app, args).await,
        "get_task" => get_task(app, args).await,
        "suggest_goal" => suggest_goal(app, source, args).await,
        "create_task" => create_task(app, source, user_id, args).await,
        "update_task" => update_task(app, source, user_id, args).await,
        "upload_attachment" => upload_attachment(app, user_id, args).await,
        "defer_task" => defer_task(app, source, args).await,
        "move_task" => move_task(app, source, args).await,
        "search" => search_all(app, args).await,
        "claim_task" => claim_task(app, source, args).await,
        "release_task" => release_task(app, source, args).await,
        "decompose_task" => decompose_task(app, source, args).await,
        "list_structure" => list_structure(app, args).await,
        "week_balance" => week_balance(app, args).await,
        "create_area" => create_area(app, source, args).await,
        "update_area" => update_area(app, source, args).await,
        "create_project" => create_project(app, source, args).await,
        "update_project" => update_project(app, source, args).await,
        "start_flame" => start_flame(app, args).await,
        "stop_flame" => stop_flame(app, args).await,
        "get_task_history" => task_history(app, args).await,
        "add_comment" => add_comment(app, source, args).await,
        "answer_question" => answer_question(app, source, args).await,
        "list_goals" => list_goals(app, args).await,
        "create_goal" => create_goal(app, source, args).await,
        "update_goal" => update_goal(app, source, args).await,
        "plan_day" => plan_day(app, source, args).await,
        "goal_input" => goal_input(app, args).await,
        "done_log" => done_log(app, args).await,
        "set_week_focus" => set_week_focus(app, args).await,
        other => Err(AppError::Internal(anyhow::anyhow!(
            "tool {other} has no handler"
        ))),
    }
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::BadRequest {
        code: "invalid_arguments",
        message: message.into(),
    }
}

fn to_json<T: serde::Serialize>(value: &T) -> AppResult<Value> {
    serde_json::to_value(value).map_err(|e| AppError::Internal(e.into()))
}

/// The view of a task after a change, with the warnings of the change.
fn task_result(app: &App, id: Id, warnings: &[zunder_core::Warning]) -> AppResult<Value> {
    let view = app
        .read(|s| TaskView::build(s, id, system_time_ms(), false))
        .ok_or_else(|| AppError::NotFound(format!("Aufgabe {id} nicht gefunden.")))?;
    Ok(json!({"task": view, "warnings": warnings}))
}

/// Present values of `keys` (explicit `null` included when `keep_null`).
fn present(args: &Args, keys: &[&'static str], keep_null: bool) -> Vec<(&'static str, Value)> {
    keys.iter()
        .filter_map(|k| {
            let v = if keep_null {
                args.raw(k)
            } else {
                args.value(k)
            };
            v.map(|v| (*k, json_text_object(k, v)))
        })
        .collect()
}

/// A client whose tool list predates `recurrence` (MCP clients cache it for the whole
/// conversation) sends the rhythm as JSON text. Such a text is read as the value it
/// spells; anything else stays as given and the core rejects it with its usual message.
fn json_text_object(key: &str, value: &Value) -> Value {
    if key == ft::RECURRENCE {
        if let Some(text) = value.as_str() {
            if let Ok(parsed @ (Value::Object(_) | Value::Null)) = serde_json::from_str(text.trim())
            {
                return parsed;
            }
        }
    }
    value.clone()
}

fn live_area(state: &State, id: Id) -> AppResult<()> {
    state
        .live_entity(EntityKind::Area, id)
        .map(|_| ())
        .ok_or_else(|| AppError::NotFound(format!("Bereich {id} nicht gefunden.")))
}

fn live_project(state: &State, id: Id) -> AppResult<()> {
    state
        .live_entity(EntityKind::Project, id)
        .map(|_| ())
        .ok_or_else(|| AppError::NotFound(format!("Projekt {id} nicht gefunden.")))
}

/// Whether a field change would actually change the stored value.
fn changes(state: &State, kind: EntityKind, id: Id, field: &str, value: &Value) -> bool {
    let current = state
        .entity(kind, id)
        .and_then(|e| e.field(field))
        .map_or(&Value::Null, |f| &f.value);
    current != value
}

// ----- reading -------------------------------------------------------------------

struct TaskFilter {
    location: Option<String>,
    area_id: Option<Id>,
    project_id: Option<Id>,
    statuses: Option<Vec<TaskStatus>>,
    types: Option<Vec<TaskType>>,
    phoenix_role: Option<PhoenixRole>,
    phoenix_fire: Option<IsoWeek>,
    weights: Option<Vec<Weight>>,
    has_weight: Option<bool>,
    for_whom: Option<Vec<ForWhom>>,
    has_waiting_on: Option<bool>,
    /// A name, compared without case.
    waiting_on: Option<String>,
    min_deferrals: Option<u32>,
    due_before: Option<Date>,
    due_after: Option<Date>,
    closed_after: Option<Due>,
    closed_before: Option<Due>,
    include_closed: bool,
    /// `parent_id` as given (UUID or ClickUp ID) …
    parent: Option<TaskRef>,
    /// … and resolved against the state that is being filtered.
    parent_id: Option<Id>,
    claimed_by: Option<String>,
    flame_running: Option<bool>,
    has_due: Option<bool>,
    undated_ack: Option<bool>,
    /// A mark older than this many weeks counts as expired.
    undated_ack_weeks: Option<u64>,
    /// With (`true`) or without (`false`) a recurrence.
    recurring: Option<bool>,
    goal: Option<GoalFilter>,
    planned_on: Option<Date>,
    order_by: OrderBy,
    reverse: bool,
    offset: usize,
    limit: usize,
}

/// The `goal_id` filter: one effective goal or none at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GoalFilter {
    Goal(Id),
    None,
}

/// Sort order of filter_tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrderBy {
    /// Due date (undated last), then creation.
    Due,
    Created,
    Updated,
    StatusChanged,
}

const ORDER_BY_CODES: [&str; 4] = ["due", "created", "updated", "status_changed"];

impl std::str::FromStr for OrderBy {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, ()> {
        match s {
            "due" => Ok(OrderBy::Due),
            "created" => Ok(OrderBy::Created),
            "updated" => Ok(OrderBy::Updated),
            "status_changed" => Ok(OrderBy::StatusChanged),
            _ => Err(()),
        }
    }
}

/// Highest accepted `offset` of filter_tasks.
const MAX_OFFSET: u64 = 1_000_000;

fn day(args: &Args, key: &str) -> AppResult<Option<Date>> {
    Ok(moment(args, key)?.map(|d| d.date()))
}

/// A calendar day `JJJJ-MM-TT` (nothing else).
fn plain_day(args: &Args, key: &str) -> AppResult<Option<Date>> {
    match args.str(key)? {
        None => Ok(None),
        Some(s) => parse_plain_date(s)
            .map(Some)
            .ok_or_else(|| invalid(format!("„{key}“ muss ein Datum JJJJ-MM-TT sein."))),
    }
}

/// Today in the server's time zone.
fn today() -> AppResult<Date> {
    local_day(system_time_ms())
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("no local calendar day")))
}

fn moment(args: &Args, key: &str) -> AppResult<Option<Due>> {
    match args.str(key)? {
        None => Ok(None),
        Some(s) => Due::parse(s).map(Some).ok_or_else(|| {
            invalid(format!(
                "„{key}“ muss ein Datum (JJJJ-MM-TT) oder ein RFC-3339-Zeitpunkt sein."
            ))
        }),
    }
}

/// The calendar day of `ms` in the server's time zone (`TZ`).
fn local_day(ms: u64) -> Option<Date> {
    use chrono::{Datelike, TimeZone};
    let day = chrono::Local
        .timestamp_millis_opt(i64::try_from(ms).ok()?)
        .single()?
        .date_naive();
    Date::from_ordinal_date(day.year(), u16::try_from(day.ordinal()).ok()?).ok()
}

/// How `ms` compares with a bound: a date compares by calendar day in the
/// server's time zone, an RFC 3339 instant exactly.
fn cmp_moment(ms: u64, bound: &Due) -> Option<std::cmp::Ordering> {
    match bound {
        Due::Date(d) => local_day(ms).map(|day| day.cmp(d)),
        Due::DateTime(t) => Some(i128::from(ms).cmp(&(t.unix_timestamp_nanos() / 1_000_000))),
    }
}

impl TaskFilter {
    fn parse(args: &Args) -> AppResult<Self> {
        let location = args.str("location")?.map(str::to_owned);
        if let Some(l) = &location {
            if !["inbox", "loose", "area", "project"].contains(&l.as_str()) {
                return Err(invalid(format!(
                    "Ungültiger Wert „{l}“ für „location“. Erlaubt: inbox, loose, area, project."
                )));
            }
        }
        let phoenix_fire = match args.str("phoenix_fire")? {
            None => None,
            Some(s) => Some(IsoWeek::parse(s).ok_or_else(|| {
                invalid("„phoenix_fire“ muss eine ISO-Woche JJJJ-Www sein, z. B. 2026-W45.")
            })?),
        };
        let closed_after = moment(args, "closed_after")?;
        let closed_before = moment(args, "closed_before")?;
        let undated_ack = args.bool("undated_ack")?;
        let undated_ack_weeks = match args.value("undated_ack_weeks") {
            None => None,
            Some(_) if undated_ack.is_none() => {
                return Err(invalid(
                    "„undated_ack_weeks“ wirkt nur zusammen mit „undated_ack“.",
                ))
            }
            Some(_) => Some(args.int("undated_ack_weeks", 1, MAX_UNDATED_ACK_WEEKS, 1)?),
        };
        Ok(TaskFilter {
            location,
            area_id: args.id("area_id")?,
            project_id: args.id("project_id")?,
            statuses: args.codes("status", &TaskStatus::codes())?,
            types: args.codes("type", &TaskType::codes())?,
            phoenix_role: args.code("phoenix_role", &PhoenixRole::codes())?,
            phoenix_fire,
            weights: args.codes("weight", &Weight::codes())?,
            has_weight: args.bool("has_weight")?,
            for_whom: args.codes("for_whom", &ForWhom::codes())?,
            has_waiting_on: args.bool("has_waiting_on")?,
            waiting_on: args
                .non_empty_str("waiting_on")?
                .map(|name| name.trim().to_lowercase()),
            min_deferrals: match args.value("min_deferrals") {
                None => None,
                Some(_) => Some(args.int("min_deferrals", 1, MAX_DEFERRALS, 1)? as u32),
            },
            due_before: day(args, "due_before")?,
            due_after: day(args, "due_after")?,
            // A closing date only matches closed tasks, of any age.
            include_closed: args.bool("include_closed")?.unwrap_or(false)
                || closed_after.is_some()
                || closed_before.is_some(),
            closed_after,
            closed_before,
            parent: args.task_link("parent_id")?.flatten(),
            parent_id: None,
            claimed_by: args.str("claimed_by")?.map(str::to_owned),
            flame_running: args.bool("flame_running")?,
            has_due: args.bool("has_due")?,
            undated_ack,
            undated_ack_weeks,
            recurring: args.bool("recurring")?,
            goal: match args.str("goal_id")? {
                None => None,
                Some("none") => Some(GoalFilter::None),
                Some(s) => Some(GoalFilter::Goal(zunder_core::ids::parse_id(s).ok_or_else(
                    || invalid("„goal_id“ muss eine ID aus list_goals oder „none“ sein."),
                )?)),
            },
            planned_on: plain_day(args, "planned_on")?,
            order_by: args
                .code("order_by", &ORDER_BY_CODES)?
                .unwrap_or(OrderBy::Due),
            reverse: args.bool("reverse")?.unwrap_or(false),
            offset: args.int("offset", 0, MAX_OFFSET, 0)? as usize,
            limit: args.int("limit", 1, 500, 100)? as usize,
        })
    }

    fn matches(&self, state: &State, task: &zunder_core::Task, now: u64) -> bool {
        // A running flame is found whatever the task's status and age.
        let finds_flame = self.flame_running == Some(true);
        if !self.include_closed && !finds_flame && !state.is_visible_by_default(task.id, now) {
            return false;
        }
        if self
            .flame_running
            .is_some_and(|running| flame_running(task) != running)
        {
            return false;
        }
        if self.closed_after.is_some() || self.closed_before.is_some() {
            if !task.status.is_closed() {
                return false;
            }
            let changed = state.status_changed_at(task.id).map_or(0, |h| h.wall_ms());
            let after = self.closed_after.as_ref().is_none_or(|b| {
                cmp_moment(changed, b).is_some_and(|o| o != std::cmp::Ordering::Less)
            });
            let before = self.closed_before.as_ref().is_none_or(|b| {
                cmp_moment(changed, b).is_some_and(|o| o != std::cmp::Ordering::Greater)
            });
            if !after || !before {
                return false;
            }
        }
        let location = state.effective_location(task.id).unwrap_or(task.location);
        if self
            .location
            .as_deref()
            .is_some_and(|k| k != location_kind(location))
        {
            return false;
        }
        if let Some(area) = self.area_id {
            let in_area = match location {
                Location::Area { id } => id == area,
                Location::Project { id } => state.project(id).is_some_and(|p| p.area_id == area),
                _ => false,
            };
            if !in_area {
                return false;
            }
        }
        if self
            .project_id
            .is_some_and(|p| location != (Location::Project { id: p }))
        {
            return false;
        }
        if self
            .statuses
            .as_ref()
            .is_some_and(|s| !s.contains(&task.status))
        {
            return false;
        }
        if self
            .types
            .as_ref()
            .is_some_and(|t| !t.contains(&task.task_type))
        {
            return false;
        }
        if self
            .phoenix_role
            .is_some_and(|r| task.phoenix.is_none_or(|p| p.role != r))
        {
            return false;
        }
        if self
            .phoenix_fire
            .is_some_and(|f| task.phoenix.is_none_or(|p| p.fire != f))
        {
            return false;
        }
        if self
            .weights
            .as_ref()
            .is_some_and(|w| task.weight.is_none_or(|t| !w.contains(&t)))
        {
            return false;
        }
        if self
            .has_weight
            .is_some_and(|has| task.weight.is_some() != has)
        {
            return false;
        }
        if self
            .for_whom
            .as_ref()
            .is_some_and(|f| task.for_whom.is_none_or(|t| !f.contains(&t)))
        {
            return false;
        }
        if self
            .has_waiting_on
            .is_some_and(|has| task.waiting_on.is_some() != has)
        {
            return false;
        }
        if let Some(name) = &self.waiting_on {
            if task
                .waiting_on
                .as_deref()
                .is_none_or(|w| w.trim().to_lowercase() != *name)
            {
                return false;
            }
        }
        if self.min_deferrals.is_some_and(|min| task.deferrals < min) {
            return false;
        }
        if self.has_due.is_some_and(|has| task.due.is_some() != has) {
            return false;
        }
        if self
            .recurring
            .is_some_and(|recurring| task.recurrence.is_some() != recurring)
        {
            return false;
        }
        if self
            .undated_ack
            .is_some_and(|marked| self.undated_ack_valid(task, now) != marked)
        {
            return false;
        }
        let due = task.due.map(|d| d.date());
        if self.due_before.is_some_and(|b| due.is_none_or(|d| d > b)) {
            return false;
        }
        if self.due_after.is_some_and(|a| due.is_none_or(|d| d < a)) {
            return false;
        }
        if self.parent_id.is_some_and(|p| task.parent_id != Some(p)) {
            return false;
        }
        if self.planned_on.is_some_and(|d| task.planned_on != Some(d)) {
            return false;
        }
        if let Some(wanted) = self.goal {
            let goal = planning::effective_goal(state, task.id);
            let matches = match wanted {
                GoalFilter::None => goal.is_none(),
                GoalFilter::Goal(id) => goal == Some(id),
            };
            if !matches {
                return false;
            }
        }
        if let Some(agent) = &self.claimed_by {
            if task.claimed_by.as_deref() != Some(agent) || !claim_active(task, now) {
                return false;
            }
        }
        true
    }

    /// Whether the task carries an "undated on purpose" mark that has not
    /// expired (`undated_ack_weeks`) at `now`.
    fn undated_ack_valid(&self, task: &zunder_core::Task, now: u64) -> bool {
        let Some(marked) = task.undated_ack else {
            return false;
        };
        self.undated_ack_weeks.is_none_or(|weeks| {
            let marked_ms = marked.unix_timestamp_nanos() / 1_000_000;
            let max_age_ms = i128::from(weeks) * 7 * 24 * 60 * 60 * 1000;
            marked_ms + max_age_ms > i128::from(now)
        })
    }
}

// The full scans below run on the blocking pool (`read_blocking`).

async fn filter_tasks(app: &App, args: &Args) -> AppResult<Value> {
    let mut filter = TaskFilter::parse(args)?;
    let now = system_time_ms();
    let (offset, limit) = (filter.offset, filter.limit);
    let (tasks, total) = app
        .read_blocking(move |state| {
            filter.parent_id = filter.parent.as_ref().map(|p| p.candidate_id(state));
            let mut hits: Vec<_> = state
                .live_tasks()
                .filter(|t| filter.matches(state, t, now))
                .map(|t| {
                    let key = match filter.order_by {
                        OrderBy::Due | OrderBy::Created => {
                            state.created_at(EntityKind::Task, t.id).cloned()
                        }
                        OrderBy::Updated => state.updated_at(EntityKind::Task, t.id).cloned(),
                        OrderBy::StatusChanged => state.status_changed_at(t.id).cloned(),
                    };
                    (t.due.map(|d| d.date()), key, t.id)
                })
                .collect();
            hits.sort_by(|a, b| {
                let due = match (filter.order_by, a.0, b.0) {
                    (OrderBy::Due, Some(x), Some(y)) => x.cmp(&y),
                    (OrderBy::Due, Some(_), None) => std::cmp::Ordering::Less,
                    (OrderBy::Due, None, Some(_)) => std::cmp::Ordering::Greater,
                    _ => std::cmp::Ordering::Equal,
                };
                let order = due.then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2));
                if filter.reverse {
                    order.reverse()
                } else {
                    order
                }
            });
            let total = hits.len();
            let blocks = state.blocks_index();
            let tasks: Vec<TaskView> = hits
                .into_iter()
                .skip(offset)
                .take(limit)
                .filter_map(|(_, _, id)| TaskView::build_with(state, &blocks, id, now, false))
                .collect();
            (tasks, total)
        })
        .await?;
    let end = offset + tasks.len();
    Ok(json!({
        "tasks": tasks,
        "count": tasks.len(),
        "total": total,
        "offset": offset,
        "truncated": end < total,
        "next_offset": (end < total).then_some(end),
    }))
}

async fn get_task(app: &App, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let now = system_time_ms();
    let (id, mut out) = app.read(|state| {
        let id = target.resolve(state, false)?;
        let mut view = TaskView::build(state, id, now, true)
            .ok_or_else(|| AppError::NotFound(format!("Aufgabe {id} nicht gefunden.")))?;
        view.comments = Some(CommentView::of_task(state, id));
        Ok::<_, AppError>((id, json!({"task": view})))
    })?;
    // Claude's last goal proposal (ZUN-74), not synced, so not in the view.
    out["task"]["goal_proposal"] = to_json(&app.last_goal_proposal(id).await?)?;
    Ok(out)
}

/// A number argument.
fn number(args: &Args, key: &str) -> AppResult<Option<f64>> {
    match args.value(key) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .ok_or_else(|| invalid(format!("„{key}“ muss eine Zahl sein."))),
    }
}

/// Claude proposes a task's goal (ZUN-74): stored with confidence and
/// reason; set only into an empty field and from the threshold on.
async fn suggest_goal(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let raw_goal = args
        .non_empty_str("goal_id")?
        .ok_or_else(|| invalid("Parameter „goal_id“ fehlt."))?;
    let choice = GoalChoice::parse(raw_goal).ok_or_else(|| {
        invalid("„goal_id“ muss eine ID aus list_goals, „none“ oder „unclear“ sein.")
    })?;
    let confidence = match (choice, number(args, "confidence")?) {
        (GoalChoice::Unclear, None) => None,
        (_, c) => Some(proposals::confidence(c, "confidence")?),
    };
    let reason = proposals::reason(args.str("reason")?)?;
    let agent = agent_name(args)?.ok_or_else(|| invalid("Parameter „agent“ fehlt."))?;
    let min = app.ki_thresholds().await?.goal_min_confidence;
    let (id, applied, warnings) = app
        .locked(move |locked| {
            let ((id, applied), warnings) = locked.commit_atomic(
                &source,
                move |state, batch| {
                    let id = target.resolve(state, false)?;
                    let task = state.task(id).expect("resolved task exists");
                    if task.status.is_closed() {
                        return Err(AppError::BadRequest {
                            code: "invalid_value",
                            message: closed_message(&task).replace(
                                "lässt sich nicht einplanen",
                                "bekommt keinen Ziel-Vorschlag mehr",
                            ),
                        });
                    }
                    proposals::check_goal(state, choice)?;
                    let apply = proposals::applies_goal(state, id, choice, confidence, min);
                    if let Some(goal) = apply {
                        batch.set_task(id, ft::GOAL_ID, Value::String(goal.to_string()));
                    }
                    Ok((id, apply.is_some()))
                },
                None,
            )?;
            let row = proposals::row(
                KIND_GOAL,
                id,
                None,
                choice.value(),
                confidence,
                reason,
                agent,
                applied,
                now_ms(),
            );
            db::insert_proposals(locked.conn(), &[row])?;
            Ok((id, applied, warnings))
        })
        .await?;
    let proposal = app.last_goal_proposal(id).await?;
    let task = app.read(|s| TaskView::build(s, id, system_time_ms(), false));
    Ok(json!({
        "applied": applied,
        "min_confidence": min,
        "proposal": proposal,
        "task": task,
        "warnings": warnings,
    }))
}

async fn search_all(app: &App, args: &Args) -> AppResult<Value> {
    let query = args
        .non_empty_str("query")?
        .ok_or_else(|| invalid("Parameter „query“ fehlt."))?
        .to_owned();
    let limit = args.int("limit", 1, 200, 20)? as usize;
    let now = system_time_ms();
    let hits: Vec<Value> = app
        .read_blocking(move |state| {
            let blocks = state.blocks_index();
            search(state, &query, limit)
                .into_iter()
                .map(|hit| {
                    let mut v = json!({
                        "entity": hit.entity,
                        "id": hit.entity_id,
                        "title": hit.title,
                        "score": hit.score,
                    });
                    match hit.entity {
                        EntityKind::Task => {
                            if let Some(t) =
                                TaskView::build_with(state, &blocks, hit.entity_id, now, false)
                            {
                                v["status"] = json!(t.status);
                                v["type"] = json!(t.task_type);
                                v["location"] = json!(t.location);
                                v["parent_id"] = json!(t.parent_id);
                                v["due"] = json!(t.due);
                                v["clickup_id"] = json!(t.clickup_id);
                                v["ref"] = json!(t.reference);
                            }
                        }
                        EntityKind::Project => {
                            if let Some(p) = ProjectView::build(state, hit.entity_id) {
                                v["area_id"] = json!(p.area_id);
                                v["area_name"] = json!(p.area_name);
                                v["status"] = json!(p.status);
                                v["kind"] = json!(p.kind);
                                v["key"] = json!(p.key);
                            }
                        }
                        EntityKind::Area => {
                            if let Some(a) = AreaView::build(state, hit.entity_id) {
                                v["state"] = json!(a.state);
                            }
                        }
                        // Not searched (zunder_core::search).
                        EntityKind::Comment | EntityKind::Goal => {}
                    }
                    v
                })
                .collect()
        })
        .await?;
    Ok(json!({"hits": hits, "count": hits.len()}))
}

async fn list_structure(app: &App, args: &Args) -> AppResult<Value> {
    let include_archived = args.bool("include_archived")?.unwrap_or(false);
    app.read_blocking(move |state| {
        let mut inbox = 0usize;
        let mut loose = 0usize;
        let mut open: HashMap<Id, usize> = HashMap::new();
        for task in state.live_tasks().filter(|t| !t.status.is_closed()) {
            match state.effective_location(task.id).unwrap_or(task.location) {
                Location::Inbox => inbox += 1,
                Location::Loose => loose += 1,
                Location::Area { id } | Location::Project { id } => {
                    *open.entry(id).or_default() += 1
                }
            }
        }
        let mut areas: Vec<_> = state
            .live_areas()
            .filter(|a| include_archived || a.state == AreaState::Active)
            .collect();
        areas.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        let mut out = Vec::new();
        for area in areas {
            let mut projects: Vec<_> = state
                .live_projects()
                .filter(|p| p.area_id == area.id)
                .filter(|p| include_archived || p.status != ProjectStatus::Completed)
                .collect();
            projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
            let mut project_values = Vec::new();
            for project in projects {
                let mut v = to_json(&ProjectView::build(state, project.id))?;
                v["open_tasks"] = json!(open.get(&project.id).copied().unwrap_or(0));
                project_values.push(v);
            }
            let mut v = to_json(&AreaView::build(state, area.id))?;
            v["open_tasks"] = json!(open.get(&area.id).copied().unwrap_or(0));
            v["projects"] = Value::Array(project_values);
            out.push(v);
        }
        Ok(json!({"areas": out, "inbox_open": inbox, "loose_open": loose}))
    })
    .await?
}

/// Wochenbilanz of `week` (default: the current week in the server's
/// zone), counted like the web UI's Wochenspiegel ([`zunder_core::balance`]).
async fn week_balance(app: &App, args: &Args) -> AppResult<Value> {
    let week = match args.str("week")? {
        Some(s) => IsoWeek::parse(s)
            .ok_or_else(|| invalid("„week“ muss eine ISO-Woche JJJJ-Www sein, z. B. 2026-W44."))?,
        None => IsoWeek::of(
            local_day(system_time_ms())
                .ok_or_else(|| AppError::Internal(anyhow::anyhow!("no local calendar day")))?,
        ),
    };
    let balance = app
        .read_blocking(move |state| balance::week_balance(state, week, &ServerZone))
        .await?;
    to_json(&balance)
}

async fn task_history(app: &App, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let limit = args.int("limit", 1, 1000, 100)? as usize;
    let id = app.read(|s| target.resolve(s, true))?;
    let entries = app.task_history(id).await?;
    let total = entries.len();
    let entries: Vec<Value> = entries
        .into_iter()
        .skip(total.saturating_sub(limit))
        .map(|e| {
            json!({
                "seq": e.seq,
                "field": e.op.field,
                "value": e.op.value,
                "hlc": e.op.hlc,
                "source": e.source,
                "received_at": e.received_at,
            })
        })
        .collect();
    Ok(json!({
        "task_id": id,
        "entries": entries,
        "count": entries.len(),
        "truncated": total > entries.len(),
    }))
}

// ----- task changes ---------------------------------------------------------------

async fn create_task(app: &App, source: Source, user_id: Uuid, args: &Args) -> AppResult<Value> {
    let title = args.raw("title").cloned().unwrap_or(Value::Null);
    let location = args
        .value("location")
        .cloned()
        .unwrap_or_else(|| Location::Inbox.to_value());
    let parent = args.task_link("parent_id")?.flatten();
    let mut fields = present(args, TASK_FIELDS, false);
    let asks = enters_feedback(None, &fields);
    let unsure_review = !sure_of_review(args)? && status_given(&fields) == Some(TaskStatus::Review);
    let question = structured_question(args, &fields)?;
    with_default_summary(&mut fields, question.as_ref());
    let author = default_author(&source);
    if let Some(ack) = undated_ack_value(args)?.filter(|v| !v.is_null()) {
        fields.push((ft::UNDATED_ACK, ack));
    }
    if let Some(name) = waiting_on_value(args)?.filter(|v| !v.is_null()) {
        fields.push((ft::WAITING_ON, name));
    }
    let task_type = take(&mut fields, ft::TYPE).unwrap_or_else(|| TaskType::Aufgabe.into());
    let status = take(&mut fields, ft::STATUS).unwrap_or_else(|| TaskStatus::Open.into());
    let blockers = args.task_links(ft::BLOCKED_BY)?.flatten();
    let client_ref = client_ref_value(args)?;
    refuse_invalid_recurrence(&fields, None, parent.is_some())?;
    let owner = app.owner_id();
    let keyed = client_ref.is_some();
    // Under the write lock: the lookup of the key, the push and the key's row
    // in the push's transaction, so two calls with the same key cannot both
    // create a task.
    let ((id, existing), warnings) = app
        .locked(move |locked| {
            if let Some(key) = &client_ref {
                if let Some(id) = db::task_client_ref(locked.conn(), owner, key)? {
                    return Ok(((id, true), Vec::new()));
                }
            }
            // Outside a dev project the core refuses `feedback` and `review`
            // (`dev_only`); only a status it would take is checked here.
            if (asks || unsure_review)
                && locked.read(|s| target_is_dev(s, &location, parent.as_ref()))
            {
                if unsure_review {
                    return Err(review_unsure());
                }
                require_ask_summary(&fields)?;
            }
            let id = zunder_core::ids::new_id();
            let binding = match &question {
                Some(q) => q.attachment_binding(locked.conn(), user_id)?,
                None => None,
            };
            let record = |conn: &Connection| {
                if let Some(key) = &client_ref {
                    db::insert_task_client_ref(conn, owner, key, id, now_ms())?;
                }
                if let Some(bind) = &binding {
                    bind(conn)?;
                }
                Ok(())
            };
            let extra: Option<db::ExtraWrite<'_>> = (keyed || binding.is_some()).then_some(&record);
            locked.commit_atomic(
                &source,
                move |state, batch| {
                    if let Some(blockers) = blockers {
                        batch.set_task(id, ft::BLOCKED_BY, blocked_by_value(state, &blockers)?);
                    }
                    batch.set_task(id, ft::TITLE, title);
                    batch.set_task(id, ft::TYPE, task_type);
                    batch.set_task(id, ft::STATUS, status);
                    batch.set_task(id, ft::LOCATION, location);
                    if let Some(parent) = parent {
                        batch.set_task(id, ft::PARENT_ID, parent_value(state, &parent)?);
                    }
                    for (field, value) in fields {
                        batch.set_task(id, field, value);
                    }
                    if let Some(question) = question {
                        write_question(batch, id, question, author);
                    }
                    Ok((id, false))
                },
                extra,
            )
        })
        .await?;
    let mut result = task_result(app, id, &warnings)?;
    if keyed {
        let deleted = app.read(|s| s.task(id).is_some_and(|t| t.deleted));
        result["existing"] = Value::Bool(existing);
        result["deleted"] = Value::Bool(deleted);
    }
    // A retry whose first answer got lost gets a fresh token as long as the
    // task still waits for the owner.
    let waits = if existing {
        app.read(|s| {
            s.task(id)
                .is_some_and(|t| !t.deleted && t.status == TaskStatus::Feedback)
        })
    } else {
        asks
    };
    if waits {
        result["answer_wait"] = to_json(&app.issue_answer_token(user_id, id).await?)?;
    }
    Ok(result)
}

/// Whether a new task would land in a live dev project: the location of its
/// parent's root for a subtask, its own location otherwise. `false` when the
/// location or parent does not resolve (the core refuses those).
fn target_is_dev(state: &State, location: &Value, parent: Option<&TaskRef>) -> bool {
    let target = match parent {
        Some(parent) => parent
            .resolve(state, false)
            .ok()
            .and_then(|id| state.effective_location(id)),
        None => serde_json::from_value::<Location>(location.clone()).ok(),
    };
    target.is_some_and(|l| state.is_dev_location(l))
}

/// Whether an existing task lies in a live dev project.
fn in_dev_project(state: &State, id: Id) -> bool {
    state
        .effective_location(id)
        .is_some_and(|l| state.is_dev_location(l))
}

/// `client_ref` of create_task: 1–128 characters from `A–Z`, `a–z`, `0–9`
/// and `_ . : -`; `null` counts as absent.
fn client_ref_value(args: &Args) -> AppResult<Option<String>> {
    let Some(key) = args.str(CLIENT_REF)? else {
        return Ok(None);
    };
    let len = key.chars().count();
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-');
    if len == 0 || len > MAX_CLIENT_REF_CHARS || !key.chars().all(allowed) {
        return Err(invalid(format!(
            "„{CLIENT_REF}“ muss 1 bis {MAX_CLIENT_REF_CHARS} Zeichen aus A–Z, a–z, 0–9, _, ., : und - haben."
        )));
    }
    Ok(Some(key.to_owned()))
}

/// The value written to `parent_id`: a UUID as given (the core checks the
/// reference), a ClickUp ID resolved to its task.
fn parent_value(state: &State, parent: &TaskRef) -> AppResult<Value> {
    let id = match parent {
        TaskRef::Id(id) => *id,
        TaskRef::Key(_) | TaskRef::ClickUp(_) => parent.resolve(state, false)?,
    };
    Ok(Value::String(id.to_string()))
}

/// The value written to `blocked_by`: IDs as given (the core checks them),
/// references and ClickUp IDs resolved to their tasks; repeats dropped.
fn blocked_by_value(state: &State, blockers: &[TaskRef]) -> AppResult<Value> {
    let mut ids: Vec<Id> = Vec::with_capacity(blockers.len());
    for blocker in blockers {
        let id = match blocker {
            TaskRef::Id(id) => *id,
            TaskRef::Key(_) | TaskRef::ClickUp(_) => blocker.resolve(state, false)?,
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(json!(ids.iter().map(Id::to_string).collect::<Vec<_>>()))
}

/// The value written to `undated_ack`: `true` marks the task as undated on
/// purpose now (a renewed mark restarts its age), `false`/`null` removes the
/// mark. `None` when the parameter is absent.
fn undated_ack_value(args: &Args) -> AppResult<Option<Value>> {
    match args.raw(ft::UNDATED_ACK) {
        None => Ok(None),
        Some(Value::Null | Value::Bool(false)) => Ok(Some(Value::Null)),
        Some(Value::Bool(true)) => Ok(Some(Value::String(format_ms(system_time_ms() as i64)))),
        Some(_) => Err(invalid(format!(
            "„{}“ muss true, false oder null sein.",
            ft::UNDATED_ACK
        ))),
    }
}

/// The value written to `waiting_on`: the trimmed name, `null` for `null` or
/// a blank text (the core checks the length). `None` when the parameter is
/// absent.
fn waiting_on_value(args: &Args) -> AppResult<Option<Value>> {
    match args.raw(ft::WAITING_ON) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(Value::Null)),
        Some(Value::String(name)) if name.trim().is_empty() => Ok(Some(Value::Null)),
        Some(Value::String(name)) => Ok(Some(Value::String(name.trim().to_owned()))),
        Some(_) => Err(invalid(format!(
            "„{}“ muss ein Text oder null sein.",
            ft::WAITING_ON
        ))),
    }
}

fn take(fields: &mut Vec<(&'static str, Value)>, key: &str) -> Option<Value> {
    let pos = fields.iter().position(|(k, _)| *k == key)?;
    Some(fields.remove(pos).1)
}

async fn update_task(app: &App, source: Source, user_id: Uuid, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let mut fields = present(args, &[ft::TITLE], true);
    fields.extend(present(args, TASK_FIELDS, true));
    if let Some(ack) = undated_ack_value(args)? {
        fields.push((ft::UNDATED_ACK, ack));
    }
    if let Some(name) = waiting_on_value(args)? {
        fields.push((ft::WAITING_ON, name));
    }
    if let Some(count) = args.raw(ft::DEFERRALS) {
        // 0 is stored as "never put off" (unset); the core checks the rest.
        let value = match count.as_u64() {
            Some(0) => Value::Null,
            _ => count.clone(),
        };
        fields.push((ft::DEFERRALS, value));
    }
    let blockers = args.task_links(ft::BLOCKED_BY)?;
    let patches = text_patches(args, &fields)?;
    let force = args.bool("force")?.unwrap_or(false);
    let sure_of_review = sure_of_review(args)?;
    let question = structured_question(args, &fields)?;
    with_default_summary(&mut fields, question.as_ref());
    let author = default_author(&source);
    if fields.is_empty() && blockers.is_none() && patches.is_empty() {
        return Err(invalid("Keine Änderung angegeben."));
    }
    let closes = status_given(&fields).is_some_and(TaskStatus::is_closed);
    let ((id, next_task, asks), warnings) = app
        .locked(move |locked| {
            let binding = match &question {
                Some(q) => q.attachment_binding(locked.conn(), user_id)?,
                None => None,
            };
            let bind = |conn: &Connection| match &binding {
                Some(bind) => bind(conn),
                None => Ok(()),
            };
            let extra: Option<db::ExtraWrite<'_>> = binding.is_some().then_some(&bind);
            let ((id, watched, asks), warnings) = locked.commit_atomic(
                &source,
                move |state, batch| {
                    let id = target.resolve(state, false)?;
                    let task = state.task(id).expect("resolved task exists");
                    if !force {
                        refuse_close_with_open_subtasks(state, &task, &fields)?;
                    }
                    refuse_feedback_without_summary(Some(&task), &fields)?;
                    // Outside a dev project the core refuses `review` (`dev_only`).
                    if !sure_of_review
                        && status_given(&fields) == Some(TaskStatus::Review)
                        && task.status != TaskStatus::Review
                        && in_dev_project(state, id)
                    {
                        return Err(review_unsure());
                    }
                    // Also when it already waits: the agent lost its token
                    // and gets a fresh one.
                    let asks = status_given(&fields) == Some(TaskStatus::Feedback);
                    refuse_invalid_recurrence(&fields, Some(&task), task.parent_id.is_some())?;
                    // Instances that existed before, to tell the one this
                    // call makes the server create (contract 3.1).
                    let watched = (closes
                        && (task.recurrence.is_some() || recurrence_given(&fields)))
                    .then(|| successors(state, id));
                    for (field, ops) in &patches {
                        let current = if *field == ft::PLAN {
                            &task.plan
                        } else {
                            &task.description
                        };
                        let text = apply_patch(field, current.as_deref().unwrap_or(""), ops)?;
                        let value = if text.is_empty() {
                            Value::Null
                        } else {
                            Value::String(text)
                        };
                        fields.push((field, value));
                    }
                    match blockers {
                        None => {}
                        Some(None) => fields.push((ft::BLOCKED_BY, Value::Null)),
                        Some(Some(blockers)) => {
                            fields.push((ft::BLOCKED_BY, blocked_by_value(state, &blockers)?))
                        }
                    }
                    for (field, value) in fields {
                        if changes(state, EntityKind::Task, id, field, &value) {
                            batch.set_task(id, field, value);
                        }
                    }
                    if let Some(question) = question {
                        write_question(batch, id, question, author);
                    }
                    Ok((id, watched, asks))
                },
                extra,
            )?;
            // The follow-up rules ran within the commit, under the same lock.
            let now = system_time_ms();
            let next_task = watched.and_then(|before| {
                locked.read(|state| {
                    successors(state, id)
                        .into_iter()
                        .find(|n| !before.contains(n))
                        .and_then(|n| TaskView::build(state, n, now, false))
                })
            });
            Ok(((id, next_task, asks), warnings))
        })
        .await?;
    let mut result = task_result(app, id, &warnings)?;
    result["next_task"] = to_json(&next_task)?;
    // A question (new or asked again): the agent gets what it needs to wait
    // for the answer.
    if asks {
        result["answer_wait"] = to_json(&app.issue_answer_token(user_id, id).await?)?;
    }
    Ok(result)
}

/// One step of `description_patch`/`plan_patch` (ZUN-69).
#[derive(Debug, PartialEq)]
enum PatchOp {
    Replace { old: String, new: String },
    Append(String),
}

/// `description_patch` and `plan_patch` of update_task, each with the field it
/// writes. Refused next to the whole field in the same call.
fn text_patches(
    args: &Args,
    fields: &[(&'static str, Value)],
) -> AppResult<Vec<(&'static str, Vec<PatchOp>)>> {
    let mut patches = Vec::new();
    for (key, field) in [
        ("description_patch", ft::DESCRIPTION),
        ("plan_patch", ft::PLAN),
    ] {
        if args.value(key).is_none() {
            continue;
        }
        if fields.iter().any(|(k, _)| *k == field) {
            return Err(invalid(format!(
                "„{key}“ und „{field}“ gehen nicht im selben Aufruf."
            )));
        }
        let items = args.objects(key)?;
        if items.is_empty() {
            return Err(invalid(format!("„{key}“ darf nicht leer sein.")));
        }
        let ops = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let n = i + 1;
                let text = |k: &str| -> AppResult<String> {
                    item.str(k)?
                        .map(str::to_owned)
                        .ok_or_else(|| invalid(format!("Schritt {n} von „{key}“ braucht „{k}“.")))
                };
                match item.str("op")? {
                    Some("replace") => {
                        item.check(["op", "old", "new"], ["op", "old", "new"])?;
                        let old = text("old")?;
                        if old.is_empty() {
                            return Err(invalid(format!(
                                "„old“ in Schritt {n} von „{key}“ darf nicht leer sein."
                            )));
                        }
                        Ok(PatchOp::Replace {
                            old,
                            new: text("new")?,
                        })
                    }
                    Some("append") => {
                        item.check(["op", "text"], ["op", "text"])?;
                        Ok(PatchOp::Append(text("text")?))
                    }
                    _ => Err(invalid(format!(
                        "Schritt {n} von „{key}“: „op“ muss replace oder append sein."
                    ))),
                }
            })
            .collect::<AppResult<Vec<_>>>()?;
        patches.push((field, ops));
    }
    Ok(patches)
}

/// Applies the steps in order to the current text; a missed anchor fails the
/// whole call. `append` starts a new paragraph unless the text is empty.
fn apply_patch(field: &str, current: &str, ops: &[PatchOp]) -> AppResult<String> {
    let mut text = current.to_owned();
    for (i, op) in ops.iter().enumerate() {
        match op {
            PatchOp::Replace { old, new } => {
                let count = text.matches(old.as_str()).count();
                if count != 1 {
                    return Err(AppError::BadRequest {
                        code: "patch_miss",
                        message: format!(
                            "Schritt {} für „{field}“: „old“ kommt {count}-mal vor statt genau \
                             einmal, es wurde nichts geändert. Lies die Aufgabe neu und \
                             verankere auf Text, der wirklich da ist.",
                            i + 1
                        ),
                    });
                }
                text = text.replacen(old.as_str(), new, 1);
            }
            PatchOp::Append(more) => {
                text = if text.trim().is_empty() {
                    more.clone()
                } else {
                    format!("{}\n\n{more}", text.trim_end())
                };
            }
        }
    }
    Ok(text)
}

/// Where `defer_task` puts the task (`until`, default tomorrow).
fn defer_target(args: &Args) -> AppResult<DeferTarget> {
    match args.str("until")? {
        None | Some("tomorrow") => Ok(DeferTarget::Tomorrow),
        Some("next_week") => Ok(DeferTarget::NextWeek),
        Some(s) => match Due::parse(s) {
            Some(Due::Date(day)) => Ok(DeferTarget::Day(day)),
            _ => Err(invalid(
                "„until“ muss tomorrow, next_week oder ein Tag JJJJ-MM-TT sein.",
            )),
        },
    }
}

fn german_day(day: Date) -> String {
    format!(
        "{:02}.{:02}.{}",
        day.day(),
        u8::from(day.month()),
        day.year()
    )
}

/// "Heute nicht": puts a task off and counts (see [`zunder_core::defer`]).
async fn defer_task(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let until = defer_target(args)?;
    let force = args.bool("force")?.unwrap_or(false);
    let today = local_day(system_time_ms())
        .ok_or_else(|| AppError::Internal(anyhow::anyhow!("no local calendar day")))?;
    let day = until
        .day(today)
        .ok_or_else(|| invalid("„until“ muss ein Tag nach heute sein."))?;
    let (id, warnings) = app
        .mutate_atomic(source, move |state, batch| {
            let id = target.resolve(state, false)?;
            let task = state.task(id).expect("resolved task exists");
            if task.status.is_closed() {
                return Err(AppError::BadRequest {
                    code: "invalid_value",
                    message: "Eine erledigte oder verworfene Aufgabe lässt sich nicht verschieben."
                        .to_owned(),
                });
            }
            if !force && defer::needs_decision(&task) {
                return Err(AppError::BadRequest {
                    code: "decision_due",
                    message: format!(
                        "Schon {}-mal verschoben: Der nächste Aufschub ist eine Entscheidung, \
                         kein Klick. Es wurde nichts geändert. Den Nutzer fragen: streichen \
                         (update_task status dropped), neu schneiden (Titel oder Beschreibung \
                         schärfen oder decompose_task, dann deferrals 0) oder ruhen lassen \
                         (update_task due null, undated_ack true, deferrals 0). Nur auf \
                         ausdrücklichen Wunsch mit force: true trotzdem verschieben.",
                        task.deferrals
                    ),
                });
            }
            let Some(plan) = defer::plan(&task, day) else {
                return Err(AppError::BadRequest {
                    code: "invalid_value",
                    message: format!(
                        "Nichts zu verschieben: Fälligkeit, Erinnerung und Tagesplan liegen \
                         schon am {} oder später.",
                        german_day(day)
                    ),
                });
            };
            if let Some(due) = plan.due {
                batch.set_task(id, ft::DUE, due);
                if task.undated_ack.is_some() {
                    batch.clear(EntityKind::Task, id, ft::UNDATED_ACK);
                }
            }
            if let Some(remind_at) = plan.remind_at {
                batch.set_task(id, ft::REMIND_AT, format_rfc3339(remind_at));
            }
            if let Some(planned_on) = plan.planned_on {
                batch.set_task(id, ft::PLANNED_ON, format_date(planned_on));
            }
            batch.set_task(id, ft::DEFERRALS, plan.deferrals);
            Ok(id)
        })
        .await?;
    let mut result = task_result(app, id, &warnings)?;
    let deferrals = result["task"]["deferrals"].as_u64().unwrap_or(0);
    // Tells the agent before the next call that it will need a decision.
    result["decision_due_next"] = json!(deferrals >= u64::from(FREE_DEFERRALS));
    Ok(result)
}

/// The status a call sets, if any.
fn status_given(fields: &[(&'static str, Value)]) -> Option<TaskStatus> {
    fields
        .iter()
        .find(|(k, _)| *k == ft::STATUS)
        .and_then(|(_, v)| serde_json::from_value::<TaskStatus>(v.clone()).ok())
}

/// Whether a call sets a recurrence (not `null`).
fn recurrence_given(fields: &[(&'static str, Value)]) -> bool {
    fields
        .iter()
        .any(|(k, v)| *k == ft::RECURRENCE && !v.is_null())
}

/// Live tasks naming `id` as the previous instance of their series.
fn successors(state: &State, id: Id) -> Vec<Id> {
    state
        .live_tasks()
        .filter(|t| t.recurrence_prev == Some(id))
        .map(|t| t.id)
        .collect()
}

/// Refuses a recurring task without a due date, and a recurrence set on a
/// subtask, with messages naming the tool parameters (the core refuses both
/// as well, contract 2.5). `current` is the task before the call (`None`
/// when creating). Shapes are left to the core, whose message names the
/// violated rule.
fn refuse_invalid_recurrence(
    fields: &[(&'static str, Value)],
    current: Option<&zunder_core::Task>,
    subtask: bool,
) -> AppResult<()> {
    let given = fields
        .iter()
        .find(|(k, _)| *k == ft::RECURRENCE)
        .map(|(_, v)| v);
    let recurring = match given {
        Some(v) => !v.is_null() && Recurrence::parse(v).is_ok(),
        None => current.is_some_and(|t| t.recurrence.is_some()),
    };
    if !recurring {
        return Ok(());
    }
    let due = fields.iter().find(|(k, _)| *k == ft::DUE).map(|(_, v)| v);
    let has_due = match due {
        Some(v) => !v.is_null(),
        None => current.is_some_and(|t| t.due.is_some()),
    };
    let message = if !has_due && given.is_some() && current.is_some() && due.is_some() {
        "Ohne Fälligkeit endet die Serie: Um due zu entfernen, recurrence: null mitsenden; \
         um den Rhythmus zu behalten, due behalten (weglassen oder ein Datum setzen)."
    } else if !has_due && given.is_some() {
        "Ein Rhythmus (recurrence) braucht eine Fälligkeit: due im selben Aufruf mitgeben \
         oder vorher setzen. Ab ihr rechnet der Server die nächste Instanz."
    } else if !has_due {
        "Die Aufgabe ist wiederkehrend und braucht deshalb eine Fälligkeit. Um due zu \
         entfernen, im selben Aufruf recurrence: null setzen (beendet die Serie)."
    } else if subtask && given.is_some() {
        "Eine Unteraufgabe kann nicht wiederkehren, nur eine Aufgabe ohne parent_id. \
         Erst mit move_task (parent_id: null) lösen oder den Rhythmus an die Wurzelaufgabe setzen."
    } else {
        return Ok(());
    };
    Err(AppError::BadRequest {
        code: "invalid_value",
        message: message.to_owned(),
    })
}

/// Creates an attachment for a structured question (screenshot or mockup):
/// inline from `html`/`data_base64`, otherwise with an upload command.
async fn upload_attachment(app: &App, user_id: Uuid, args: &Args) -> AppResult<Value> {
    use crate::ask_attachments::{AttachmentKind, MAX_INLINE_IMAGE_BYTES};
    let kind = args
        .str("kind")?
        .and_then(AttachmentKind::parse)
        .ok_or_else(|| invalid("„kind“ muss image oder mockup sein."))?;
    let html = args.str("html")?;
    let data = args.str("data_base64")?;
    let content = match (kind, html, data) {
        (_, Some(_), Some(_)) => {
            return Err(invalid(
                "Entweder html oder data_base64 angeben, nicht beides.",
            ))
        }
        (AttachmentKind::Mockup, Some(html), None) => Some(html.as_bytes().to_vec()),
        (AttachmentKind::Image, Some(_), None) => {
            return Err(invalid("html geht nur mit kind: mockup."))
        }
        (AttachmentKind::Image, None, Some(data)) => {
            use base64::Engine as _;
            let data = data.trim();
            // A data: URL is fine too.
            let data = match data.split_once(";base64,") {
                Some((head, rest)) if head.starts_with("data:") => rest,
                _ => data,
            };
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data.split_whitespace().collect::<String>())
                .map_err(|_| invalid("„data_base64“ ist kein gültiges Base64."))?;
            if bytes.len() > MAX_INLINE_IMAGE_BYTES {
                return Err(invalid(format!(
                    "Inline höchstens {} MB; größere Bilder ohne data_base64 anlegen und mit \
                     upload.command hochladen.",
                    MAX_INLINE_IMAGE_BYTES / (1024 * 1024)
                )));
            }
            Some(bytes)
        }
        (AttachmentKind::Mockup, None, Some(_)) => {
            return Err(invalid(
                "data_base64 geht nur mit kind: image; ein Mockup kommt als html.",
            ))
        }
        (_, None, None) => None,
    };
    to_json(&app.create_ask_attachment(user_id, kind, content).await?)
}

/// Whether a call makes the task wait for the owner: `status` is set to
/// `feedback` and the task was not in `feedback` before (`None` is a new task).
fn enters_feedback(task: Option<&zunder_core::Task>, fields: &[(&'static str, Value)]) -> bool {
    status_given(fields) == Some(TaskStatus::Feedback)
        && task.is_none_or(|t| t.status != TaskStatus::Feedback)
}

/// Refuses handing a task to the owner without a one-line summary of the
/// question; the full question stays the comment.
fn refuse_feedback_without_summary(
    task: Option<&zunder_core::Task>,
    fields: &[(&'static str, Value)],
) -> AppResult<()> {
    if !enters_feedback(task, fields) {
        return Ok(());
    }
    require_ask_summary(fields)
}

/// Whether the agent says it is sure (`review_confidence: high`) that a task
/// is ready for review. Absent and `null` count as not sure.
fn sure_of_review(args: &Args) -> AppResult<bool> {
    match args.str(REVIEW_CONFIDENCE)? {
        None | Some("medium" | "low") => Ok(false),
        Some("high") => Ok(true),
        Some(other) => Err(invalid(format!(
            "„{REVIEW_CONFIDENCE}“ kennt „{other}“ nicht. Erlaubt: high, medium, low."
        ))),
    }
}

/// The refusal to move a task to `review` without `review_confidence: high`.
/// The server cannot measure how sure an agent is, so the agent has to say it.
fn review_unsure() -> AppError {
    AppError::BadRequest {
        code: "review_unsure",
        message: format!(
            "Nicht auf review gesetzt, es wurde nichts geändert. Review heißt: Der Auftrag ist \
             vollständig umgesetzt, die Prüfungen sind wirklich gelaufen und grün, und es gibt \
             keine offenen Fragen oder Zweifel. Trifft alles zu, update_task mit status: review \
             und {REVIEW_CONFIDENCE}: high aufrufen. Sonst bei in_progress weiterarbeiten oder, \
             wenn der Mensch etwas entscheiden muss, mit status: feedback fragen. Nicht high \
             angeben, nur um die Sperre zu umgehen."
        ),
    }
}

/// A structured question of create_task/update_task: the comment field
/// `ask` with the readable body and the default summary.
struct Question {
    /// ID of the question comment, fixed beforehand so the push can bind
    /// the attachments to it.
    comment_id: Id,
    ask: Value,
    body: String,
    summary: String,
    /// IDs of the attachments the question references.
    attachments: Vec<String>,
}

impl Question {
    /// Checks the attachments under the write lock and returns the write
    /// that binds them to the question comment in the push's transaction.
    fn attachment_binding(
        &self,
        conn: &Connection,
        owner: Uuid,
    ) -> AppResult<Option<impl Fn(&Connection) -> anyhow::Result<()> + 'static>> {
        if self.attachments.is_empty() {
            return Ok(None);
        }
        crate::ask_attachments::check_references(conn, owner, &self.attachments)?;
        let ids = self.attachments.clone();
        let comment = self.comment_id.to_string();
        Ok(Some(move |conn: &Connection| {
            db::bind_ask_attachments(conn, owner, &ids, &comment)?;
            Ok(())
        }))
    }
}

/// Keys of the `approval` parameter (merged into `ask`).
const APPROVAL_KEYS: &[&str] = &["document", "decisions", "notes"];

/// The structured question of a call (`questions`, `approval`, `context`;
/// `null` counts as absent), checked against the sync contract. Only with
/// `status: feedback` in the same call: a new question, or a new one for a
/// task that already waits.
fn structured_question(
    args: &Args,
    fields: &[(&'static str, Value)],
) -> AppResult<Option<Question>> {
    let questions = args.value("questions");
    let approval = args.value("approval");
    let context = args.value("context");
    if questions.is_none() && approval.is_none() && context.is_none() {
        return Ok(None);
    }
    if status_given(fields) != Some(TaskStatus::Feedback) {
        return Err(invalid(
            "questions, approval und context gehen nur zusammen mit status: feedback (die \
             Rückfrage stellen). Es wurde nichts geändert.",
        ));
    }
    if questions.is_none() && approval.is_none() {
        return Err(invalid(
            "„context“ begründet eine strukturierte Rückfrage und braucht questions oder \
             approval. Es wurde nichts geändert.",
        ));
    }
    let mut ask = Map::new();
    let kind = if approval.is_some() {
        "approval"
    } else {
        "questions"
    };
    ask.insert("kind".into(), kind.into());
    if let Some(context) = context {
        ask.insert("context".into(), context.clone());
    }
    if let Some(questions) = questions {
        ask.insert("questions".into(), questions.clone());
    }
    if let Some(approval) = approval {
        let Value::Object(approval) = approval else {
            return Err(invalid(
                "„approval“ muss ein Objekt {document, decisions?, notes?} sein.",
            ));
        };
        if let Some(key) = approval
            .keys()
            .find(|k| !APPROVAL_KEYS.contains(&k.as_str()))
        {
            return Err(invalid(format!(
                "Unbekannter Schlüssel „{key}“ in „approval“. Erlaubt: {}; Fragen gehören in \
                 questions, die Begründung in context.",
                APPROVAL_KEYS.join(", ")
            )));
        }
        ask.extend(approval.clone());
    }
    let ask = Value::Object(ask);
    validate_ask(&ask).map_err(|message| AppError::BadRequest {
        code: "invalid_value",
        message,
    })?;
    let typed: Ask =
        serde_json::from_value(ask.clone()).map_err(|e| AppError::Internal(e.into()))?;
    Ok(Some(Question {
        comment_id: zunder_core::ids::new_id(),
        body: ask_markdown(&typed),
        summary: default_summary(&typed),
        attachments: attachment_ids(&typed)
            .into_iter()
            .map(str::to_owned)
            .collect(),
        ask,
    }))
}

/// With a structured question, a missing (or `null`) `ask_summary` becomes
/// the default summary; one the agent gives wins.
fn with_default_summary(fields: &mut Vec<(&'static str, Value)>, question: Option<&Question>) {
    let Some(question) = question else {
        return;
    };
    if fields
        .iter()
        .any(|(k, v)| *k == ft::ASK_SUMMARY && !v.is_null())
    {
        return;
    }
    take(fields, ft::ASK_SUMMARY);
    fields.push((ft::ASK_SUMMARY, Value::String(question.summary.clone())));
}

/// Writes the question comment in the same push as the status change.
fn write_question(batch: &mut OpBatch<'_>, task: Id, question: Question, author: Option<String>) {
    let id = question.comment_id;
    batch.set_comment(id, fc::TASK_ID, task.to_string());
    batch.set_comment(id, fc::BODY, question.body);
    if let Some(author) = author {
        batch.set_comment(id, fc::AUTHOR, author);
    }
    batch.set_comment(id, fc::ASK, question.ask);
}

/// The `ask_summary_missing` refusal unless the call sets a summary.
fn require_ask_summary(fields: &[(&'static str, Value)]) -> AppResult<()> {
    let given = fields
        .iter()
        .any(|(k, v)| *k == ft::ASK_SUMMARY && !v.is_null());
    if given {
        return Ok(());
    }
    Err(AppError::BadRequest {
        code: "ask_summary_missing",
        message: "Rückfrage braucht eine Kurzfassung (ask_summary, eine Zeile, höchstens 120 \
                  Zeichen). Die vollständige Frage vorher als Kommentar stellen (add_comment) \
                  oder strukturiert mit questions bzw. approval im selben Aufruf (dann ist die \
                  Kurzfassung optional). Es wurde nichts geändert."
            .to_owned(),
    })
}

/// Most open subtasks named in the `open_subtasks` refusal.
const MAX_LISTED_SUBTASKS: usize = 10;

/// Refuses closing a task (`done` or `dropped`) that still has open direct
/// subtasks; the caller has to repeat the call with `force: true`.
fn refuse_close_with_open_subtasks(
    state: &State,
    task: &zunder_core::Task,
    fields: &[(&'static str, Value)],
) -> AppResult<()> {
    let Some(status) = status_given(fields) else {
        return Ok(());
    };
    if !status.is_closed() || task.status == status {
        return Ok(());
    }
    let open: Vec<zunder_core::Task> = state
        .children(task.id)
        .into_iter()
        .filter_map(|c| state.task(c))
        .filter(|t| !t.status.is_closed())
        .collect();
    if open.is_empty() {
        return Ok(());
    }
    let mut names: Vec<String> = open
        .iter()
        .take(MAX_LISTED_SUBTASKS)
        .map(|t| match &t.reference {
            Some(r) => format!("{r} „{}“", t.title),
            None => format!("„{}“ ({})", t.title, t.id),
        })
        .collect();
    if open.len() > MAX_LISTED_SUBTASKS {
        names.push(format!("und {} weitere", open.len() - MAX_LISTED_SUBTASKS));
    }
    let count = if open.len() == 1 {
        "1 offene Unteraufgabe".to_owned()
    } else {
        format!("{} offene Unteraufgaben", open.len())
    };
    Err(AppError::BadRequest {
        code: "open_subtasks",
        message: format!(
            "Warnung: Nicht geschlossen, die Aufgabe hat noch {count}: {}. Es wurde nichts \
             geändert. Erst die Unteraufgaben erledigen oder verwerfen, oder update_task mit \
             force: true erneut aufrufen, um trotzdem zu schließen.",
            names.join(", ")
        ),
    })
}

async fn move_task(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let location = args.value("location").cloned();
    let parent = args.task_link("parent_id")?;
    if location.is_none() && parent.is_none() {
        return Err(invalid("location oder parent_id angeben."));
    }
    let (id, warnings) = app
        .mutate_atomic(source, move |state, batch| {
            let id = target.resolve(state, false)?;
            match parent {
                // Detach from the parent; keep the effective location
                // unless a new one is given.
                Some(None) => {
                    let location = match location {
                        Some(l) => l,
                        None => state.effective_location(id).unwrap_or_default().to_value(),
                    };
                    batch.set_task(id, ft::LOCATION, location);
                    batch.clear(EntityKind::Task, id, ft::PARENT_ID);
                }
                Some(Some(parent)) => {
                    let parent = parent_value(state, &parent)?;
                    if let Some(location) = location {
                        batch.set_task(id, ft::LOCATION, location);
                    }
                    batch.set_task(id, ft::PARENT_ID, parent);
                }
                None => {
                    let location = location.expect("checked above");
                    batch.set_task(id, ft::LOCATION, location);
                    if state.task(id).is_some_and(|t| t.parent_id.is_some()) {
                        batch.clear(EntityKind::Task, id, ft::PARENT_ID);
                    }
                }
            }
            Ok(id)
        })
        .await?;
    task_result(app, id, &warnings)
}

async fn claim_task(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let agent = agent_name(args)?.ok_or_else(|| invalid("Parameter „agent“ fehlt."))?;
    let ttl = args.int("ttl_minutes", 1, 10_080, 120)?;
    let session_url = args.non_empty_str(ft::SESSION_URL)?.map(str::to_owned);
    let now = system_time_ms();
    let expires = format_ms((now + ttl * 60_000) as i64);
    let (id, warnings) = app
        .mutate_atomic(source, move |state, batch| {
            let id = target.resolve(state, false)?;
            let task = state.task(id).expect("resolved task exists");
            if let Some(holder) = &task.claimed_by {
                if *holder != agent && claim_active(&task, now) {
                    let until = task
                        .claim_expires_at
                        .map(zunder_core::model::format_rfc3339)
                        .unwrap_or_default();
                    return Err(AppError::Conflict(format!(
                        "Die Aufgabe ist bis {until} von „{holder}“ reserviert."
                    )));
                }
            }
            batch.set_task(id, ft::CLAIMED_BY, agent);
            batch.set_task(id, ft::CLAIM_EXPIRES_AT, expires);
            if let Some(url) = session_url {
                batch.set_task(id, ft::SESSION_URL, url);
            }
            Ok(id)
        })
        .await?;
    task_result(app, id, &warnings)
}

fn agent_name(args: &Args) -> AppResult<Option<String>> {
    agent_like(args, "agent")
}

/// A trimmed agent name of at most [`MAX_AGENT_CHARS`] characters.
fn agent_like(args: &Args, key: &str) -> AppResult<Option<String>> {
    match args.non_empty_str(key)? {
        None => Ok(None),
        Some(a) if a.chars().count() > MAX_AGENT_CHARS => Err(invalid(format!(
            "„{key}“ darf höchstens {MAX_AGENT_CHARS} Zeichen lang sein."
        ))),
        Some(a) => Ok(Some(a.trim().to_owned())),
    }
}

async fn release_task(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let agent = agent_name(args)?;
    let force = args.bool("force")?.unwrap_or(false);
    if agent.is_none() && !force {
        return Err(invalid(
            "Parameter „agent“ fehlt (oder force: true angeben).",
        ));
    }
    let now = system_time_ms();
    let ((id, released), warnings) = app
        .mutate_atomic(source, move |state, batch| {
            let id = target.resolve(state, false)?;
            let task = state.task(id).expect("resolved task exists");
            if task.claimed_by.is_none() && task.claim_expires_at.is_none() {
                return Ok((id, false));
            }
            if let Some(holder) = &task.claimed_by {
                let own = agent.as_deref() == Some(holder.as_str());
                if !own && !force && claim_active(&task, now) {
                    return Err(AppError::Conflict(format!(
                        "Die Aufgabe ist von „{holder}“ reserviert; nur dieser Agent (oder force) kann sie freigeben."
                    )));
                }
            }
            batch.clear(EntityKind::Task, id, ft::CLAIMED_BY);
            batch.clear(EntityKind::Task, id, ft::CLAIM_EXPIRES_AT);
            Ok((id, true))
        })
        .await?;
    let mut result = task_result(app, id, &warnings)?;
    result["released"] = json!(released);
    Ok(result)
}

async fn decompose_task(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let items = args.objects("subtasks")?;
    if items.is_empty() || items.len() > MAX_SUBTASKS {
        return Err(invalid(format!(
            "„subtasks“ muss 1 bis {MAX_SUBTASKS} Einträge enthalten."
        )));
    }
    let mut subtasks = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        item.check(SUBTASK_FIELDS.iter().copied(), [ft::TITLE])
            .map_err(|e| invalid(format!("Unteraufgabe {}: {e}", i + 1)))?;
        subtasks.push(present(item, SUBTASK_FIELDS, false));
    }
    let ((parent, created), warnings) = app
        .mutate_atomic(source, move |state, batch| {
            let parent = target.resolve(state, false)?;
            // A brand-new subtask is not reviewed work; update_task moves it
            // to `review` once it is.
            if subtasks
                .iter()
                .any(|fields| status_given(fields) == Some(TaskStatus::Review))
                && in_dev_project(state, parent)
            {
                return Err(review_unsure());
            }
            let mut created = Vec::with_capacity(subtasks.len());
            for mut fields in subtasks {
                let id = zunder_core::ids::new_id();
                let title = take(&mut fields, ft::TITLE).unwrap_or(Value::Null);
                let task_type =
                    take(&mut fields, ft::TYPE).unwrap_or_else(|| TaskType::Aufgabe.into());
                let status =
                    take(&mut fields, ft::STATUS).unwrap_or_else(|| TaskStatus::Open.into());
                batch.set_task(id, ft::TITLE, title);
                batch.set_task(id, ft::TYPE, task_type);
                batch.set_task(id, ft::STATUS, status);
                batch.set_task(id, ft::LOCATION, Location::Inbox);
                batch.set_task(id, ft::PARENT_ID, parent.to_string());
                for (field, value) in fields {
                    batch.set_task(id, field, value);
                }
                created.push(id);
            }
            Ok((parent, created))
        })
        .await?;
    let view = app
        .read(|s| TaskView::build(s, parent, system_time_ms(), true))
        .ok_or_else(|| AppError::NotFound(format!("Aufgabe {parent} nicht gefunden.")))?;
    Ok(json!({"task": view, "created": created, "warnings": warnings}))
}

// ----- comments -------------------------------------------------------------------

async fn add_comment(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let body = args.raw("body").cloned().unwrap_or(Value::Null);
    let author = match agent_like(args, "author")? {
        Some(author) => Some(author),
        None => default_author(&source),
    };
    let (id, _) = app
        .mutate_atomic(source, move |state, batch| {
            let task = target.resolve(state, false)?;
            let id = zunder_core::ids::new_id();
            batch.set_comment(id, fc::TASK_ID, task.to_string());
            batch.set_comment(id, fc::BODY, body);
            if let Some(author) = author {
                batch.set_comment(id, fc::AUTHOR, author);
            }
            Ok(id)
        })
        .await?;
    let comment = app
        .read(|s| CommentView::build(s, id))
        .ok_or_else(|| AppError::NotFound(format!("Kommentar {id} nicht gefunden.")))?;
    Ok(json!({"comment": comment}))
}

/// The owner answers the newest structured question of a task from the task
/// card (ZUN-75). Only the card calls this tool (`_meta.ui.visibility:
/// ["app"]`). Like the web form, it writes one comment with `answers` and
/// the readable answer, without `author` (it is the owner's), and puts the
/// task back to `in_progress` in the same batch, so the waiting agent gets
/// the answer at once.
async fn answer_question(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let target = args.task_ref()?;
    let ask_comment_id = args
        .id("ask_comment_id")?
        .ok_or_else(|| invalid("Parameter „ask_comment_id“ fehlt."))?;
    let reply = reply_of(args)?;
    let (id, warnings) = app
        .mutate_atomic(source, move |state, batch| {
            let id = target.resolve(state, false)?;
            let task = state.task(id).expect("resolved task exists");
            if task.status != TaskStatus::Feedback {
                return Err(AppError::Conflict(
                    "Diese Rückfrage ist schon beantwortet oder zurückgezogen; die Aufgabe \
                     wartet nicht mehr auf eine Antwort."
                        .into(),
                ));
            }
            let comments = state.comments_of(id);
            let newest = comments.iter().rev().find(|c| c.ask.is_some());
            let Some(question) = newest.filter(|c| c.id == ask_comment_id) else {
                return Err(AppError::Conflict(
                    "Es gibt eine neuere Rückfrage an dieser Aufgabe; die Karte neu laden.".into(),
                ));
            };
            let key = ask_comment_id.to_string();
            let answered = comments.iter().any(|c| {
                c.answers
                    .as_ref()
                    .and_then(|a| a.get("ask_comment_id"))
                    .and_then(Value::as_str)
                    == Some(key.as_str())
            });
            if answered {
                return Err(AppError::Conflict(
                    "Diese Rückfrage ist schon beantwortet.".into(),
                ));
            }
            let ask: Ask = question
                .ask
                .clone()
                .and_then(|v| serde_json::from_value(v).ok())
                .ok_or_else(|| invalid("Die Rückfrage ist nicht lesbar; in Zunder beantworten."))?;
            let answers = crate::ask_reply::shape(&key, &ask, &reply).map_err(|message| {
                AppError::BadRequest {
                    code: "invalid_value",
                    message,
                }
            })?;
            let body = crate::ask_reply::markdown(&ask, &answers);
            let comment = zunder_core::ids::new_id();
            batch.set_comment(comment, fc::TASK_ID, id.to_string());
            batch.set_comment(comment, fc::BODY, body);
            batch.set_comment(comment, fc::ANSWERS, to_json(&answers)?);
            batch.set_task(id, ft::STATUS, TaskStatus::InProgress);
            Ok(id)
        })
        .await?;
    task_result(app, id, &warnings)
}

/// The card's answer from the arguments of `answer_question`.
fn reply_of(args: &Args) -> AppResult<crate::ask_reply::Reply> {
    fn parse<T: serde::de::DeserializeOwned + Default>(
        args: &Args,
        key: &str,
        form: &str,
    ) -> AppResult<T> {
        match args.value(key) {
            None => Ok(T::default()),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| invalid(format!("„{key}“ muss {form} sein."))),
        }
    }
    Ok(crate::ask_reply::Reply {
        answers: parse(
            args,
            "answers",
            "eine Liste [{\"selected\"?: [Text], \"other\"?: Text}] (je Frage eine)",
        )?,
        verdict: parse(args, "verdict", "„approved“ oder „changes“")?,
        decisions: parse(
            args,
            "decisions",
            "eine Liste [{\"ok\": true|false, \"note\"?: Text}] (je Entscheidung eine)",
        )?,
        note: args.str("note")?.map(str::to_owned),
    })
}

/// Author of a comment without `author`: the name of the token or the
/// OAuth client (`mcp:oauth:Claude` → `Claude`).
fn default_author(source: &Source) -> Option<String> {
    match source {
        Source::Mcp(name) | Source::Api(name) | Source::App(name) | Source::Intake(name) => {
            Some(name.strip_prefix("oauth:").unwrap_or(name).to_owned())
        }
        Source::Web | Source::Server => None,
    }
}

// ----- structure ----------------------------------------------------------------------

fn new_entity_id(state: &State, wanted: Option<Id>) -> AppResult<Id> {
    match wanted {
        Some(id) if state.kinds_of(id).next().is_some() => Err(AppError::Conflict(format!(
            "Die ID {id} ist bereits vergeben."
        ))),
        Some(id) => Ok(id),
        None => Ok(zunder_core::ids::new_id()),
    }
}

async fn create_area(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let wanted = args.id("id")?;
    let name = args.raw(fa::NAME).cloned().unwrap_or(Value::Null);
    let state_value = args
        .value(fa::STATE)
        .cloned()
        .unwrap_or_else(|| AreaState::Active.into());
    let vault_path = args.value(fa::VAULT_PATH).cloned();
    let (id, _) = app
        .mutate_atomic(source, move |state, batch| {
            let id = new_entity_id(state, wanted)?;
            batch.set_area(id, fa::NAME, name);
            batch.set_area(id, fa::STATE, state_value);
            if let Some(path) = vault_path {
                batch.set_area(id, fa::VAULT_PATH, path);
            }
            Ok(id)
        })
        .await?;
    let view = app.read(|s| AreaView::build(s, id));
    Ok(json!({"area": view}))
}

async fn update_area(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let id = args.required_id("area_id")?;
    let fields = present(args, &[fa::NAME, fa::STATE, fa::VAULT_PATH], true);
    if fields.is_empty() {
        return Err(invalid("Keine Änderung angegeben."));
    }
    app.mutate_atomic(source, move |state, batch| {
        live_area(state, id)?;
        for (field, value) in fields {
            if changes(state, EntityKind::Area, id, field, &value) {
                batch.set_area(id, field, value);
            }
        }
        Ok(())
    })
    .await?;
    let view = app.read(|s| AreaView::build(s, id));
    Ok(json!({"area": view}))
}

const PROJECT_FIELDS: &[&str] = &[
    fp::NAME,
    fp::AREA_ID,
    fp::STATUS,
    fp::KIND,
    fp::REPO,
    fp::DESCRIPTION,
    fp::VIEW,
    fp::KEY,
];

async fn create_project(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let wanted = args.id("id")?;
    let mut fields = present(args, PROJECT_FIELDS, false);
    let status = take(&mut fields, fp::STATUS).unwrap_or_else(|| ProjectStatus::Active.into());
    let kind =
        take(&mut fields, fp::KIND).unwrap_or_else(|| zunder_core::ProjectKind::Standard.into());
    let (id, _) = app
        .mutate_atomic(source, move |state, batch| {
            let id = new_entity_id(state, wanted)?;
            batch.set_project(id, fp::STATUS, status);
            batch.set_project(id, fp::KIND, kind);
            for (field, value) in fields {
                batch.set_project(id, field, value);
            }
            Ok(id)
        })
        .await?;
    let view = app.read(|s| ProjectView::build(s, id));
    Ok(json!({"project": view}))
}

async fn update_project(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let id = args.required_id("project_id")?;
    let fields = present(args, PROJECT_FIELDS, true);
    if fields.is_empty() {
        return Err(invalid("Keine Änderung angegeben."));
    }
    app.mutate_atomic(source, move |state, batch| {
        live_project(state, id)?;
        for (field, value) in fields {
            if changes(state, EntityKind::Project, id, field, &value) {
                batch.set_project(id, field, value);
            }
        }
        Ok(())
    })
    .await?;
    let view = app.read(|s| ProjectView::build(s, id));
    Ok(json!({"project": view}))
}

// ----- flames ---------------------------------------------------------------------------

fn resolve_live(app: &App, target: &TaskRef) -> AppResult<Id> {
    app.read(|s| target.resolve(s, false))
}

async fn start_flame(app: &App, args: &Args) -> AppResult<Value> {
    let id = resolve_live(app, &args.task_ref()?)?;
    to_json(&flame::start(app, id).await?)
}

/// Stops the flame of the given task, or without a task the one that is
/// running (the most recently started, should several run after a sync).
async fn stop_flame(app: &App, args: &Args) -> AppResult<Value> {
    let id = match args.optional_task_ref()? {
        Some(target) => resolve_live(app, &target)?,
        None => app
            .read_blocking(|s| {
                s.live_tasks()
                    .filter(flame_running)
                    .max_by_key(|t| (t.flame_started_at, t.id))
                    .map(|t| t.id)
            })
            .await?
            .ok_or_else(|| AppError::Conflict("Es läuft keine Flamme.".into()))?,
    };
    to_json(&flame::stop(app, id).await?)
}

// ----- goals, day plan, input, logbook -------------------------------------------------

/// Live goals by `rank` (missing last), then name, then ID.
fn sorted_goals(state: &State, include_closed: bool) -> Vec<zunder_core::Goal> {
    let mut goals: Vec<_> = state
        .live_goals()
        .filter(|g| include_closed || g.state == GoalState::Active)
        .collect();
    goals.sort_by(|a, b| {
        let by_rank = match (&a.rank, &b.rank) {
            (Some(x), Some(y)) => x.cmp(y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        by_rank
            .then_with(|| a.name.cmp(&b.name))
            .then(a.id.cmp(&b.id))
    });
    goals
}

async fn list_goals(app: &App, args: &Args) -> AppResult<Value> {
    let include_closed = args.bool("include_closed")?.unwrap_or(false);
    let goals: Vec<GoalView> = app.read(|state| {
        sorted_goals(state, include_closed)
            .into_iter()
            .map(GoalView::from)
            .collect()
    });
    Ok(json!({"goals": goals, "count": goals.len()}))
}

fn goal_view(app: &App, id: Id) -> AppResult<GoalView> {
    app.read(|s| s.goal(id))
        .map(GoalView::from)
        .ok_or_else(|| AppError::NotFound(format!("Ziel {id} nicht gefunden.")))
}

async fn create_goal(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let name = args.raw(fg::NAME).cloned().unwrap_or(Value::Null);
    let mut fields = present(args, GOAL_FIELDS, false);
    let (projects, warnings) = match timing_projects_arg(app, args).await? {
        Some((value, warnings)) => (Some(value), warnings),
        None => (None, Vec::new()),
    };
    let (id, _) = app
        .mutate_atomic(source, move |state, batch| {
            let id = zunder_core::ids::new_id();
            if let Some(value) = projects {
                check_projects_free(state, id, &value)?;
                fields.push((fg::TIMING_PROJECTS, value));
            }
            batch.set_goal(id, fg::NAME, name);
            batch.set_goal(id, fg::STATE, GoalState::Active.as_str());
            for (field, value) in fields {
                batch.set_goal(id, field, value);
            }
            Ok(id)
        })
        .await?;
    Ok(json!({"goal": goal_view(app, id)?, "warnings": warnings}))
}

async fn update_goal(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let id = args.required_id("goal_id")?;
    let mut fields = present(args, &[fg::NAME, fg::STATE], true);
    fields.extend(present(args, GOAL_FIELDS, true));
    let (projects, warnings) = match timing_projects_arg(app, args).await? {
        Some((value, warnings)) => (Some(value), warnings),
        None => (None, Vec::new()),
    };
    if fields.is_empty() && projects.is_none() {
        return Err(invalid("Keine Änderung angegeben."));
    }
    app.mutate_atomic(source, move |state, batch| {
        state
            .live_entity(EntityKind::Goal, id)
            .ok_or_else(|| AppError::NotFound(format!("Ziel {id} nicht gefunden.")))?;
        if let Some(value) = projects {
            check_projects_free(state, id, &value)?;
            fields.push((fg::TIMING_PROJECTS, value));
        } else if fields
            .iter()
            .any(|(f, v)| *f == fg::STATE && v.as_str() == Some(GoalState::Active.as_str()))
        {
            // Reopened with its stored projects: they must still be free.
            if let Some(goal) = state.goal(id) {
                check_projects_free(state, id, &json!(goal.timing_projects))?;
            }
        }
        for (field, value) in fields {
            if changes(state, EntityKind::Goal, id, field, &value) {
                batch.set_goal(id, field, value);
            }
        }
        Ok(())
    })
    .await?;
    Ok(json!({"goal": goal_view(app, id)?, "warnings": warnings}))
}

/// `timing_projects` of create_goal and update_goal (ZUN-66): `None` when
/// absent; otherwise the value to store (normalized self links, `null` for
/// none) and warnings. Refuses the flame project and, when Timing answers,
/// projects Timing does not know.
async fn timing_projects_arg(app: &App, args: &Args) -> AppResult<Option<(Value, Vec<String>)>> {
    const KEY: &str = fg::TIMING_PROJECTS;
    let Some(raw) = args.raw(KEY) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(Some((Value::Null, Vec::new())));
    }
    let items = raw
        .as_array()
        .ok_or_else(|| invalid(format!("„{KEY}“ muss eine Liste sein (oder null).")))?;
    let bridge = app.timing();
    let mut projects: Vec<String> = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .ok_or_else(|| invalid(format!("„{KEY}“ enthält nur Texte.")))?;
        let project = match &bridge {
            Some(bridge) => bridge.api.project_ref(text),
            // Unchecked anyway: accept both kinds
            None => project_path(text).or_else(|| zunder_core::model::worktime_project_path(text)),
        }
        .ok_or_else(|| {
            invalid(format!(
                "„{text}“ ist kein Projekt. Erwartet bei Timing einen Self-Link wie /projects/123, die API-URL \
                 oder die Nummer, bei r-worktime einen Pfad wie „Arbeit ▸ Kunde“."
            ))
        })?;
        if !projects.contains(&project) {
            projects.push(project);
        }
    }
    if projects.is_empty() {
        return Ok(Some((Value::Null, Vec::new())));
    }
    if projects.len() > zunder_core::model::MAX_TIMING_PROJECTS {
        return Err(invalid(format!(
            "Ein Ziel nennt höchstens {} Timing-Projekte.",
            zunder_core::model::MAX_TIMING_PROJECTS
        )));
    }
    let mut warnings = Vec::new();
    match bridge {
        None => {
            warnings.push("Timing ist nicht eingerichtet; die Projekte sind ungeprüft.".to_owned())
        }
        Some(bridge) => {
            // One time limit for both questions to Timing.
            let ask = async {
                let flame = flame_project_ref(&bridge).await;
                (flame, bridge.api.all_projects().await)
            };
            let (flame, known) = match tokio::time::timeout(TIMING_TIMEOUT, ask).await {
                Ok((flame, known)) => (flame, Some(known)),
                // Without an answer only a self link can be compared.
                Err(_) => (
                    bridge
                        .project
                        .as_deref()
                        .and_then(|p| bridge.api.setting_ref(p.trim())),
                    None,
                ),
            };
            if let Some(flame) = flame {
                if projects.contains(&flame) {
                    return Err(invalid(format!(
                        "{flame} ist das Flammen-Projekt. Flammen zählen schon über flame_log und \
                         werden keinem Ziel zugeordnet."
                    )));
                }
            }
            match known {
                Some(Ok(known)) => {
                    let known: std::collections::HashSet<String> = known
                        .iter()
                        .filter_map(|p| bridge.api.project_ref(&p.self_ref))
                        .collect();
                    let unknown: Vec<&str> = projects
                        .iter()
                        .filter(|p| !known.contains(*p))
                        .map(String::as_str)
                        .collect();
                    if !unknown.is_empty() {
                        return Err(invalid(format!(
                            "Timing kennt diese Projekte nicht: {}.",
                            unknown.join(", ")
                        )));
                    }
                }
                _ => warnings
                    .push("Timing war nicht erreichbar; die Projekte sind ungeprüft.".to_owned()),
            }
        }
    }
    Ok(Some((json!(projects), warnings)))
}

/// Refuses Timing projects another active goal already names (they would
/// count twice).
fn check_projects_free(state: &State, id: Id, value: &Value) -> AppResult<()> {
    let Some(projects) = value.as_array() else {
        return Ok(());
    };
    for other in state
        .live_goals()
        .filter(|g| g.id != id && g.state == GoalState::Active)
    {
        if let Some(taken) = projects
            .iter()
            .filter_map(Value::as_str)
            .find(|p| other.timing_projects.iter().any(|o| o == p))
        {
            return Err(invalid(format!(
                "{taken} ist schon dem Ziel „{}“ zugeordnet. Ein Timing-Projekt zählt für höchstens ein aktives Ziel.",
                other.name
            )));
        }
    }
    Ok(())
}

fn closed_message(task: &zunder_core::Task) -> String {
    let name = match &task.reference {
        Some(r) => format!("{r} „{}“", task.title),
        None => format!("„{}“", task.title),
    };
    let status = if task.status == TaskStatus::Done {
        "erledigt"
    } else {
        "verworfen"
    };
    format!(
        "Die Aufgabe {name} ist {status} und lässt sich nicht einplanen. Es wurde nichts geändert."
    )
}

/// One entry of `plan_day`: the task, with Claude's confidence and reason
/// when it came through `entries` (ZUN-74).
struct DayEntry {
    target: TaskRef,
    proposal: Option<(f64, String)>,
}

/// The entries of `plan_day`: `task_ids` (not measured) or `entries`
/// (`{task_id, confidence, reason}`), never both.
fn day_entries(args: &Args) -> AppResult<(Vec<DayEntry>, bool)> {
    match (
        args.raw("task_ids").is_some(),
        args.raw("entries").is_some(),
    ) {
        (true, true) => Err(invalid(
            "Entweder „task_ids“ oder „entries“, nicht beides. Es wurde nichts geändert.",
        )),
        (false, false) => Err(invalid("Parameter „task_ids“ oder „entries“ fehlt.")),
        (true, false) => Ok((
            args.task_list("task_ids")?
                .into_iter()
                .map(|target| DayEntry {
                    target,
                    proposal: None,
                })
                .collect(),
            false,
        )),
        (false, true) => {
            let mut out = Vec::new();
            for (i, item) in args.objects("entries")?.into_iter().enumerate() {
                let required = ["task_id", "confidence", "reason"];
                item.check(required, required).map_err(|e| match e {
                    AppError::BadRequest { code, message } => AppError::BadRequest {
                        code,
                        message: format!("Eintrag {} von „entries“: {message}", i + 1),
                    },
                    other => other,
                })?;
                let confidence = proposals::confidence(number(&item, "confidence")?, "confidence")?;
                let reason = proposals::reason(item.str("reason")?)?;
                out.push(DayEntry {
                    target: item.task_ref()?,
                    proposal: Some((confidence, reason)),
                });
            }
            Ok((out, true))
        }
    }
}

/// Plans one day (design 8): the listed tasks in order, leftovers out.
/// With `entries`, only those at or above `ki.day_min_confidence` are
/// planned; the others stay proposals under Heute (ZUN-74).
async fn plan_day(app: &App, source: Source, args: &Args) -> AppResult<Value> {
    let date = match plain_day(args, "date")? {
        Some(d) => d,
        None => today()?,
    };
    let (entries, measured) = day_entries(args)?;
    let key = if measured { "entries" } else { "task_ids" };
    let min = if measured {
        app.ki_thresholds().await?.day_min_confidence
    } else {
        0.0
    };
    // `agent` like claim_task; without it the token name.
    let agent = agent_name(args)?.unwrap_or_else(|| source.label());
    let date_text = format_date(date);
    let day = date_text.clone();
    let below: Vec<(Id, f64, String)> = app
        .locked(move |locked| {
            let (resolved, _warnings) = locked.commit_atomic(
                &source,
                move |state, batch| {
                    let mut resolved: Vec<(Id, Option<(f64, String)>)> =
                        Vec::with_capacity(entries.len());
                    for entry in entries {
                        let id = entry.target.resolve(state, false)?;
                        let task = state.task(id).expect("resolved task exists");
                        if task.status.is_closed() {
                            return Err(AppError::BadRequest {
                                code: "invalid_value",
                                message: closed_message(&task),
                            });
                        }
                        if resolved.iter().any(|(r, _)| *r == id) {
                            return Err(invalid(format!(
                                "Die Aufgabe „{}“ steht mehrfach in {key}. Es wurde nichts geändert.",
                                task.title
                            )));
                        }
                        resolved.push((id, entry.proposal));
                    }
                    let ids: Vec<Id> = resolved
                        .iter()
                        .filter(|(_, p)| p.as_ref().is_none_or(|(c, _)| *c >= min))
                        .map(|(id, _)| *id)
                        .collect();
                    for (index, id) in ids.iter().enumerate() {
                        let rank = Value::String(format!("{index:04}5"));
                        let planned = Value::String(day.clone());
                        if changes(state, EntityKind::Task, *id, ft::PLANNED_ON, &planned) {
                            batch.set_task(*id, ft::PLANNED_ON, planned);
                        }
                        if changes(state, EntityKind::Task, *id, ft::DAY_RANK, &rank) {
                            batch.set_task(*id, ft::DAY_RANK, rank);
                        }
                    }
                    // The call decides the whole day: leftovers up to `date` fall out.
                    for task in state.live_tasks() {
                        if task.status.is_closed() || ids.contains(&task.id) {
                            continue;
                        }
                        if task.planned_on.is_some_and(|planned| planned <= date) {
                            batch.set_task(task.id, ft::PLANNED_ON, Value::Null);
                            if task.day_rank.is_some() {
                                batch.set_task(task.id, ft::DAY_RANK, Value::Null);
                            }
                        }
                    }
                    Ok(resolved)
                },
                None,
            )?;
            let now = now_ms();
            let mut rows = Vec::new();
            let mut below = Vec::new();
            for (position, (id, proposal)) in resolved.into_iter().enumerate() {
                let Some((confidence, reason)) = proposal else {
                    continue;
                };
                let planned = confidence >= min;
                if !planned {
                    below.push((id, confidence, reason.clone()));
                }
                rows.push(proposals::row(
                    KIND_DAY,
                    id,
                    Some(date),
                    Some(position.to_string()),
                    Some(confidence),
                    reason,
                    agent.clone(),
                    planned,
                    now,
                ));
            }
            db::insert_proposals(locked.conn(), &rows)?;
            Ok(below)
        })
        .await?;
    let now = system_time_ms();
    let (today_view, proposed) = app.read(|state| {
        let view =
            TodayListView::build(state, &planning::today_list(state, date, &ServerZone), now);
        let proposed: Vec<Value> = below
            .iter()
            .map(|(id, confidence, reason)| {
                let task = state.task(*id);
                json!({
                    "task_id": id,
                    "ref": task.as_ref().and_then(|t| t.reference.clone()),
                    "title": task.map(|t| t.title),
                    "confidence": confidence,
                    "reason": reason,
                })
            })
            .collect();
        (view, proposed)
    });
    let mut out = json!({"date": date_text, "today": today_view});
    if measured {
        out["min_confidence"] = json!(min);
        out["proposals"] = json!(proposed);
    }
    Ok(out)
}

async fn goal_input(app: &App, args: &Args) -> AppResult<Value> {
    let week = match args.str("week")? {
        Some(s) => IsoWeek::parse(s)
            .ok_or_else(|| invalid("„week“ muss eine ISO-Woche JJJJ-Www sein, z. B. 2026-W47."))?,
        None => IsoWeek::of(today()?),
    };
    let now = time::OffsetDateTime::now_utc();
    let hours = app.goal_hours(week).await;
    app.read_blocking(move |state| {
        let input = planning::goal_input(state, week, &ServerZone, now);
        let goals: Vec<Value> = input
            .goals
            .iter()
            .map(|row| {
                let goal = GoalRef::of(state, row.goal_id);
                let mapped = state
                    .goal(row.goal_id)
                    .is_some_and(|g| !g.timing_projects.is_empty());
                let timing_minutes = (mapped && hours.status == GoalHoursStatus::Ok)
                    .then(|| hours.goals.get(&row.goal_id).copied().unwrap_or(0));
                json!({
                    "goal_id": row.goal_id,
                    "name": goal.as_ref().map(|g| g.name.clone()),
                    "emoji": goal.and_then(|g| g.emoji),
                    "done": row.done,
                    "minutes": row.minutes,
                    "timing_minutes": timing_minutes,
                    "lead_per_week": row.lead_per_week,
                    "reached": row.reached,
                })
            })
            .collect();
        let mut out = json!({
            "week": input.week,
            "from": format_date(input.from),
            "to": format_date(input.to),
            "goals": goals,
            "timing_status": hours.status,
        });
        if let Some(message) = hours.message {
            out["timing_message"] = json!(message);
        }
        if let Some(source) = hours.source {
            out["timing_source"] = json!(source);
        }
        out
    })
    .await
}

async fn done_log(app: &App, args: &Args) -> AppResult<Value> {
    let to = match plain_day(args, "to")? {
        Some(d) => d,
        None => today()?,
    };
    let from = match plain_day(args, "from")? {
        Some(d) => d,
        None => to.saturating_sub(time::Duration::days(DEFAULT_LOG_DAYS as i64 - 1)),
    };
    if from > to {
        return Err(invalid("„from“ liegt nach „to“."));
    }
    if (to - from).whole_days() + 1 > MAX_LOG_DAYS as i64 {
        return Err(invalid(format!(
            "Der Zeitraum darf höchstens {MAX_LOG_DAYS} Tage umfassen."
        )));
    }
    let now = time::OffsetDateTime::now_utc();
    app.read_blocking(move |state| {
        let entry = |task_id: Id, minutes: u32| {
            let task = state.task(task_id);
            json!({
                "task_id": task_id,
                "ref": task.as_ref().and_then(|t| t.reference.clone()),
                "title": task.map(|t| t.title),
                "minutes": minutes,
                "goal": GoalRef::effective(state, task_id),
            })
        };
        let days: Vec<Value> = planning::done_log(state, from, to, &ServerZone, now)
            .into_iter()
            .map(|day| {
                json!({
                    "date": format_date(day.date),
                    "minutes": day.minutes,
                    "done": day.done.iter().map(|e| entry(e.task_id, e.minutes)).collect::<Vec<_>>(),
                    "worked": day.worked.iter().map(|e| entry(e.task_id, e.minutes)).collect::<Vec<_>>(),
                })
            })
            .collect();
        json!({"from": format_date(from), "to": format_date(to), "days": days})
    })
    .await
}

/// Fokus der Woche (VCP-166): Laterne stores (overwrites) or removes the
/// week's focus; Heute shows it while its week runs.
async fn set_week_focus(app: &App, args: &Args) -> AppResult<Value> {
    let week = args
        .str("week")?
        .ok_or_else(|| invalid("Parameter „week“ fehlt."))?;
    let update =
        crate::week_focus::WeekFocusUpdate::parse(week, args.str("text")?, args.str("url")?)
            .map_err(invalid)?;
    let stored = app.set_week_focus(update).await?;
    Ok(json!({"week_focus": stored}))
}
