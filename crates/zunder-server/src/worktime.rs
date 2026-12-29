//! Client for the timer API of r-worktime, the self-hosted replacement for
//! Timing. Implements [`TimingApi`], so the flame service and the settings
//! view stay unchanged; it is used instead of [`crate::timing::TimingClient`]
//! when `ZUNDER_WORKTIME_URL` is set. Token and project come from the same
//! settings (`timing.token`, `timing.project`): an API token from r-worktime
//! (Einstellungen → Erfassung & API) and a project path like
//! `Arbeit ▸ Kunde`.
//!
//! - **start**: `POST /api/tracking/timer` with `title` and `projectPath`.
//!   r-worktime stops a running timer first. A timer has no ID; there is at
//!   most one per user, so its start time (`data.timer.start`, ISO 8601)
//!   identifies it and becomes `timing_ref`.
//! - **stop**: `GET /api/tracking/timer`, and only if the running timer has
//!   that start time `DELETE /api/tracking/timer`, which turns it into an
//!   entry.
//! - **check**: the same `GET`.
//! - **projects**: `GET /api/tracking/projects`, paths split at `▸`;
//!   r-worktime archives nothing, so `all_projects` is the same list.
//! - **report** (goal hours): `GET /api/tracking/summary?from&to` with the
//!   local dates of the week; `byProject` holds minutes per exact path, so
//!   child projects do not count, as with Timing. Goals name projects by
//!   path ([`zunder_core::model::worktime_project_path`]).
//! - **day minutes** (logbook, ZUN-67): the same summary for one local
//!   day; private minutes (`byKind.personal`) without the flame project,
//!   so flames are not counted twice ([`WorktimeClient::day_minutes`]).
//! - **areas**: `PUT /api/tracking/areas` with the complete list of live
//!   areas ([`areas_of`]); r-worktime archives areas missing from it. The
//!   app pushes after every change to areas, at startup and when the
//!   settings are saved or checked ([`crate::app`]).
//! - **goals**: `PUT /api/tracking/goals` with the complete list of live
//!   goals ([`goals_of`]): name, lead, dates, their r-worktime paths (Timing
//!   self links are left out) and the done tasks ("Züge") per ISO week over
//!   the goal's whole life. r-worktime replaces its copy with it. The app
//!   pushes after every change to goals or tasks, at startup and when the
//!   settings are saved or checked.
//! - **phoenix**: `PUT /api/tracking/phoenix` with steps and flames per fire
//!   ([`phoenix_of`]), right after the goals and on the same triggers.

use futures_util::future::BoxFuture;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

use std::collections::BTreeMap;

use time::OffsetDateTime;
use zunder_core::ids::Id;
use zunder_core::model::{format_date, worktime_project_path};
use zunder_core::planning::{goal_done_by_week, phoenix_by_fire};
use zunder_core::recurrence::LocalZone;
use zunder_core::state::State;
use zunder_core::{AreaState, GoalState};

use crate::telemetry::SendTraced;
use crate::timing::{ProjectTime, StartTimer, TimingApi, TimingEntry, TimingError, TimingProject};

const SEPARATOR: char = '▸';

/// HTTP implementation of [`TimingApi`] against r-worktime.
#[derive(Debug, Clone)]
pub struct WorktimeClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

#[derive(Deserialize)]
struct Timer {
    start: String,
}

#[derive(Deserialize)]
struct Project {
    path: String,
}

/// One area as `PUT /api/tracking/areas` expects it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaPush {
    pub zunder_area_id: Id,
    pub name: String,
    pub sort: usize,
    pub archived: bool,
}

/// All live areas for r-worktime. Zunder keeps no order of its own, so
/// `sort` follows the name, as in `list_structure`; deleted areas are left
/// out (r-worktime archives them).
pub fn areas_of(state: &State) -> Vec<AreaPush> {
    let mut areas: Vec<_> = state.live_areas().collect();
    areas.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    areas
        .into_iter()
        .enumerate()
        .map(|(sort, a)| AreaPush {
            zunder_area_id: a.id,
            name: a.name,
            sort,
            archived: a.state != AreaState::Active,
        })
        .collect()
}

/// One goal as `PUT /api/tracking/goals` expects it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalPush {
    pub zunder_goal_id: Id,
    pub name: String,
    pub emoji: Option<String>,
    /// What one move ("Zug") is, e.g. "Trainingseinheit".
    pub lead: Option<String>,
    pub lead_per_week: Option<u32>,
    pub state: GoalState,
    /// `JJJJ-MM-TT`
    pub starts_on: Option<String>,
    /// `JJJJ-MM-TT`
    pub ends_on: Option<String>,
    pub rank: Option<String>,
    /// r-worktime paths of the goal; Timing self links are left out.
    pub projects: Vec<String>,
    /// Done tasks per ISO week (`JJJJ-Www`), weeks without any are missing.
    pub done_by_week: BTreeMap<String, u32>,
}

