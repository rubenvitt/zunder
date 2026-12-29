//! Claude's proposals over MCP (ZUN-74, design
//! `docs/superpowers/specs/2026-12-11-ki-vorschlaege-ziel-und-heute-design.md`):
//! the goal of a task (`suggest_goal`) and the order of a day (`plan_day`
//! with `entries`). Every proposal carries a confidence (0–1) and a
//! one-sentence reason and is stored in `claude_proposals` (server only,
//! not synced).
//!
//! - Zunder takes a proposal over only from the threshold on
//!   (`ki.goal_min_confidence`, `ki.day_min_confidence`, default
//!   [`DEFAULT_MIN_CONFIDENCE`]): a goal only into an empty field (the task's
//!   effective goal, so a subtask never overrides its root's goal), a day
//!   entry by planning it. Below, the proposal stays a quiet hint.
//! - The follow rate is derived from the tasks, like Jev's
//!   ([`crate::suggest::Tally`], same [`crate::suggest::THRESHOLDS`]); a goal
//!   Zunder set by itself counts apart (`auto_set`, `auto_changed`), so it
//!   never grades itself.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use zunder_core::ids::Id;
use zunder_core::model::{format_date, parse_plain_date};
use zunder_core::planning;
use zunder_core::recurrence::LocalZone;
use zunder_core::{GoalState, State};

use crate::db::ProposalRow;
use crate::error::{AppError, AppResult};
use crate::suggest::Tally;

/// Key prefix of the settings.
pub const KI_PREFIX: &str = "ki.";
pub const GOAL_MIN_KEY: &str = "ki.goal_min_confidence";
pub const DAY_MIN_KEY: &str = "ki.day_min_confidence";
/// Threshold without a stored value: deliberately high until the follow
/// rate says otherwise. 1.0 switches the automatic takeover off.
pub const DEFAULT_MIN_CONFIDENCE: f64 = 0.9;
/// Longest reason in characters.
pub const MAX_REASON_CHARS: usize = 300;
/// `goal_id` of `suggest_goal`: belongs to no goal.
pub const NO_GOAL: &str = "none";
/// `goal_id` of `suggest_goal`: Claude cannot tell.
pub const UNCLEAR: &str = "unclear";

pub const KIND_GOAL: &str = "goal";
pub const KIND_DAY: &str = "day";

/// The thresholds in effect.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Thresholds {
    pub goal_min_confidence: f64,
    pub day_min_confidence: f64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            goal_min_confidence: DEFAULT_MIN_CONFIDENCE,
            day_min_confidence: DEFAULT_MIN_CONFIDENCE,
        }
    }
}

impl Thresholds {
    /// Reads the rows of [`crate::db::settings`] with [`KI_PREFIX`]; a
    /// broken value counts as the default.
    pub fn from_rows(rows: &BTreeMap<String, String>) -> Self {
        let read = |key: &str| {
            rows.get(key)
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| valid_confidence(*v))
                .unwrap_or(DEFAULT_MIN_CONFIDENCE)
        };
        Self {
            goal_min_confidence: read(GOAL_MIN_KEY),
            day_min_confidence: read(DAY_MIN_KEY),
        }
    }
}

fn valid_confidence(v: f64) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

/// `PUT /api/settings/ki`: a missing field stays, `null` resets it to the default.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KiUpdate {
    #[serde(default, with = "double_option")]
    pub goal_min_confidence: Option<Option<f64>>,
    #[serde(default, with = "double_option")]
    pub day_min_confidence: Option<Option<f64>>,
}

mod double_option {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<f64>>, D::Error> {
        Option::<f64>::deserialize(d).map(Some)
    }
}

