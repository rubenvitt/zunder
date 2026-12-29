//! Worktime minutes per day for the logbook „Erledigt“ (ZUN-67).
//!
//! Only with r-worktime as backend (`ZUNDER_WORKTIME_URL`): per local day
//! the private minutes of r-worktime's summary without the flame project
//! (see [`WorktimeClient::day_minutes`]). Timing is not asked (Ruben,
//! 29.12.2026: Worktime instead of Timing).
//!
//! Like the goal hours the answer never fails: without r-worktime it is
//! `not_configured`, when r-worktime does not answer in time or with an
//! error it is `unavailable`. Days are kept for a while: today and later
//! for 5 minutes, past days for an hour.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use serde::Serialize;
use time::Date;

use crate::goal_hours::{GoalHoursStatus, TIMING_TIMEOUT, TTL_CURRENT_WEEK, TTL_PAST_WEEK};
use crate::worktime::WorktimeClient;

/// Most days one request may ask for.
pub const MAX_DAYS: i64 = 62;
/// Days asked from r-worktime at the same time.
const PARALLEL: usize = 6;
/// Cached days before old ones are dropped.
const MAX_CACHE_ENTRIES: usize = 1000;

/// Answer of `GET /api/day-hours`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DayHours {
    pub status: GoalHoursStatus,
    /// Minutes per day `JJJJ-MM-TT`; days under one minute are missing.
    pub days: BTreeMap<String, u32>,
    /// Why r-worktime is unavailable (German).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl DayHours {
    pub fn not_configured() -> Self {
        Self {
            status: GoalHoursStatus::NotConfigured,
            days: BTreeMap::new(),
            message: None,
        }
    }

    fn unavailable(message: String) -> Self {
        Self {
            status: GoalHoursStatus::Unavailable,
            days: BTreeMap::new(),
            message: Some(message),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct CacheEntry {
    fetched_at: Instant,
    ttl: Duration,
    minutes: u32,
}

#[derive(Debug, Default)]
struct CacheState {
    /// Key: day and the flame project subtracted.
    entries: HashMap<(Date, Option<String>), CacheEntry>,
    /// Raised by [`DayCache::clear`]: an answer asked before is not stored.
    generation: u64,
}

/// Minutes per day, kept in memory.
#[derive(Debug, Default)]
pub struct DayCache {
    state: Mutex<CacheState>,
}

impl DayCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, CacheState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Forgets every day (e.g. after the settings changed).
    pub fn clear(&self) {
        let mut state = self.lock();
        state.entries.clear();
        state.generation += 1;
    }

    fn get(&self, key: &(Date, Option<String>), now: Instant) -> Option<u32> {
        self.lock()
            .entries
            .get(key)
            .filter(|e| now.duration_since(e.fetched_at) < e.ttl)
            .map(|e| e.minutes)
    }

    fn put(&self, key: (Date, Option<String>), entry: CacheEntry, generation: u64) {
        let mut state = self.lock();
        if state.generation != generation {
            return;
        }
        if state.entries.len() >= MAX_CACHE_ENTRIES {
            let now = Instant::now();
            state
                .entries
                .retain(|_, e| now.duration_since(e.fetched_at) < e.ttl);
            if state.entries.len() >= MAX_CACHE_ENTRIES {
                state.entries.clear();
            }
        }
        state.entries.insert(key, entry);
    }
}

/// The days from `from` to `to` (both included), at most [`MAX_DAYS`];
/// `None` when `to` lies before `from` or the range is longer.
pub fn days_between(from: Date, to: Date) -> Option<Vec<Date>> {
    let span = (to - from).whole_days();
    if !(0..MAX_DAYS).contains(&span) {
        return None;
    }
    let mut days = Vec::new();
    let mut day = from;
    while day <= to {
        days.push(day);
        day = day.next_day()?;
    }
    Some(days)
}

/// Minutes of `days` from r-worktime, less `exclude` (the flame project),
/// asking only for days the cache has no fresh answer for.
pub async fn day_hours(
    client: &WorktimeClient,
    cache: &DayCache,
    days: Vec<Date>,
    today: Date,
    exclude: Option<String>,
) -> DayHours {
    let now = Instant::now();
    let generation = cache.lock().generation;
    let mut known = BTreeMap::new();
    let mut missing = Vec::new();
    for day in days {
        match cache.get(&(day, exclude.clone()), now) {
            Some(minutes) => {
                known.insert(day, minutes);
            }
            None => missing.push(day),
        }
    }
    // A few at a time, in order, so a long range does not flood r-worktime.
    let exclude_ref = exclude.as_deref();
    let ask = stream::iter(missing.clone())
        .map(|day: Date| client.day_minutes(day, exclude_ref))
        .buffered(PARALLEL)
        .collect::<Vec<_>>();
    let answers = match tokio::time::timeout(TIMING_TIMEOUT, ask).await {
        Ok(answers) => answers,
        Err(_) => {
            return DayHours::unavailable("r-worktime hat nicht rechtzeitig geantwortet.".into())
        }
    };
    for (day, answer) in missing.into_iter().zip(answers) {
        let minutes = match answer {
            Ok(minutes) => minutes,
            Err(e) => return DayHours::unavailable(e.to_string()),
        };
        let entry = CacheEntry {
            fetched_at: Instant::now(),
            ttl: if day < today {
                TTL_PAST_WEEK
            } else {
                TTL_CURRENT_WEEK
            },
            minutes,
        };
        cache.put((day, exclude.clone()), entry, generation);
        known.insert(day, minutes);
    }
    DayHours {
        status: GoalHoursStatus::Ok,
        days: known
            .into_iter()
            .filter(|(_, m)| *m > 0)
            .map(|(d, m)| (zunder_core::model::format_date(d), m))
            .collect(),
        message: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn days_between_includes_both_ends_and_has_a_limit() {
        assert_eq!(
            days_between(date!(2026 - 12 - 30), date!(2027 - 01 - 01)),
            Some(vec![
                date!(2026 - 12 - 30),
                date!(2026 - 12 - 31),
                date!(2027 - 01 - 01)
            ])
        );
        assert_eq!(
            days_between(date!(2026 - 12 - 29), date!(2026 - 12 - 29)).map(|d| d.len()),
            Some(1)
        );
        assert_eq!(
            days_between(date!(2026 - 12 - 29), date!(2026 - 12 - 28)),
            None
        );
        let from = date!(2026 - 01 - 01);
        assert_eq!(
            days_between(from, from + time::Duration::days(MAX_DAYS - 1)).map(|d| d.len()),
            Some(MAX_DAYS as usize)
        );
        assert_eq!(
            days_between(from, from + time::Duration::days(MAX_DAYS)),
            None
        );
    }

    #[test]
    fn a_day_asked_before_a_clear_is_not_stored() {
        let cache = DayCache::default();
        let key = (date!(2026 - 12 - 29), None);
        let entry = CacheEntry {
            fetched_at: Instant::now(),
            ttl: TTL_CURRENT_WEEK,
            minutes: 30,
        };
        let before = cache.lock().generation;
        cache.clear();
        cache.put(key.clone(), entry, before);
        assert_eq!(cache.get(&key, Instant::now()), None);
        let now = cache.lock().generation;
        cache.put(key.clone(), entry, now);
        assert_eq!(cache.get(&key, Instant::now()), Some(30));
    }
}