/// All live goals for r-worktime, closed ones included, sorted by name.
pub fn goals_of(state: &State, zone: &impl LocalZone) -> Vec<GoalPush> {
    let mut done = goal_done_by_week(state, zone);
    let mut goals: Vec<_> = state.live_goals().collect();
    goals.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    goals
        .into_iter()
        .map(|g| GoalPush {
            zunder_goal_id: g.id,
            projects: g
                .timing_projects
                .iter()
                .filter(|p| worktime_project_path(p).as_deref() == Some(p.as_str()))
                .cloned()
                .collect(),
            done_by_week: done
                .remove(&g.id)
                .unwrap_or_default()
                .into_iter()
                .map(|(week, n)| (week.to_string(), n))
                .collect(),
            name: g.name,
            emoji: g.emoji,
            lead: g.lead,
            lead_per_week: g.lead_per_week,
            state: g.state,
            starts_on: g.starts_on.map(format_date),
            ends_on: g.ends_on.map(format_date),
            rank: g.rank,
        })
        .collect()
}

/// Phönix of one fire (ISO week) as `PUT /api/tracking/phoenix` expects it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoenixPush {
    /// `JJJJ-Www`
    pub week: String,
    pub steps: u32,
    pub steps_done: u32,
    pub flames: u32,
    pub flames_done: u32,
    pub flame_minutes: u32,
}

/// Phönix of every fire for r-worktime, oldest first.
pub fn phoenix_of(state: &State) -> Vec<PhoenixPush> {
    phoenix_by_fire(state)
        .into_iter()
        .map(|(week, f)| PhoenixPush {
            week: week.to_string(),
            steps: f.steps,
            steps_done: f.steps_done,
            flames: f.flames,
            flames_done: f.flames_done,
            flame_minutes: f.flame_minutes,
        })
        .collect()
}

impl WorktimeClient {
    pub fn new(http: reqwest::Client, base_url: &Url, token: impl Into<String>) -> Self {
        Self {
            http,
            base_url: base_url.as_str().trim_end_matches('/').to_owned(),
            token: token.into(),
        }
    }

    /// Private minutes of the local day `date` (`byKind.personal` of the
    /// summary), less the minutes of `exclude` (the flame project) if it is
    /// a private project. Never below zero.
    pub async fn day_minutes(
        &self,
        date: time::Date,
        exclude: Option<&str>,
    ) -> Result<u32, TimingError> {
        let path = format!("/api/tracking/summary?from={date}&to={date}");
        let data = self.send(Method::GET, &path, None).await?;
        let minutes = |v: Option<&Value>| v.and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
        let by_kind = data
            .get("byKind")
            .and_then(Value::as_object)
            .ok_or_else(|| TimingError::InvalidResponse("Auswertung ohne byKind".into()))?;
        let personal = minutes(by_kind.get("personal"));
        // shortcut: the flame project is assumed private (it is in Ruben's setup); a work flame project would lower nothing that counts, so it is only subtracted up to the private total
        let flames = exclude
            .map(|p| minutes(data.get("byProject").and_then(|b| b.get(p))))
            .unwrap_or(0.0);
        let total = (personal - flames).max(0.0).floor();
        Ok(total.min(f64::from(u32::MAX)) as u32)
    }

    /// Sends a request and returns `data` of a successful response.
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, TimingError> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base_url))
            .bearer_auth(&self.token)
            .header(reqwest::header::ACCEPT, "application/json");
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send_traced()
            .await
            .map_err(|e| TimingError::Transport(e.to_string()))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| TimingError::Transport(e.to_string()))?;
        let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if !status.is_success() {
            let message = json
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or_else(|| status.canonical_reason().unwrap_or("unbekannter Fehler"))
                .to_owned();
            return Err(TimingError::Status {
                status: status.as_u16(),
                message,
            });
        }
        // Only an explicit `data` counts; HTML from a proxy or login page must not pass as success
        json.get("data")
            .cloned()
            .ok_or_else(|| TimingError::InvalidResponse("Antwort ohne data".into()))
    }

    /// Replaces the goals mirrored in r-worktime with `goals` (the whole list).
    pub async fn push_goals(&self, goals: &[GoalPush]) -> Result<(), TimingError> {
        self.send(
            Method::PUT,
            "/api/tracking/goals",
            Some(json!({ "goals": goals })),
        )
        .await
        .map(|_| ())
    }

    /// Replaces the Phönix weeks mirrored in r-worktime with `weeks` (the whole list).
    pub async fn push_phoenix(&self, weeks: &[PhoenixPush]) -> Result<(), TimingError> {
        self.send(
            Method::PUT,
            "/api/tracking/phoenix",
            Some(json!({ "weeks": weeks })),
        )
        .await
        .map(|_| ())
    }

    /// Replaces the areas mirrored in r-worktime with `areas` (the whole list).
    pub async fn push_areas(&self, areas: &[AreaPush]) -> Result<(), TimingError> {
        self.send(
            Method::PUT,
            "/api/tracking/areas",
            Some(json!({ "areas": areas })),
        )
        .await
        .map(|_| ())
    }

    /// Start time of the running timer, `None` if none runs.
    pub async fn running(&self) -> Result<Option<String>, TimingError> {
        let data = self.send(Method::GET, "/api/tracking/timer", None).await?;
        if data.is_null() {
            return Ok(None);
        }
        let timer: Timer = serde_json::from_value(data)
            .map_err(|e| TimingError::InvalidResponse(format!("Timer ohne start ({e})")))?;
        Ok(Some(timer.start))
    }
}