impl KiUpdate {
    /// The rows to write (`None` deletes the key).
    pub fn validated(self) -> AppResult<Vec<(&'static str, Option<String>)>> {
        let mut rows = Vec::new();
        for (key, value) in [
            (GOAL_MIN_KEY, self.goal_min_confidence),
            (DAY_MIN_KEY, self.day_min_confidence),
        ] {
            match value {
                None => {}
                Some(None) => rows.push((key, None)),
                Some(Some(v)) if valid_confidence(v) => rows.push((key, Some(v.to_string()))),
                Some(Some(_)) => {
                    return Err(AppError::BadRequest {
                        code: "invalid_value",
                        message: "Eine Schwelle liegt zwischen 0 und 1.".into(),
                    })
                }
            }
        }
        Ok(rows)
    }
}

/// Follow rate of Claude's proposals.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProposalStats {
    /// Tasks with a goal proposal.
    pub goal_asked: u64,
    pub goal: Tally,
    /// Day entries of the evaluated days (before today).
    pub day_asked: u64,
    pub day: Tally,
}

/// `GET /api/settings/ki`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KiSettings {
    #[serde(flatten)]
    pub thresholds: Thresholds,
    pub default_min_confidence: f64,
    pub stats: ProposalStats,
}

/// A stored proposal as the API and `get_task` show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProposalView {
    pub task_id: String,
    /// Only day proposals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// goal: a goal ID or "none"; day: the position in `entries` (from 0);
    /// `null`: unclear.
    pub value: Option<String>,
    pub confidence: Option<f64>,
    pub reason: String,
    pub agent: String,
    /// Zunder took it over (goal set, entry planned).
    pub auto: bool,
    pub created_at: i64,
}

impl From<&ProposalRow> for ProposalView {
    fn from(r: &ProposalRow) -> Self {
        Self {
            task_id: r.task_id.clone(),
            day: r.day.clone(),
            value: r.value.clone(),
            confidence: r.confidence,
            reason: r.reason.clone(),
            agent: r.agent.clone(),
            auto: r.auto,
            created_at: r.created_at,
        }
    }
}

/// `GET /api/tasks/{id}/proposals`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TaskProposals {
    pub goal: Option<ProposalView>,
}

/// `GET /api/today/proposals?date=`: the last `plan_day` call with
/// `entries` for the day, in its order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayProposals {
    pub date: String,
    pub min_confidence: f64,
    pub entries: Vec<ProposalView>,
}

// ----- validation -------------------------------------------------------------

/// The proposed goal of `suggest_goal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalChoice {
    Goal(Id),
    NoGoal,
    Unclear,
}

impl GoalChoice {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            NO_GOAL => Some(Self::NoGoal),
            UNCLEAR => Some(Self::Unclear),
            other => Id::parse(other).map(Self::Goal),
        }
    }

    /// The stored `value` (`None` = unclear).
    pub fn value(self) -> Option<String> {
        match self {
            Self::Goal(id) => Some(id.to_string()),
            Self::NoGoal => Some(NO_GOAL.to_owned()),
            Self::Unclear => None,
        }
    }
}

fn bad(message: impl Into<String>) -> AppError {
    AppError::BadRequest {
        code: "invalid_arguments",
        message: message.into(),
    }
}

/// A reason: trimmed, not empty, at most [`MAX_REASON_CHARS`].
pub fn reason(raw: Option<&str>) -> AppResult<String> {
    let text = raw.map(str::trim).unwrap_or_default();
    if text.is_empty() {
        return Err(bad(
            "„reason“ fehlt: Jeder Vorschlag braucht eine Begründung in einem Satz.",
        ));
    }
    if text.chars().count() > MAX_REASON_CHARS {
        return Err(bad(format!(
            "„reason“ darf höchstens {MAX_REASON_CHARS} Zeichen haben."
        )));
    }
    Ok(text.to_owned())
}

