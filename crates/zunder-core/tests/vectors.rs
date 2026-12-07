//! Runs the shared test vectors in `tests/vectors/*.json` (contract section
//! 2.6). The same files are consumed by the TypeScript client tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use time::{Date, Month, OffsetDateTime, UtcOffset, Weekday};
use zunder_core::balance::week_balance;
use zunder_core::defer;
use zunder_core::ids::Id;
use zunder_core::model::{
    format_date, format_rfc3339, parse_plain_date, parse_rfc3339, Due, Recurrence,
};
use zunder_core::planning::{done_log, goal_done_by_week, goal_input, today_list};
use zunder_core::recurrence::{next_occurrence, LocalZone};
use zunder_core::{validate_push, Hlc, IsoWeek, Op, State};

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Vector {
    Merge {
        name: String,
        ops: Vec<Op>,
        expected: BTreeMap<String, Map<String, Value>>,
    },
    HlcOrder {
        name: String,
        sorted: Vec<String>,
    },
    /// `state` is merged first, then `push` is validated at `now_ms`.
    /// `expected_rejected` maps each rejected entity ID to the code of its
    /// cause (the first rejection that is not `entity_rejected`); every
    /// operation of such an entity must be rejected, all others accepted.
    Validate {
        name: String,
        now_ms: u64,
        state: Vec<Op>,
        push: Vec<Op>,
        expected_rejected: BTreeMap<String, String>,
    },
    /// `state` is merged, then the balance of `week` in `time_zone` must
    /// equal `expected` (shape of `zunder_core::balance::WeekBalance`).
    WeekBalance {
        name: String,
        time_zone: String,
        week: IsoWeek,
        state: Vec<Op>,
        expected: Value,
    },
    /// Calendar of follow-up instances (contract 3.1) in `time_zone`: per
    /// case, `zunder_core::recurrence::next_occurrence` must give
    /// `expected`.
    NextOccurrence {
        name: String,
        time_zone: String,
        cases: Vec<OccurrenceCase>,
    },
    /// Heute als Reihenfolge (design 5.1/5.2). Planning vectors share one
    /// shape: `time_zone` (only Europe/Berlin is modelled) and `cases`, each
    /// with a `description`, its own `state` (merged in every op
    /// permutation), the kind's inputs and `expected` in the serialized
    /// shape of the result. Here: `today` (`JJJJ-MM-TT`, the local date);
    /// `expected` is `zunder_core::planning::TodayList`.
    TodayList {
        name: String,
        time_zone: String,
        cases: Vec<TodayCase>,
    },
    /// Input pro Ziel und Woche (design 6.1), shape as `TodayList`. Inputs:
    /// `week` (ISO week) and `now` (RFC 3339, the end of a running flame);
    /// `expected` is `zunder_core::planning::WeekGoalInput`.
    GoalInput {
        name: String,
        time_zone: String,
        cases: Vec<GoalInputCase>,
    },
    /// Logbuch „Erledigt“ (design 7), shape as `TodayList`. Inputs: `from`
    /// and `to` (`JJJJ-MM-TT`, both included) and `now` (RFC 3339);
    /// `expected` is the list of `zunder_core::planning::LogDay`.
    DoneLog {
        name: String,
        time_zone: String,
        cases: Vec<DoneLogCase>,
    },
    /// „Heute nicht“ (design 5.3): per case the task `task_id` of `state`
    /// (merged in every op permutation) is put off to `day`; `expected` is
    /// `zunder_core::defer::plan` as new values (`due`, `remind_at`,
    /// `planned_on`, null = stays) and `deferrals`, or null when nothing
    /// moves.
    Defer {
        name: String,
        cases: Vec<DeferCase>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeferCase {
    description: String,
    day: String,
    task_id: String,
    state: Vec<Op>,
    expected: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TodayCase {
    description: String,
    today: String,
    state: Vec<Op>,
    expected: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GoalInputCase {
    description: String,
    now: String,
    week: IsoWeek,
    state: Vec<Op>,
    expected: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DoneLogCase {
    description: String,
    now: String,
    from: String,
    to: String,
    state: Vec<Op>,
    expected: Value,
}

/// Runs a planning vector: every case in every op permutation of its state.
fn check_planning<C>(
    name: &str,
    file_name: &str,
    time_zone: &str,
    cases: &[C],
    parts: impl Fn(&C) -> (&str, &[Op], &Value),
    run: impl Fn(&C, &State) -> Value,
) {
    assert!(
        file_name.contains(name),
        "{file_name}: name {name:?} does not match"
    );
    assert_eq!(
        time_zone, "Europe/Berlin",
        "{name}: only Europe/Berlin is modelled"
    );
    assert!(!cases.is_empty(), "{name}: no cases");
    for case in cases {
        let (description, ops, expected) = parts(case);
        assert!(!ops.is_empty(), "{name}, case {description:?}: no ops");
        for (label, perm) in permutations(ops) {
            let merged = State::from_ops(&perm);
            assert_eq!(
                &run(case, &merged),
                expected,
                "vector {name}, case {description:?}, order: {label}"
            );
        }
    }
}

fn date_input(s: &str, what: &str) -> Date {
    parse_plain_date(s).unwrap_or_else(|| panic!("bad {what} {s:?}"))
}

fn instant_input(s: &str) -> OffsetDateTime {
    parse_rfc3339(s).unwrap_or_else(|| panic!("bad now {s:?}"))
}

/// One completed instance of a series. `today` is the server's local date
/// when it handles the push; `expected` is `{"due", "remind_at",
/// "recurrence"}` of the next instance (`remind_at` null without a
/// reminder), or `null` when the server creates none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OccurrenceCase {
    description: String,
    recurrence: Recurrence,
    due: Due,
    #[serde(default)]
    remind_at: Option<String>,
    completed_at: String,
    today: String,
    expected: Value,
}

impl OccurrenceCase {
    /// The next instance in the wire form of `expected`.
    fn run(&self, zone: &impl LocalZone) -> Value {
        let remind_at = self.remind_at.as_deref().map(|s| {
            parse_rfc3339(s).unwrap_or_else(|| panic!("{}: bad remind_at {s:?}", self.description))
        });
        let completed_at = parse_rfc3339(&self.completed_at)
            .unwrap_or_else(|| panic!("{}: bad completed_at", self.description));
        let today = parse_plain_date(&self.today)
            .unwrap_or_else(|| panic!("{}: bad today", self.description));
        match next_occurrence(
            &self.recurrence,
            self.due,
            remind_at,
            completed_at,
            today,
            zone,
        ) {
            None => Value::Null,
            Some(next) => json!({
                "due": next.due,
                "remind_at": next.remind_at.map(format_rfc3339),
                "recurrence": next.recurrence,
            }),
        }
    }
}

/// Europe/Berlin without a time zone database: CET, and CEST from the last
/// Sunday of March to the last Sunday of October, 01:00 UTC each (EU rule
/// since 1996).
struct Berlin;

impl Berlin {
    fn last_sunday(year: i32, month: Month) -> OffsetDateTime {
        let mut day = Date::from_calendar_date(year, month, month.length(year)).unwrap();
        while day.weekday() != Weekday::Sunday {
            day = day.previous_day().unwrap();
        }
        day.with_hms(1, 0, 0).unwrap().assume_utc()
    }
}

impl LocalZone for Berlin {
    fn offset_at(&self, instant: OffsetDateTime) -> UtcOffset {
        let year = instant.to_offset(UtcOffset::UTC).year();
        let summer = Self::last_sunday(year, Month::March) <= instant
            && instant < Self::last_sunday(year, Month::October);
        UtcOffset::from_hms(if summer { 2 } else { 1 }, 0, 0).unwrap()
    }
}

fn vector_files() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
}

fn load(path: &Path) -> Vector {
    let raw = fs::read_to_string(path).unwrap();
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Winning values per entity in the `expected` shape of the vectors.
fn materialize(state: &State) -> BTreeMap<String, Map<String, Value>> {
    state
        .entities()
        .map(|e| {
            let fields = e
                .fields()
                .iter()
                .map(|(name, entry)| (name.clone(), entry.value.clone()))
                .collect();
            (format!("{}/{}", e.kind(), e.id()), fields)
        })
        .collect()
}

/// Deterministic pseudo-random permutations (no external RNG needed).
fn shuffled(ops: &[Op], seed: u64) -> Vec<Op> {
    let mut out = ops.to_vec();
    let mut x = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    for i in (1..out.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let j = (x % (i as u64 + 1)) as usize;
        out.swap(i, j);
    }
    out
}

fn permutations(ops: &[Op]) -> Vec<(String, Vec<Op>)> {
    let mut perms = vec![
        ("as listed".to_owned(), ops.to_vec()),
        ("reversed".to_owned(), ops.iter().rev().cloned().collect()),
    ];
    let mut by_hlc = ops.to_vec();
    by_hlc.sort_by(|a, b| a.hlc.cmp(&b.hlc).then(a.op_id.cmp(&b.op_id)));
    perms.push(("ascending hlc".to_owned(), by_hlc.clone()));
    by_hlc.reverse();
    perms.push(("descending hlc".to_owned(), by_hlc));
    for k in 1..ops.len() {
        let mut rotated = ops.to_vec();
        rotated.rotate_left(k);
        perms.push((format!("rotated by {k}"), rotated));
    }
    for seed in 0..25 {
        perms.push((format!("shuffle seed {seed}"), shuffled(ops, seed)));
    }
    let mut doubled = ops.to_vec();
    doubled.extend(shuffled(ops, 99));
    perms.push(("all ops twice".to_owned(), doubled));
    perms
}

#[test]
fn shared_vectors() {
    let files = vector_files();
    let mut merge_count = 0;
    let mut hlc_count = 0;
    let mut validate_count = 0;
    let mut balance_count = 0;
    let mut occurrence_count = 0;
    let mut planning_count = 0;
    let mut defer_count = 0;
    for path in &files {
        let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
        match load(path) {
            Vector::Merge {
                name,
                ops,
                expected,
            } => {
                merge_count += 1;
                assert!(
                    file_name.contains(&name),
                    "{file_name}: name {name:?} does not match"
                );
                assert!(!ops.is_empty(), "{name}: no ops");
                for (label, perm) in permutations(&ops) {
                    let state = State::from_ops(&perm);
                    assert_eq!(
                        materialize(&state),
                        expected,
                        "vector {name}, order: {label}"
                    );
                }
                // Snapshot round trip yields the same winners.
                let state = State::from_ops(&ops);
                let restored = State::from_snapshot(&state.to_snapshot());
                assert_eq!(materialize(&restored), expected, "vector {name}: snapshot");
            }
            Vector::Validate {
                name,
                now_ms,
                state,
                push,
                expected_rejected,
            } => {
                validate_count += 1;
                assert!(
                    file_name.contains(&name),
                    "{file_name}: name {name:?} does not match"
                );
                let state = State::from_ops(&state);
                let outcome = validate_push(&state, &push, now_ms);
                let mut causes: BTreeMap<String, String> = BTreeMap::new();
                for r in &outcome.rejected {
                    let op = push.iter().find(|o| o.op_id == r.op_id).unwrap();
                    let code = r.code.as_str();
                    if code != "entity_rejected" {
                        causes
                            .entry(op.entity_id.to_string())
                            .or_insert_with(|| code.to_owned());
                    }
                }
                assert_eq!(causes, expected_rejected, "vector {name}: {outcome:?}");
                for op in &push {
                    let rejected = outcome.rejected.iter().any(|r| r.op_id == op.op_id);
                    assert_eq!(
                        rejected,
                        expected_rejected.contains_key(&op.entity_id.to_string()),
                        "vector {name}: op {} ({})",
                        op.op_id,
                        op.field
                    );
                }
            }
            Vector::WeekBalance {
                name,
                time_zone,
                week,
                state,
                expected,
            } => {
                balance_count += 1;
                assert!(
                    file_name.contains(&name),
                    "{file_name}: name {name:?} does not match"
                );
                assert_eq!(
                    time_zone, "Europe/Berlin",
                    "{name}: only Europe/Berlin is modelled"
                );
                for (label, perm) in permutations(&state) {
                    let merged = State::from_ops(&perm);
                    let balance =
                        serde_json::to_value(week_balance(&merged, week, &Berlin)).unwrap();
                    assert_eq!(balance, expected, "vector {name}, order: {label}");
                }
            }
            Vector::NextOccurrence {
                name,
                time_zone,
                cases,
            } => {
                occurrence_count += 1;
                assert!(
                    file_name.contains(&name),
                    "{file_name}: name {name:?} does not match"
                );
                assert_eq!(
                    time_zone, "Europe/Berlin",
                    "{name}: only Europe/Berlin is modelled"
                );
                assert!(!cases.is_empty(), "{name}: no cases");
                for case in &cases {
                    assert_eq!(
                        case.run(&Berlin),
                        case.expected,
                        "vector {name}, case {:?}",
                        case.description
                    );
                }
            }
            Vector::TodayList {
                name,
                time_zone,
                cases,
            } => {
                planning_count += 1;
                check_planning(
                    &name,
                    &file_name,
                    &time_zone,
                    &cases,
                    |c| (c.description.as_str(), c.state.as_slice(), &c.expected),
                    |c, state| {
                        let today = date_input(&c.today, "today");
                        serde_json::to_value(today_list(state, today, &Berlin)).unwrap()
                    },
                );
            }
            Vector::GoalInput {
                name,
                time_zone,
                cases,
            } => {
                planning_count += 1;
                check_planning(
                    &name,
                    &file_name,
                    &time_zone,
                    &cases,
                    |c| (c.description.as_str(), c.state.as_slice(), &c.expected),
                    |c, state| {
                        let now = instant_input(&c.now);
                        let input = goal_input(state, c.week, &Berlin, now);
                        // goal_done_by_week counts by the same rule for every week
                        let by_week = goal_done_by_week(state, &Berlin);
                        for row in &input.goals {
                            let done = by_week
                                .get(&row.goal_id)
                                .and_then(|weeks| weeks.get(&c.week))
                                .copied()
                                .unwrap_or(0);
                            assert_eq!(done, row.done, "goal_done_by_week: {}", c.description);
                        }
                        serde_json::to_value(input).unwrap()
                    },
                );
            }
            Vector::DoneLog {
                name,
                time_zone,
                cases,
            } => {
                planning_count += 1;
                check_planning(
                    &name,
                    &file_name,
                    &time_zone,
                    &cases,
                    |c| (c.description.as_str(), c.state.as_slice(), &c.expected),
                    |c, state| {
                        let from = date_input(&c.from, "from");
                        let to = date_input(&c.to, "to");
                        let now = instant_input(&c.now);
                        serde_json::to_value(done_log(state, from, to, &Berlin, now)).unwrap()
                    },
                );
            }
            Vector::Defer { name, cases } => {
                defer_count += 1;
                assert!(
                    file_name.contains(&name),
                    "{file_name}: name {name:?} does not match"
                );
                assert!(!cases.is_empty(), "{name}: no cases");
                for case in &cases {
                    let day = date_input(&case.day, "day");
                    let id = Id::parse(&case.task_id).expect("task_id is an ID");
                    for (label, perm) in permutations(&case.state) {
                        let task = State::from_ops(&perm).task(id).expect("task in state");
                        let got = defer::plan(&task, day).map(|d| {
                            json!({
                                "due": d.due.map(|due| due.to_wire()),
                                "remind_at": d.remind_at.map(format_rfc3339),
                                "planned_on": d.planned_on.map(format_date),
                                "deferrals": d.deferrals,
                            })
                        });
                        assert_eq!(
                            got.unwrap_or(Value::Null),
                            case.expected,
                            "vector {name}, case {:?}, order: {label}",
                            case.description
                        );
                    }
                }
            }
            Vector::HlcOrder { name, sorted } => {
                hlc_count += 1;
                assert!(
                    file_name.contains(&name),
                    "{file_name}: name {name:?} does not match"
                );
                let parsed: Vec<Hlc> = sorted
                    .iter()
                    .map(|s| Hlc::parse(s).unwrap_or_else(|e| panic!("{name}: {e}")))
                    .collect();
                for (s, h) in sorted.iter().zip(&parsed) {
                    assert_eq!(&h.to_string(), s, "{name}: format round trip");
                }
                for i in 0..parsed.len() {
                    for j in i + 1..parsed.len() {
                        assert!(
                            parsed[i] < parsed[j],
                            "{name}: {} !< {}",
                            sorted[i],
                            sorted[j]
                        );
                        assert!(sorted[i] < sorted[j], "{name}: string order");
                    }
                }
            }
        }
    }
    assert!(
        merge_count >= 10,
        "expected at least 10 merge vectors, found {merge_count}"
    );
    assert!(hlc_count >= 1, "expected at least one hlc_order vector");
    assert!(
        balance_count >= 1,
        "expected at least one week_balance vector"
    );
    assert!(
        occurrence_count >= 1,
        "expected at least one next_occurrence vector"
    );
    assert!(
        planning_count >= 3,
        "expected today_list, goal_input and done_log vectors, found {planning_count}"
    );
    assert!(defer_count >= 1, "expected at least one defer vector");
    assert!(
        validate_count >= 10,
        "expected at least 10 validate vectors, found {validate_count}"
    );
}