impl TimingApi for WorktimeClient {
    fn start(&self, request: StartTimer) -> BoxFuture<'_, Result<TimingEntry, TimingError>> {
        Box::pin(async move {
            let body = json!({ "title": request.title, "projectPath": request.project });
            let data = self
                .send(Method::POST, "/api/tracking/timer", Some(body))
                .await?;
            let timer: Timer =
                serde_json::from_value(data.get("timer").cloned().unwrap_or(Value::Null))
                    .map_err(|e| TimingError::InvalidResponse(format!("Timer ohne start ({e})")))?;
            Ok(TimingEntry {
                self_ref: timer.start,
                is_running: true,
            })
        })
    }

    fn stop_if_running<'a>(
        &'a self,
        self_ref: &'a str,
    ) -> BoxFuture<'a, Result<bool, TimingError>> {
        Box::pin(async move {
            // shortcut: between GET and DELETE another client could start a timer that then gets stopped; same window as with Timing
            if self.running().await?.as_deref() != Some(self_ref) {
                return Ok(false);
            }
            let data = self
                .send(Method::DELETE, "/api/tracking/timer", None)
                .await?;
            data.get("stopped")
                .and_then(Value::as_bool)
                .ok_or_else(|| TimingError::InvalidResponse("Stopp ohne stopped".into()))
        })
    }

    fn check(&self) -> BoxFuture<'_, Result<(), TimingError>> {
        Box::pin(async move { self.running().await.map(|_| ()) })
    }

    fn projects(&self) -> BoxFuture<'_, Result<Vec<TimingProject>, TimingError>> {
        Box::pin(async move {
            let data = self
                .send(Method::GET, "/api/tracking/projects", None)
                .await?;
            let projects: Vec<Project> = serde_json::from_value(data)
                .map_err(|e| TimingError::InvalidResponse(format!("Projektliste ({e})")))?;
            Ok(projects.into_iter().map(|p| project(p.path)).collect())
        })
    }

    fn all_projects(&self) -> BoxFuture<'_, Result<Vec<TimingProject>, TimingError>> {
        self.projects()
    }

    fn report<'a>(
        &'a self,
        from: OffsetDateTime,
        to: OffsetDateTime,
        projects: &'a [String],
    ) -> BoxFuture<'a, Result<Vec<ProjectTime>, TimingError>> {
        Box::pin(async move {
            // shortcut: whole local days and minutes per entry as r-worktime sums them; enough for goal hours
            let path = format!(
                "/api/tracking/summary?from={}&to={}",
                from.date(),
                to.date()
            );
            let data = self.send(Method::GET, &path, None).await?;
            let by_project = data
                .get("byProject")
                .and_then(Value::as_object)
                .ok_or_else(|| TimingError::InvalidResponse("Auswertung ohne byProject".into()))?;
            Ok(projects
                .iter()
                .filter_map(|p| {
                    let minutes = by_project.get(p)?.as_f64()?;
                    Some(ProjectTime {
                        project: p.clone(),
                        seconds: minutes * 60.0,
                    })
                })
                .collect())
        })
    }

    fn project_ref(&self, input: &str) -> Option<String> {
        zunder_core::model::worktime_project_path(input)
    }

    fn setting_ref(&self, setting: &str) -> Option<String> {
        self.project_ref(setting)
    }
}

fn project(path: String) -> TimingProject {
    let title_chain: Vec<String> = path
        .split(SEPARATOR)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    TimingProject {
        title: title_chain.last().cloned().unwrap_or_else(|| path.clone()),
        title_chain,
        self_ref: path,
        color: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_paths_become_title_chains() {
        let p = project("Arbeit ▸ Kunde ▸ Wartung".into());
        assert_eq!(p.self_ref, "Arbeit ▸ Kunde ▸ Wartung");
        assert_eq!(p.title, "Wartung");
        assert_eq!(p.title_chain, ["Arbeit", "Kunde", "Wartung"]);
    }
}