/// A confidence 0–1.
pub fn confidence(raw: Option<f64>, what: &str) -> AppResult<f64> {
    match raw {
        Some(v) if valid_confidence(v) => Ok(v),
        Some(_) => Err(bad(format!("„{what}“ liegt zwischen 0 und 1."))),
        None => Err(bad(format!(
            "„{what}“ fehlt: Gib ehrlich an, wie sicher du bist (0–1), oder sag „unclear“."
        ))),
    }
}

/// Refuses a goal that is unknown, deleted or closed.
pub fn check_goal(state: &State, choice: GoalChoice) -> AppResult<()> {
    if let GoalChoice::Goal(id) = choice {
        match state.goal(id) {
            Some(goal) if goal.state == GoalState::Active => {}
            Some(goal) => {
                return Err(AppError::BadRequest {
                    code: "invalid_value",
                    message: format!(
                        "Das Ziel „{}“ ist abgeschlossen. Schlage ein aktives Ziel vor (list_goals), „none“ oder „unclear“.",
                        goal.name
                    ),
                })
            }
            None => {
                return Err(AppError::BadRequest {
                    code: "invalid_value",
                    message: format!(
                        "Ein Ziel {id} gibt es nicht. Schlage ein aktives Ziel vor (list_goals), „none“ oder „unclear“."
                    ),
                })
            }
        }
    }
    Ok(())
}

/// Whether Zunder takes a goal proposal over by itself: it names a goal,
/// the task has no effective goal and the confidence reaches the threshold.
pub fn applies_goal(
    state: &State,
    task_id: Id,
    choice: GoalChoice,
    confidence: Option<f64>,
    min: f64,
) -> Option<Id> {
    let GoalChoice::Goal(goal) = choice else {
        return None;
    };
    let sure = confidence.is_some_and(|c| c >= min);
    (sure && planning::effective_goal(state, task_id).is_none()).then_some(goal)
}

// ----- follow rate ------------------------------------------------------------

/// Goal: the last proposal per task counts. A proposal Zunder set counts
/// as `auto_set` (`auto_changed` if the effective goal differs now). Any
/// other counts once the task has an effective goal or is closed; followed
/// means the effective goal equals the proposal (`none` = no goal).
/// "unclear" does not count.
pub fn goal_stats(state: &State, rows: &[ProposalRow]) -> (u64, Tally) {
    let mut last: HashMap<&str, &ProposalRow> = HashMap::new();
    for row in rows.iter().filter(|r| r.kind == KIND_GOAL) {
        last.insert(row.task_id.as_str(), row);
    }
    let mut tally = Tally::default();
    for row in last.values() {
        let Some(task_id) = Id::parse(&row.task_id) else {
            continue;
        };
        let Some(task) = state.task(task_id) else {
            continue;
        };
        let Some(choice) = row.value.as_deref().and_then(GoalChoice::parse) else {
            continue;
        };
        let proposed = match choice {
            GoalChoice::Goal(id) => Some(id),
            GoalChoice::NoGoal => None,
            GoalChoice::Unclear => continue,
        };
        let effective = planning::effective_goal(state, task_id);
        if row.auto {
            tally.add_auto(effective != proposed);
        } else if effective.is_some() || task.status.is_closed() {
            tally.add(row.confidence, effective == proposed);
        }
    }
    (last.len() as u64, tally)
}

/// Heute: the last call per day counts, evaluated from the next day on
/// (`today` in the server's zone). An entry is followed when the owner did
/// it that day: done that day or worked on with a flame (the Logbuch's
/// rule, [`planning::done_log`]). Taken out, pushed back or left lying
/// counts as not followed, for planned entries and for proposals below the
/// threshold alike.
pub fn day_stats(
    state: &State,
    rows: &[ProposalRow],
    today: Date,
    zone: &impl LocalZone,
    now: OffsetDateTime,
) -> (u64, Tally) {
    // Per day the rows of its last call.
    let mut by_day: BTreeMap<Date, (i64, Vec<&ProposalRow>)> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.kind == KIND_DAY) {
        let Some(day) = row.day.as_deref().and_then(parse_plain_date) else {
            continue;
        };
        if day >= today {
            continue;
        }
        let entry = by_day.entry(day).or_insert((row.created_at, Vec::new()));
        if row.created_at > entry.0 {
            *entry = (row.created_at, Vec::new());
        }
        if row.created_at == entry.0 {
            entry.1.push(row);
        }
    }
    let mut tally = Tally::default();
    let (Some(from), Some(to)) = (
        by_day.keys().next().copied(),
        by_day.keys().next_back().copied(),
    ) else {
        return (0, tally);
    };
    let mut did: HashMap<Date, HashSet<Id>> = HashMap::new();
    for log in planning::done_log(state, from, to, zone, now) {
        let set = did.entry(log.date).or_default();
        set.extend(log.done.iter().map(|e| e.task_id));
        set.extend(log.worked.iter().map(|e| e.task_id));
    }
    let mut asked = 0;
    for (day, (_, entries)) in &by_day {
        for row in entries {
            let Some(task_id) = Id::parse(&row.task_id) else {
                continue;
            };
            if state.task(task_id).is_none() {
                continue;
            }
            asked += 1;
            let followed = did.get(day).is_some_and(|s| s.contains(&task_id));
            tally.add(row.confidence, followed);
        }
    }
    (asked, tally)
}

/// Both follow rates.
pub fn stats(
    state: &State,
    goal_rows: &[ProposalRow],
    day_rows: &[ProposalRow],
    today: Date,
    zone: &impl LocalZone,
    now: OffsetDateTime,
) -> ProposalStats {
    let (goal_asked, goal) = goal_stats(state, goal_rows);
    let (day_asked, day) = day_stats(state, day_rows, today, zone, now);
    ProposalStats {
        goal_asked,
        goal,
        day_asked,
        day,
    }
}

/// A new row.
#[allow(clippy::too_many_arguments)]
pub fn row(
    kind: &str,
    task_id: Id,
    day: Option<Date>,
    value: Option<String>,
    confidence: Option<f64>,
    reason: String,
    agent: String,
    auto: bool,
    created_at: i64,
) -> ProposalRow {
    ProposalRow {
        id: zunder_core::ids::new_id().to_string(),
        kind: kind.to_owned(),
        task_id: task_id.to_string(),
        day: day.map(format_date),
        value,
        confidence,
        reason,
        agent,
        auto,
        created_at,
    }
}

// ----- App ----------------------------------------------------------------

impl crate::app::App {
    /// The thresholds in effect.
    pub async fn ki_thresholds(&self) -> AppResult<Thresholds> {
        self.with_reader(|conn| {
            Ok(Thresholds::from_rows(&crate::db::settings(
                conn, KI_PREFIX,
            )?))
        })
        .await
    }

    /// Thresholds and follow rates (`GET /api/settings/ki`).
    pub async fn ki_settings(&self) -> AppResult<KiSettings> {
        let thresholds = self.ki_thresholds().await?;
        let (goal_rows, day_rows) = self
            .with_reader(|conn| {
                Ok((
                    crate::db::proposals(conn, KIND_GOAL)?,
                    crate::db::proposals(conn, KIND_DAY)?,
                ))
            })
            .await?;
        let today = crate::app::local_today();
        let now = OffsetDateTime::now_utc();
        let stats = self
            .read_blocking(move |state| {
                stats(
                    state,
                    &goal_rows,
                    &day_rows,
                    today,
                    &crate::app::ServerZone,
                    now,
                )
            })
            .await?;
        Ok(KiSettings {
            thresholds,
            default_min_confidence: DEFAULT_MIN_CONFIDENCE,
            stats,
        })
    }

    /// Stores changed thresholds (`PUT /api/settings/ki`).
    pub async fn update_ki_settings(&self, update: KiUpdate) -> AppResult<KiSettings> {
        let rows = update.validated()?;
        self.with_writer(move |conn| {
            let now = crate::app::now_ms();
            let tx = conn.transaction()?;
            for (key, value) in rows {
                match value {
                    Some(v) => crate::db::set_setting(&tx, key, &v, now)?,
                    None => crate::db::delete_setting(&tx, key)?,
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
        self.ki_settings().await
    }

    /// The last goal proposal of a task.
    pub async fn last_goal_proposal(&self, task_id: Id) -> AppResult<Option<ProposalView>> {
        let key = task_id.to_string();
        self.with_reader(move |conn| {
            Ok(crate::db::task_proposals(conn, KIND_GOAL, &key)?
                .last()
                .map(ProposalView::from))
        })
        .await
    }

    /// `GET /api/tasks/{id}/proposals`.
    pub async fn task_proposals(&self, task_id: Id) -> AppResult<TaskProposals> {
        Ok(TaskProposals {
            goal: self.last_goal_proposal(task_id).await?,
        })
    }

    /// `GET /api/today/proposals?date=`.
    pub async fn day_proposals(&self, date: Date) -> AppResult<DayProposals> {
        let thresholds = self.ki_thresholds().await?;
        let day = format_date(date);
        let key = day.clone();
        let entries = self
            .with_reader(move |conn| {
                Ok(crate::db::last_day_proposals(conn, &key)?
                    .iter()
                    .map(ProposalView::from)
                    .collect())
            })
            .await?;
        Ok(DayProposals {
            date: day,
            min_confidence: thresholds.day_min_confidence,
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_default_and_refuse_out_of_range() {
        let t = Thresholds::from_rows(&BTreeMap::new());
        assert_eq!(t, Thresholds::default());
        let rows = BTreeMap::from([
            (GOAL_MIN_KEY.to_owned(), "0.7".to_owned()),
            (DAY_MIN_KEY.to_owned(), "3".to_owned()),
        ]);
        let t = Thresholds::from_rows(&rows);
        assert_eq!(t.goal_min_confidence, 0.7);
        assert_eq!(t.day_min_confidence, DEFAULT_MIN_CONFIDENCE);

        let update: KiUpdate =
            serde_json::from_str(r#"{"goal_min_confidence": 0.8, "day_min_confidence": null}"#)
                .unwrap();
        assert_eq!(
            update.validated().unwrap(),
            vec![(GOAL_MIN_KEY, Some("0.8".into())), (DAY_MIN_KEY, None)]
        );
        let update: KiUpdate = serde_json::from_str(r#"{"goal_min_confidence": 1.5}"#).unwrap();
        assert!(update.validated().is_err());
        let update: KiUpdate = serde_json::from_str("{}").unwrap();
        assert!(update.validated().unwrap().is_empty());
    }

    #[test]
    fn reason_and_confidence_are_required() {
        assert!(reason(None).is_err());
        assert!(reason(Some("   ")).is_err());
        assert!(reason(Some(&"x".repeat(MAX_REASON_CHARS + 1))).is_err());
        assert_eq!(
            reason(Some("  Titel nennt Steuer. ")).unwrap(),
            "Titel nennt Steuer."
        );
        assert!(confidence(None, "confidence").is_err());
        assert!(confidence(Some(1.1), "confidence").is_err());
        assert!(confidence(Some(f64::NAN), "confidence").is_err());
        assert_eq!(confidence(Some(0.0), "confidence").unwrap(), 0.0);
    }

    #[test]
    fn goal_choice_parses_none_unclear_and_ids() {
        assert_eq!(GoalChoice::parse("none"), Some(GoalChoice::NoGoal));
        assert_eq!(GoalChoice::parse("unclear"), Some(GoalChoice::Unclear));
        assert_eq!(GoalChoice::parse("kein ziel"), None);
        assert_eq!(GoalChoice::Unclear.value(), None);
        assert_eq!(GoalChoice::NoGoal.value().as_deref(), Some("none"));
    }
}
