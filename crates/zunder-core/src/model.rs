//! Typed domain model: field names, enums, value types, typed entity views
//! and field-level value validation (contract section 2.4).

use std::fmt;
use std::str::FromStr;

use crate::ids::Id;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Date, OffsetDateTime, Weekday};

use crate::op::EntityKind;
use crate::validate::RejectCode;

/// Field names per entity kind.
pub mod fields {
    use crate::op::EntityKind;

    /// Tombstone field, shared by all kinds.
    pub const DELETED: &str = "deleted";

    pub mod area {
        pub const NAME: &str = "name";
        pub const STATE: &str = "state";
        pub const VAULT_PATH: &str = "vault_path";
        pub const DELETED: &str = super::DELETED;
        pub const ALL: &[&str] = &[NAME, STATE, VAULT_PATH, DELETED];
        pub const REQUIRED: &[&str] = &[NAME];
    }

    pub mod project {
        pub const NAME: &str = "name";
        pub const AREA_ID: &str = "area_id";
        pub const STATUS: &str = "status";
        pub const KIND: &str = "kind";
        pub const REPO: &str = "repo";
        pub const DESCRIPTION: &str = "description";
        pub const VIEW: &str = "view";
        /// Prefix of the task references (`ZUN` → `ZUN-42`), unique among
        /// live projects.
        pub const KEY: &str = "key";
        pub const DELETED: &str = super::DELETED;
        pub const ALL: &[&str] = &[
            NAME,
            AREA_ID,
            STATUS,
            KIND,
            REPO,
            DESCRIPTION,
            VIEW,
            KEY,
            DELETED,
        ];
        pub const REQUIRED: &[&str] = &[NAME, AREA_ID];
    }

    pub mod task {
        pub const TITLE: &str = "title";
        pub const DESCRIPTION: &str = "description";
        pub const TYPE: &str = "type";
        pub const STATUS: &str = "status";
        pub const LOCATION: &str = "location";
        pub const PARENT_ID: &str = "parent_id";
        pub const DUE: &str = "due";
        pub const REMIND_AT: &str = "remind_at";
        pub const VAULT_LINKS: &str = "vault_links";
        pub const LINKS: &str = "links";
        pub const PHOENIX: &str = "phoenix";
        pub const CLAIMED_BY: &str = "claimed_by";
        pub const CLAIM_EXPIRES_AT: &str = "claim_expires_at";
        pub const PLAN: &str = "plan";
        pub const BRANCH: &str = "branch";
        pub const PR_URL: &str = "pr_url";
        /// Further PRs of the task, e.g. in other repos (list of http(s)
        /// URLs, see [`crate::model::MAX_TASK_PR_URLS`]); `pr_url` stays the
        /// main PR.
        pub const PR_URLS: &str = "pr_urls";
        pub const SESSION_URL: &str = "session_url";
        pub const ASK_SUMMARY: &str = "ask_summary";
        pub const TIMING_REF: &str = "timing_ref";
        pub const FLAME_STARTED_AT: &str = "flame_started_at";
        pub const FLAME_ENDED_AT: &str = "flame_ended_at";
        pub const CLICKUP_ID: &str = "clickup_id";
        pub const RANK: &str = "rank";
        /// When the owner decided to leave the task without a due date on
        /// purpose ("bewusst undatiert"); unset = no decision.
        pub const UNDATED_ACK: &str = "undated_ack";
        /// Recurrence of the task (see [`crate::model::Recurrence`]); unset =
        /// not recurring.
        pub const RECURRENCE: &str = "recurrence";
        /// ID of the previous instance of the series. Written only by the
        /// server when it creates the next instance; a soft reference.
        pub const RECURRENCE_PREV: &str = "recurrence_prev";
        /// Tasks that have to be finished before this one (IDs). The reverse
        /// direction ("blocks") is derived, not stored.
        pub const BLOCKED_BY: &str = "blocked_by";
        /// Weight of the task for the owner (Covey quadrant, see
        /// [`crate::model::Weight`]); unset = not weighed.
        pub const WEIGHT: &str = "weight";
        /// Whom the task is for (see [`crate::model::ForWhom`]); unset = not
        /// stated.
        pub const FOR_WHOM: &str = "for_whom";
        /// How often the task was put off with "Heute nicht"; unset = never.
        pub const DEFERRALS: &str = "deferrals";
        /// Who has the decision right now (a name, e.g. after handing a
        /// Rauch task back); unset = nobody is waited for. Status follows it
        /// like a blocker (see [`crate::blocking`]).
        pub const WAITING_ON: &str = "waiting_on";
        /// The goal the task serves (ID); a soft reference that must name a
        /// live goal when written, and may dangle once the goal is deleted.
        pub const GOAL_ID: &str = "goal_id";
        /// The day the task is planned for ("Heute"), `YYYY-MM-DD`; unset =
        /// not planned.
        pub const PLANNED_ON: &str = "planned_on";
        /// Order among the tasks of the same planned day (a rank text like
        /// [`RANK`]).
        pub const DAY_RANK: &str = "day_rank";
        /// Finished flames of the task (list of
        /// [`crate::model::FlameInterval`]). Written only by the server when
        /// a flame ends.
        pub const FLAME_LOG: &str = "flame_log";
        /// Human-readable reference (`ZUN-42`). Assigned once by the server,
        /// never changed afterwards (see [`crate::numbering`]).
        pub const REF: &str = "ref";
        /// Which client created the task, as a display name („Zunder“,
        /// „Claude“, an intake channel). Written once by the server from the
        /// first operation of the task, never changed afterwards.
        pub const SOURCE: &str = "source";
        pub const DELETED: &str = super::DELETED;
        pub const ALL: &[&str] = &[
            TITLE,
            DESCRIPTION,
            TYPE,
            STATUS,
            LOCATION,
            PARENT_ID,
            DUE,
            REMIND_AT,
            VAULT_LINKS,
            LINKS,
            PHOENIX,
            CLAIMED_BY,
            CLAIM_EXPIRES_AT,
            PLAN,
            BRANCH,
            PR_URL,
            PR_URLS,
            SESSION_URL,
            ASK_SUMMARY,
            TIMING_REF,
            FLAME_STARTED_AT,
            FLAME_ENDED_AT,
            CLICKUP_ID,
            RANK,
            UNDATED_ACK,
            RECURRENCE,
            RECURRENCE_PREV,
            BLOCKED_BY,
            WEIGHT,
            FOR_WHOM,
            DEFERRALS,
            WAITING_ON,
            GOAL_ID,
            PLANNED_ON,
            DAY_RANK,
            FLAME_LOG,
            REF,
            SOURCE,
            DELETED,
        ];
        pub const REQUIRED: &[&str] = &[TITLE];
    }

    pub mod comment {
        /// The task the comment belongs to.
        pub const TASK_ID: &str = "task_id";
        /// Markdown text, not empty.
        pub const BODY: &str = "body";
        /// Who wrote it (agent or tool name); unset = the owner.
        pub const AUTHOR: &str = "author";
        /// Structured question (JSON, see [`crate::ask::Ask`]); unset = plain text.
        pub const ASK: &str = "ask";
        /// Structured answer (JSON, see [`crate::ask::Answers`]).
        pub const ANSWERS: &str = "answers";
        pub const DELETED: &str = super::DELETED;
        pub const ALL: &[&str] = &[TASK_ID, BODY, AUTHOR, ASK, ANSWERS, DELETED];
        pub const REQUIRED: &[&str] = &[TASK_ID, BODY];
    }

    pub mod goal {
        pub const NAME: &str = "name";
        /// A single emoji (or short symbol) shown beside the name.
        pub const EMOJI: &str = "emoji";
        /// The lead figure in words, e.g. "1 visibility move per week" or "3x, 2x in travel weeks; 15 min count in full".
        pub const LEAD: &str = "lead";
        /// Moves per week for the quiet check mark (1-99); exceptions only in `lead`.
        pub const LEAD_PER_WEEK: &str = "lead_per_week";
        /// Name of the Feuersturm, e.g. "Feuersturm 2026-Q4".
        pub const STORM: &str = "storm";
        /// First day of the goal (`YYYY-MM-DD`).
        pub const STARTS_ON: &str = "starts_on";
        /// Last day of the goal (`YYYY-MM-DD`).
        pub const ENDS_ON: &str = "ends_on";
        pub const STATE: &str = "state";
        pub const RANK: &str = "rank";
        /// Projects whose time entries count for the goal (without their
        /// child projects): Timing self links `/projects/<digits>` or
        /// r-worktime paths `Arbeit ▸ Kunde`, see [`super::super::is_timing_project_ref`].
        pub const TIMING_PROJECTS: &str = "timing_projects";
        pub const DELETED: &str = super::DELETED;
        pub const ALL: &[&str] = &[
            NAME,
            EMOJI,
            LEAD,
            LEAD_PER_WEEK,
            STORM,
            STARTS_ON,
            ENDS_ON,
            STATE,
            RANK,
            TIMING_PROJECTS,
            DELETED,
        ];
        pub const REQUIRED: &[&str] = &[NAME];
    }

    /// All known fields of an entity kind.
    pub fn all(kind: EntityKind) -> &'static [&'static str] {
        match kind {
            EntityKind::Area => area::ALL,
            EntityKind::Project => project::ALL,
            EntityKind::Task => task::ALL,
            EntityKind::Comment => comment::ALL,
            EntityKind::Goal => goal::ALL,
        }
    }

    /// Fields every live entity of this kind must have.
    pub fn required(kind: EntityKind) -> &'static [&'static str] {
        match kind {
            EntityKind::Area => area::REQUIRED,
            EntityKind::Project => project::REQUIRED,
            EntityKind::Task => task::REQUIRED,
            EntityKind::Comment => comment::REQUIRED,
            EntityKind::Goal => goal::REQUIRED,
        }
    }

    pub fn is_known(kind: EntityKind, field: &str) -> bool {
        all(kind).contains(&field)
    }
}

/// Maximum length (in characters) of task titles and area/project names.
pub const MAX_TITLE_CHARS: usize = 500;
/// Maximum length of a task's `ask_summary` (one line).
pub const MAX_ASK_SUMMARY_CHARS: usize = 120;

/// Maximum number of entries in a task's `blocked_by`.
pub const MAX_BLOCKED_BY: usize = 100;

/// Most entries in a task's `pr_urls`.
pub const MAX_TASK_PR_URLS: usize = 20;
/// Most entries in `flame_log` of one task.
pub const MAX_FLAME_LOG: usize = 1000;

macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        $name:ident, default = $default:ident {
            $($variant:ident => $code:literal, $label:literal;)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(
                #[doc = $label]
                #[serde(rename = $code)]
                $variant,
            )+
        }

        impl Default for $name {
            fn default() -> Self {
                $name::$default
            }
        }

        impl $name {
            /// All values in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The wire code (English, as in the contract).
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $code),+ }
            }

            /// German label for the UI and messages.
            pub fn label_de(self) -> &'static str {
                match self { $($name::$variant => $label),+ }
            }

            /// All wire codes, e.g. for JSON schemas.
            pub fn codes() -> Vec<&'static str> {
                Self::ALL.iter().map(|v| v.as_str()).collect()
            }
        }

        impl From<$name> for Value {
            fn from(v: $name) -> Value {
                Value::String(v.as_str().to_owned())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownCode;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($code => Ok($name::$variant),)+
                    other => Err(UnknownCode(other.to_owned())),
                }
            }
        }
    };
}

/// Error for an unknown enum code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown code {0:?}")]
pub struct UnknownCode(pub String);

string_enum! {
    /// Task type. `bug` and `feature` are only allowed in dev projects.
    TaskType, default = Aufgabe {
        Aufgabe => "aufgabe", "Aufgabe";
        Bug => "bug", "Bug";
        Feature => "feature", "Feature";
    }
}

string_enum! {
    /// Task status. `feedback` and `review` are only allowed in dev
    /// projects: `feedback` means an agent waits on the owner's answer
    /// (a question, an approval), `review` that a PR waits for review.
    TaskStatus, default = Open {
        Open => "open", "offen";
        InProgress => "in_progress", "in Arbeit";
        Feedback => "feedback", "Rückfrage";
        Review => "review", "Review";
        Blocked => "blocked", "blockiert";
        Done => "done", "erledigt";
        Dropped => "dropped", "verworfen";
    }
}

string_enum! {
    /// Area state.
    AreaState, default = Active {
        Active => "active", "aktiv";
        Archived => "archived", "archiviert";
    }
}

string_enum! {
    /// Project status.
    ProjectStatus, default = Active {
        Active => "active", "aktiv";
        Paused => "paused", "pausiert";
        Completed => "completed", "abgeschlossen";
    }
}

string_enum! {
    /// Project kind.
    ProjectKind, default = Standard {
        Standard => "standard", "Standard";
        Dev => "dev", "Dev";
    }
}

string_enum! {
    /// Default presentation of a project.
    ProjectView, default = List {
        List => "list", "Liste";
        Board => "board", "Board";
    }
}

string_enum! {
    /// Role of a task in the Phönix system.
    PhoenixRole, default = FeuerSchritt {
        FeuerSchritt => "feuer_schritt", "Feuer-Schritt";
        Flamme => "flamme", "Flamme";
    }
}

string_enum! {
    /// Weight of a task for the owner, after Covey's quadrants: what matters
    /// and what only feels urgent.
    Weight, default = Glut {
        Brand => "brand", "Brand";
        Glut => "glut", "Glut";
        Rauch => "rauch", "Rauch";
        Asche => "asche", "Asche";
    }
}

string_enum! {
    /// Whom a task is for: only the owner, the partnership or household, or
    /// others (a promise someone waits for).
    ForWhom, default = Mich {
        Mich => "mich", "für mich";
        Uns => "uns", "für uns";
        Andere => "andere", "für andere";
    }
}

string_enum! {
    /// State of a goal.
    GoalState, default = Active {
        Active => "active", "aktiv";
        Closed => "closed", "abgeschlossen";
    }
}

/// Highest value of a goal's `lead_per_week`.
pub const MAX_LEAD_PER_WEEK: u64 = 99;

/// Most Timing projects one goal may name.
pub const MAX_TIMING_PROJECTS: usize = 50;

/// Separator of r-worktime project paths, with the spaces r-worktime writes.
pub const PROJECT_PATH_SEPARATOR: &str = " ▸ ";

/// Longest r-worktime project path.
pub const MAX_PROJECT_PATH_CHARS: usize = 500;

/// Whether `s` is a project reference of a goal: a Timing self link
/// `/projects/<digits>` or an r-worktime path in the form r-worktime writes
/// it (see [`worktime_project_path`]).
pub fn is_timing_project_ref(s: &str) -> bool {
    s.strip_prefix("/projects/")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        || worktime_project_path(s).as_deref() == Some(s)
}

/// An r-worktime project path as r-worktime writes it: segments trimmed and
/// joined with ` ▸ `. `None` when empty, too long, with control characters
/// or starting with `/` (that is a Timing self link).
pub fn worktime_project_path(s: &str) -> Option<String> {
    let path = s
        .split('▸')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join(PROJECT_PATH_SEPARATOR);
    (!path.is_empty()
        && !path.starts_with('/')
        && path.chars().count() <= MAX_PROJECT_PATH_CHARS
        && !path.chars().any(char::is_control))
    .then_some(path)
}

/// Highest value of a task's `deferrals`.
pub const MAX_DEFERRALS: u64 = 9999;

impl TaskType {
    /// Whether this type is only allowed in dev projects.
    pub fn is_dev_only(self) -> bool {
        matches!(self, TaskType::Bug | TaskType::Feature)
    }
}

impl TaskStatus {
    /// Whether this status is only allowed in dev projects.
    pub fn is_dev_only(self) -> bool {
        matches!(self, TaskStatus::Feedback | TaskStatus::Review)
    }

    /// `done` or `dropped`.
    pub fn is_closed(self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::Dropped)
    }
}

impl ProjectView {
    /// Default view when none is set: `board` for dev projects, else `list`.
    pub fn default_for(kind: ProjectKind) -> Self {
        match kind {
            ProjectKind::Dev => ProjectView::Board,
            ProjectKind::Standard => ProjectView::List,
        }
    }
}

/// Where a task lives. Serialized as `{"kind":"inbox"}`,
/// `{"kind":"area","id":"…"}` etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", try_from = "RawLocation")]
pub enum Location {
    #[default]
    Inbox,
    Loose,
    Area {
        id: Id,
    },
    Project {
        id: Id,
    },
}

/// Strict wire form of [`Location`]: exactly `kind` plus `id` for area and
/// project (internally tagged enums cannot reject unknown keys on unit
/// variants).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLocation {
    kind: String,
    #[serde(default)]
    id: Option<Id>,
}

impl TryFrom<RawLocation> for Location {
    type Error = String;
    fn try_from(raw: RawLocation) -> Result<Self, Self::Error> {
        match (raw.kind.as_str(), raw.id) {
            ("inbox", None) => Ok(Location::Inbox),
            ("loose", None) => Ok(Location::Loose),
            ("area", Some(id)) => Ok(Location::Area { id }),
            ("project", Some(id)) => Ok(Location::Project { id }),
            (kind, _) => Err(format!("invalid location of kind {kind:?}")),
        }
    }
}

impl Location {
    pub fn to_value(self) -> Value {
        serde_json::to_value(self).expect("location serializes")
    }

    /// The referenced entity, if any.
    pub fn target(self) -> Option<(EntityKind, Id)> {
        match self {
            Location::Inbox | Location::Loose => None,
            Location::Area { id } => Some((EntityKind::Area, id)),
            Location::Project { id } => Some((EntityKind::Project, id)),
        }
    }
}

impl From<Location> for Value {
    fn from(l: Location) -> Value {
        l.to_value()
    }
}

/// Due date: a calendar date (`YYYY-MM-DD`) or an RFC 3339 timestamp with
/// offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Due {
    Date(Date),
    DateTime(OffsetDateTime),
}

impl Due {
    /// Parses `YYYY-MM-DD` or RFC 3339.
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(date) = parse_plain_date(s) {
            return Some(Due::Date(date));
        }
        parse_rfc3339(s).map(Due::DateTime)
    }

    /// The calendar date (for timestamps: in their own offset).
    pub fn date(&self) -> Date {
        match self {
            Due::Date(d) => *d,
            Due::DateTime(dt) => dt.date(),
        }
    }

    /// Wire string (`YYYY-MM-DD` or RFC 3339).
    pub fn to_wire(&self) -> String {
        match self {
            Due::Date(d) => format_date(*d),
            Due::DateTime(dt) => dt.format(&Rfc3339).expect("valid timestamp formats"),
        }
    }
}

impl From<Due> for Value {
    fn from(d: Due) -> Value {
        Value::String(d.to_wire())
    }
}

impl Serialize for Due {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_wire())
    }
}

impl<'de> Deserialize<'de> for Due {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Due::parse(&s).ok_or_else(|| de::Error::custom(format!("invalid due date {s:?}")))
    }
}

/// ISO week identifier of a "Feuer", e.g. `2026-W45`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IsoWeek {
    year: i32,
    week: u8,
}

impl IsoWeek {
    /// Validates year and week (week 53 only exists in some years).
    pub fn new(year: i32, week: u8) -> Option<Self> {
        if !(0..=9999).contains(&year) {
            return None;
        }
        Date::from_iso_week_date(year, week, Weekday::Monday).ok()?;
        Some(Self { year, week })
    }

    /// The ISO week containing `date`.
    pub fn of(date: Date) -> Self {
        let (year, week, _) = date.to_iso_week_date();
        Self { year, week }
    }

    pub fn year(self) -> i32 {
        self.year
    }

    pub fn week(self) -> u8 {
        self.week
    }

    /// Monday of this week.
    pub fn monday(self) -> Date {
        Date::from_iso_week_date(self.year, self.week, Weekday::Monday)
            .expect("validated on construction")
    }

    /// Strictly parses `YYYY-Www`.
    pub fn parse(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        if b.len() != 8 || b[4] != b'-' || b[5] != b'W' {
            return None;
        }
        if !b[..4].iter().chain(&b[6..]).all(u8::is_ascii_digit) {
            return None;
        }
        Self::new(s[..4].parse().ok()?, s[6..].parse().ok()?)
    }
}

impl fmt::Display for IsoWeek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-W{:02}", self.year, self.week)
    }
}

impl FromStr for IsoWeek {
    type Err = UnknownCode;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or_else(|| UnknownCode(s.to_owned()))
    }
}

impl Serialize for IsoWeek {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for IsoWeek {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        IsoWeek::parse(&s).ok_or_else(|| de::Error::custom(format!("invalid ISO week {s:?}")))
    }
}

/// Phönix marker of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phoenix {
    pub role: PhoenixRole,
    pub fire: IsoWeek,
}

impl From<Phoenix> for Value {
    fn from(p: Phoenix) -> Value {
        serde_json::to_value(p).expect("phoenix serializes")
    }
}

/// Highest `every` of a recurrence.
pub const MAX_RECURRENCE_EVERY: u16 = 999;

string_enum! {
    /// Unit of a recurrence interval.
    RecurrenceUnit, default = Day {
        Day => "day", "Tag";
        Week => "week", "Woche";
        Month => "month", "Monat";
        Year => "year", "Jahr";
    }
}

string_enum! {
    /// Anchor of a recurrence: the due date (fixed calendar) or the
    /// completion (n units after it was finished).
    RecurrenceFrom, default = Due {
        Due => "due", "ab Fälligkeit";
        Done => "done", "nach Erledigung";
    }
}

string_enum! {
    /// Day of the week in a weekly recurrence.
    WeekdayCode, default = Mo {
        Mo => "mo", "Mo";
        Tu => "tu", "Di";
        We => "we", "Mi";
        Th => "th", "Do";
        Fr => "fr", "Fr";
        Sa => "sa", "Sa";
        Su => "su", "So";
    }
}

impl WeekdayCode {
    /// The calendar weekday.
    pub fn weekday(self) -> Weekday {
        match self {
            WeekdayCode::Mo => Weekday::Monday,
            WeekdayCode::Tu => Weekday::Tuesday,
            WeekdayCode::We => Weekday::Wednesday,
            WeekdayCode::Th => Weekday::Thursday,
            WeekdayCode::Fr => Weekday::Friday,
            WeekdayCode::Sa => Weekday::Saturday,
            WeekdayCode::Su => Weekday::Sunday,
        }
    }

    /// The code of a calendar weekday.
    pub fn of(weekday: Weekday) -> Self {
        match weekday {
            Weekday::Monday => WeekdayCode::Mo,
            Weekday::Tuesday => WeekdayCode::Tu,
            Weekday::Wednesday => WeekdayCode::We,
            Weekday::Thursday => WeekdayCode::Th,
            Weekday::Friday => WeekdayCode::Fr,
            Weekday::Saturday => WeekdayCode::Sa,
            Weekday::Sunday => WeekdayCode::Su,
        }
    }
}

/// Day of the month of a monthly recurrence: a fixed day (1–31; in shorter
/// months the last day), always the last day, or the last workday (Monday to
/// Friday; a month ending on a weekend falls back to its Friday). Wire form:
/// a number, `"last"` or `"last_workday"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MonthDay {
    Day(u8),
    Last,
    LastWorkday,
}

impl MonthDay {
    fn parse(value: &Value) -> Option<Self> {
        match value.as_str() {
            Some("last") => return Some(MonthDay::Last),
            Some("last_workday") => return Some(MonthDay::LastWorkday),
            _ => {}
        }
        value
            .as_u64()
            .filter(|d| (1..=31).contains(d))
            .map(|d| MonthDay::Day(d as u8))
    }
}

impl From<MonthDay> for Value {
    fn from(d: MonthDay) -> Value {
        match d {
            MonthDay::Day(n) => Value::from(n),
            MonthDay::Last => Value::from("last"),
            MonthDay::LastWorkday => Value::from("last_workday"),
        }
    }
}

impl Serialize for MonthDay {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            MonthDay::Day(n) => serializer.serialize_u8(*n),
            MonthDay::Last => serializer.serialize_str("last"),
            MonthDay::LastWorkday => serializer.serialize_str("last_workday"),
        }
    }
}

impl<'de> Deserialize<'de> for MonthDay {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        MonthDay::parse(&value)
            .ok_or_else(|| de::Error::custom(format!("invalid day of month {value}")))
    }
}

/// Recurrence of a task (contract 2.4): every `every` units, optionally on
/// given weekdays (weekly) or a given day of the month (monthly, yearly),
/// anchored at the due date or at the completion. Last-writer-wins as a whole, like [`Phoenix`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Value")]
pub struct Recurrence {
    /// Interval in units, 1–[`MAX_RECURRENCE_EVERY`].
    pub every: u16,
    pub unit: RecurrenceUnit,
    /// Only with [`RecurrenceUnit::Week`]: non-empty, distinct, in stored
    /// order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weekdays: Option<Vec<WeekdayCode>>,
    /// Only with [`RecurrenceUnit::Month`] and [`RecurrenceUnit::Year`]
    /// (yearly: in the month of the due date).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<MonthDay>,
    pub from: RecurrenceFrom,
}

const RECURRENCE_KEYS: [&str; 5] = ["every", "unit", "weekdays", "day", "from"];

impl Recurrence {
    /// Strictly parses the wire form; the error is a German message naming
    /// the violated rule.
    pub fn parse(value: &Value) -> Result<Self, String> {
        let Some(obj) = value.as_object() else {
            return Err(
                "„recurrence“ muss null oder ein Rhythmus {\"every\": 1–999, \"unit\": \
                 \"day\"|\"week\"|\"month\"|\"year\", \"weekdays\"?: […], \"day\"?: 1–31|\"last\"|\"last_workday\", \
                 \"from\": \"due\"|\"done\"} sein."
                    .to_owned(),
            );
        };
        if let Some(key) = obj.keys().find(|k| !RECURRENCE_KEYS.contains(&k.as_str())) {
            return Err(format!(
                "Unbekannter Schlüssel „{key}“ im Rhythmus. Erlaubt: every, unit, weekdays, day, from."
            ));
        }
        let every = obj
            .get("every")
            .and_then(Value::as_u64)
            .filter(|n| (1..=u64::from(MAX_RECURRENCE_EVERY)).contains(n))
            .ok_or_else(|| {
                format!(
                    "„every“ im Rhythmus muss eine ganze Zahl von 1 bis {MAX_RECURRENCE_EVERY} sein."
                )
            })? as u16;
        let unit: RecurrenceUnit = obj
            .get("unit")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or("„unit“ im Rhythmus muss day, week, month oder year sein.")?;
        let from: RecurrenceFrom = obj
            .get("from")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or(
                "„from“ im Rhythmus muss due (ab Fälligkeit) oder done (nach Erledigung) sein.",
            )?;
        let weekdays = match obj.get("weekdays") {
            None => None,
            Some(v) => Some(parse_weekdays(v).ok_or(
                "„weekdays“ im Rhythmus muss eine nicht leere Liste verschiedener Wochentage \
                 aus mo, tu, we, th, fr, sa, su sein.",
            )?),
        };
        let day = match obj.get("day") {
            None => None,
            Some(v) => Some(MonthDay::parse(v).ok_or(
                "„day“ im Rhythmus muss eine ganze Zahl von 1 bis 31, \"last\" oder \"last_workday\" sein.",
            )?),
        };
        if weekdays.is_some() && unit != RecurrenceUnit::Week {
            return Err("Wochentage („weekdays“) gehen nur bei wöchentlichen Rhythmen.".to_owned());
        }
        if day.is_some() && !matches!(unit, RecurrenceUnit::Month | RecurrenceUnit::Year) {
            return Err(
                "Ein fester Tag („day“) geht nur bei monatlichen und jährlichen Rhythmen (bei jährlichen im Monat der Fälligkeit)."
                    .to_owned(),
            );
        }
        Ok(Self {
            every,
            unit,
            weekdays,
            day,
            from,
        })
    }
}

fn parse_weekdays(value: &Value) -> Option<Vec<WeekdayCode>> {
    let items = value.as_array().filter(|items| !items.is_empty())?;
    let mut out: Vec<WeekdayCode> = Vec::with_capacity(items.len());
    for item in items {
        let code: WeekdayCode = item.as_str()?.parse().ok()?;
        if out.contains(&code) {
            return None;
        }
        out.push(code);
    }
    Some(out)
}

impl TryFrom<Value> for Recurrence {
    type Error = String;
    fn try_from(value: Value) -> Result<Self, Self::Error> {
        Recurrence::parse(&value)
    }
}

impl From<Recurrence> for Value {
    fn from(r: Recurrence) -> Value {
        serde_json::to_value(r).expect("recurrence serializes")
    }
}

/// External link of a task.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A finished flame: when it started and ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlameInterval {
    #[serde(with = "time::serde::rfc3339")]
    pub start: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub end: OffsetDateTime,
}

/// Typed view of an area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub id: Id,
    pub name: String,
    pub state: AreaState,
    pub vault_path: Option<String>,
    pub deleted: bool,
}

/// Typed view of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: Id,
    pub name: String,
    pub area_id: Id,
    pub status: ProjectStatus,
    pub kind: ProjectKind,
    pub repo: Option<String>,
    pub description: Option<String>,
    /// Effective view (explicit value or the default for `kind`).
    pub view: ProjectView,
    pub key: Option<String>,
    pub deleted: bool,
}

/// Typed view of a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: Id,
    pub title: String,
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub task_type: TaskType,
    pub status: TaskStatus,
    /// The task's own location. For subtasks it is ignored; use
    /// [`crate::state::State::effective_location`].
    pub location: Location,
    pub parent_id: Option<Id>,
    pub due: Option<Due>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub remind_at: Option<OffsetDateTime>,
    pub vault_links: Vec<String>,
    pub links: Vec<Link>,
    pub phoenix: Option<Phoenix>,
    pub claimed_by: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub claim_expires_at: Option<OffsetDateTime>,
    pub plan: Option<String>,
    pub branch: Option<String>,
    pub pr_url: Option<String>,
    /// Further PRs besides `pr_url`, as stored.
    pub pr_urls: Vec<String>,
    pub session_url: Option<String>,
    pub ask_summary: Option<String>,
    pub timing_ref: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub flame_started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub flame_ended_at: Option<OffsetDateTime>,
    pub clickup_id: Option<String>,
    pub rank: Option<String>,
    /// When the task was marked as deliberately undated.
    #[serde(with = "time::serde::rfc3339::option")]
    pub undated_ack: Option<OffsetDateTime>,
    /// Recurrence; set = the task is recurring.
    pub recurrence: Option<Recurrence>,
    /// Previous instance of the series (set by the server; may name a
    /// deleted task).
    pub recurrence_prev: Option<Id>,
    /// IDs of the tasks this one waits for (as stored; may name deleted
    /// tasks, which no longer block).
    pub blocked_by: Vec<Id>,
    /// Weight for the owner; `None` = not weighed.
    pub weight: Option<Weight>,
    /// Whom the task is for; `None` = not stated.
    pub for_whom: Option<ForWhom>,
    /// How often the task was put off ("Heute nicht").
    pub deferrals: u32,
    /// Who has the decision; `None` = nobody is waited for.
    pub waiting_on: Option<String>,
    /// The goal the task serves (as stored; may name a deleted goal).
    pub goal_id: Option<Id>,
    /// The day the task is planned for.
    #[serde(with = "plain_date_option")]
    pub planned_on: Option<Date>,
    /// Order among the tasks of the planned day.
    pub day_rank: Option<String>,
    /// Finished flames, oldest first as the server appended them.
    pub flame_log: Vec<FlameInterval>,
    /// Reference such as `ZUN-42`, once the server has assigned it.
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    /// Which client created the task, once the server has recorded it.
    pub source: Option<String>,
    pub deleted: bool,
}

/// Typed view of a comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: Id,
    pub task_id: Id,
    pub body: String,
    pub author: Option<String>,
    /// Structured question as stored (typed: [`crate::ask::Ask`]).
    pub ask: Option<Value>,
    /// Structured answer as stored (typed: [`crate::ask::Answers`]).
    pub answers: Option<Value>,
    pub deleted: bool,
}

/// Typed view of a goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub id: Id,
    pub name: String,
    pub emoji: Option<String>,
    pub lead: Option<String>,
    pub lead_per_week: Option<u32>,
    pub storm: Option<String>,
    #[serde(with = "plain_date_option")]
    pub starts_on: Option<Date>,
    #[serde(with = "plain_date_option")]
    pub ends_on: Option<Date>,
    pub state: GoalState,
    pub rank: Option<String>,
    /// Timing self links (`/projects/1`) or r-worktime paths; empty: none.
    #[serde(default)]
    pub timing_projects: Vec<String>,
    pub deleted: bool,
}

/// Serde for optional calendar dates as `YYYY-MM-DD`.
mod plain_date_option {
    use super::*;

    pub fn serialize<S: Serializer>(d: &Option<Date>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(d) => s.serialize_some(&format_date(*d)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Date>, D::Error> {
        match Option::<String>::deserialize(d)? {
            None => Ok(None),
            Some(s) => parse_plain_date(&s)
                .map(Some)
                .ok_or_else(|| de::Error::custom(format!("invalid date {s:?}"))),
        }
    }
}

/// Rejection of a single field value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError {
    pub code: RejectCode,
    pub message: String,
}

impl ValueError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: RejectCode::InvalidValue,
            message: message.into(),
        }
    }
}

/// The value shape of a field.
#[derive(Debug, Clone, Copy)]
enum Shape {
    /// Non-empty (after trimming) text of at most [`MAX_TITLE_CHARS`] chars.
    Title,
    Text,
    /// Non-empty (after trimming) text without length limit.
    Body,
    /// Single line, non-empty after trimming, at most
    /// [`MAX_ASK_SUMMARY_CHARS`] chars.
    Summary,
    Bool,
    /// Whole number from 0 to [`MAX_DEFERRALS`].
    Count,
    /// Whole number from 1 to [`MAX_LEAD_PER_WEEK`].
    PositiveCount,
    /// Calendar date `YYYY-MM-DD` (no time).
    Date,
    Enum(fn() -> Vec<&'static str>),
    Id,
    Location,
    Due,
    Timestamp,
    StringList,
    /// Distinct canonical IDs, at most [`MAX_BLOCKED_BY`].
    IdList,
    Links,
    Phoenix,
    /// List of [`FlameInterval`] with `end > start`, at most
    /// [`MAX_FLAME_LOG`].
    FlameLog,
    /// Distinct Timing project self links, at most [`MAX_TIMING_PROJECTS`].
    TimingProjects,
    Recurrence,
    /// Value of the comment field `ask` ([`crate::ask::validate_ask`]).
    Ask,
    /// Value of the comment field `answers` ([`crate::ask::validate_answers`]).
    Answers,
    Repo,
    HttpUrl,
    /// Distinct http(s) URLs, at most [`MAX_TASK_PR_URLS`].
    HttpUrlList,
    ProjectKey,
    TaskRef,
}

fn shape_of(kind: EntityKind, field: &str) -> Option<Shape> {
    use fields::{area as a, comment as c, goal as g, project as p, task as t};
    if field == fields::DELETED {
        return Some(Shape::Bool);
    }
    let shape = match kind {
        EntityKind::Area => match field {
            a::NAME => Shape::Title,
            a::STATE => Shape::Enum(AreaState::codes),
            a::VAULT_PATH => Shape::Text,
            _ => return None,
        },
        EntityKind::Project => match field {
            p::NAME => Shape::Title,
            p::AREA_ID => Shape::Id,
            p::STATUS => Shape::Enum(ProjectStatus::codes),
            p::KIND => Shape::Enum(ProjectKind::codes),
            p::REPO => Shape::Repo,
            p::DESCRIPTION => Shape::Text,
            p::VIEW => Shape::Enum(ProjectView::codes),
            p::KEY => Shape::ProjectKey,
            _ => return None,
        },
        EntityKind::Task => match field {
            t::TITLE => Shape::Title,
            t::TYPE => Shape::Enum(TaskType::codes),
            t::STATUS => Shape::Enum(TaskStatus::codes),
            t::WEIGHT => Shape::Enum(Weight::codes),
            t::FOR_WHOM => Shape::Enum(ForWhom::codes),
            t::DEFERRALS => Shape::Count,
            t::LOCATION => Shape::Location,
            t::PARENT_ID | t::RECURRENCE_PREV | t::GOAL_ID => Shape::Id,
            t::DUE => Shape::Due,
            t::REMIND_AT
            | t::CLAIM_EXPIRES_AT
            | t::FLAME_STARTED_AT
            | t::FLAME_ENDED_AT
            | t::UNDATED_ACK => Shape::Timestamp,
            t::VAULT_LINKS => Shape::StringList,
            t::BLOCKED_BY => Shape::IdList,
            t::LINKS => Shape::Links,
            t::PHOENIX => Shape::Phoenix,
            t::RECURRENCE => Shape::Recurrence,
            t::PR_URL | t::SESSION_URL => Shape::HttpUrl,
            t::PR_URLS => Shape::HttpUrlList,
            t::ASK_SUMMARY => Shape::Summary,
            t::REF => Shape::TaskRef,
            t::WAITING_ON | t::SOURCE => Shape::Title,
            t::PLANNED_ON => Shape::Date,
            t::FLAME_LOG => Shape::FlameLog,
            t::DESCRIPTION
            | t::CLAIMED_BY
            | t::PLAN
            | t::BRANCH
            | t::TIMING_REF
            | t::CLICKUP_ID
            | t::RANK
            | t::DAY_RANK => Shape::Text,
            _ => return None,
        },
        EntityKind::Comment => match field {
            c::TASK_ID => Shape::Id,
            c::BODY => Shape::Body,
            c::AUTHOR => Shape::Title,
            c::ASK => Shape::Ask,
            c::ANSWERS => Shape::Answers,
            _ => return None,
        },
        EntityKind::Goal => match field {
            g::NAME | g::EMOJI | g::STORM => Shape::Title,
            g::LEAD | g::RANK => Shape::Text,
            g::LEAD_PER_WEEK => Shape::PositiveCount,
            g::STARTS_ON | g::ENDS_ON => Shape::Date,
            g::STATE => Shape::Enum(GoalState::codes),
            g::TIMING_PROJECTS => Shape::TimingProjects,
            _ => return None,
        },
    };
    Some(shape)
}

/// Validates the value of a single field operation.
///
/// `null` is accepted for every optional field (it resets the field) and
/// rejected for required fields. `deleted` accepts `true` (tombstone) as
/// well as `false`/`null` (restore).
pub fn validate_field_value(
    kind: EntityKind,
    field: &str,
    value: &Value,
) -> Result<(), ValueError> {
    let Some(shape) = shape_of(kind, field) else {
        return Err(ValueError {
            code: RejectCode::UnknownField,
            message: format!("Unbekanntes Feld „{field}“ für {}.", kind.label_de()),
        });
    };
    if value.is_null() {
        if fields::required(kind).contains(&field) {
            return Err(ValueError::invalid(format!(
                "Pflichtfeld „{field}“ kann nicht zurückgesetzt werden."
            )));
        }
        return Ok(());
    }
    check_shape(shape, field, value)
}

fn check_shape(shape: Shape, field: &str, value: &Value) -> Result<(), ValueError> {
    let text = || {
        value
            .as_str()
            .ok_or_else(|| ValueError::invalid(format!("„{field}“ muss ein Text sein.")))
    };
    match shape {
        Shape::Title => {
            let s = text()?;
            if s.trim().is_empty() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ darf nicht leer sein."
                )));
            }
            if s.chars().count() > MAX_TITLE_CHARS {
                return Err(ValueError::invalid(format!(
                    "„{field}“ darf höchstens {MAX_TITLE_CHARS} Zeichen lang sein."
                )));
            }
        }
        Shape::Summary => {
            let s = text()?;
            if s.trim().is_empty() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ darf nicht leer sein."
                )));
            }
            if s.contains(['\n', '\r']) {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine Zeile sein."
                )));
            }
            if s.chars().count() > MAX_ASK_SUMMARY_CHARS {
                return Err(ValueError::invalid(format!(
                    "„{field}“ darf höchstens {MAX_ASK_SUMMARY_CHARS} Zeichen lang sein."
                )));
            }
        }
        Shape::Text => {
            text()?;
        }
        Shape::Body => {
            if text()?.trim().is_empty() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ darf nicht leer sein."
                )));
            }
        }
        Shape::Bool => {
            if !value.is_boolean() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss true oder false sein."
                )));
            }
        }
        Shape::Count => {
            if !value.as_u64().is_some_and(|n| n <= MAX_DEFERRALS) {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine ganze Zahl von 0 bis {MAX_DEFERRALS} sein."
                )));
            }
        }
        Shape::PositiveCount => {
            if !value
                .as_u64()
                .is_some_and(|n| (1..=MAX_LEAD_PER_WEEK).contains(&n))
            {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine ganze Zahl von 1 bis {MAX_LEAD_PER_WEEK} sein."
                )));
            }
        }
        Shape::Date => {
            if parse_plain_date(text()?).is_none() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss ein Datum (JJJJ-MM-TT) sein."
                )));
            }
        }
        Shape::Enum(codes) => {
            let s = text()?;
            let codes = codes();
            if !codes.contains(&s) {
                return Err(ValueError::invalid(format!(
                    "Ungültiger Wert „{s}“ für „{field}“. Erlaubt: {}.",
                    codes.join(", ")
                )));
            }
        }
        Shape::Id => {
            let s = text()?;
            if Id::parse(s).is_none() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine ID sein (24 Kleinbuchstaben und Ziffern, beginnend mit einem Buchstaben)."
                )));
            }
        }
        Shape::Location => {
            // Only canonical IDs are stored (legacy UUIDs are converted on input).
            let canonical_id = value
                .get("id")
                .and_then(Value::as_str)
                .is_none_or(|s| Id::parse(s).is_some());
            serde_json::from_value::<Location>(value.clone())
                .ok()
                .filter(|_| canonical_id)
                .ok_or(())
                .map_err(|_| {
                    ValueError::invalid(
                        "„location“ muss {\"kind\":\"inbox\"}, {\"kind\":\"loose\"}, \
                     {\"kind\":\"area\",\"id\":…} oder {\"kind\":\"project\",\"id\":…} sein.",
                    )
                })?;
        }
        Shape::Due => {
            let s = text()?;
            if Due::parse(s).is_none() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss ein Datum (JJJJ-MM-TT) oder ein RFC-3339-Zeitpunkt mit Offset sein."
                )));
            }
        }
        Shape::Timestamp => {
            let s = text()?;
            if parse_rfc3339(s).is_none() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss ein RFC-3339-Zeitpunkt mit Offset sein."
                )));
            }
        }
        Shape::StringList => {
            let ok = value.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            });
            if !ok {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine Liste nicht-leerer Texte sein."
                )));
            }
        }
        Shape::IdList => {
            let ok = value.as_array().is_some_and(|items| {
                let mut seen = std::collections::HashSet::new();
                items.len() <= MAX_BLOCKED_BY
                    && items.iter().all(|v| {
                        v.as_str()
                            .and_then(Id::parse)
                            .is_some_and(|id| seen.insert(id))
                    })
            });
            if !ok {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine Liste verschiedener Aufgaben-IDs sein (höchstens {MAX_BLOCKED_BY})."
                )));
            }
        }
        Shape::Links => {
            let links = serde_json::from_value::<Vec<Link>>(value.clone()).map_err(|_| {
                ValueError::invalid(
                    "„links“ muss eine Liste von {\"url\": Text, \"title\"?: Text} sein.",
                )
            })?;
            if let Some(bad) = links.iter().find(|l| !is_absolute_url(&l.url)) {
                return Err(ValueError::invalid(format!(
                    "„{}“ ist keine gültige absolute URL.",
                    bad.url
                )));
            }
        }
        Shape::Phoenix => {
            serde_json::from_value::<Phoenix>(value.clone()).map_err(|_| {
                ValueError::invalid(
                    "„phoenix“ muss null oder {\"role\":\"feuer_schritt\"|\"flamme\",\
                     \"fire\":\"JJJJ-Www\"} mit gültiger ISO-Woche sein.",
                )
            })?;
        }
        Shape::FlameLog => {
            let ok =
                serde_json::from_value::<Vec<FlameInterval>>(value.clone()).is_ok_and(|items| {
                    items.len() <= MAX_FLAME_LOG && items.iter().all(|i| i.end > i.start)
                });
            if !ok {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine Liste von {{\"start\": Zeitpunkt, \"end\": Zeitpunkt}} sein (Ende nach Beginn, höchstens {MAX_FLAME_LOG} Einträge)."
                )));
            }
        }
        Shape::Recurrence => {
            Recurrence::parse(value).map_err(ValueError::invalid)?;
        }
        Shape::Ask => crate::ask::validate_ask(value).map_err(ValueError::invalid)?,
        Shape::Answers => crate::ask::validate_answers(value).map_err(ValueError::invalid)?,
        Shape::Repo => {
            let s = text()?;
            if !is_valid_repo(s) {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss die Form „owner/name“ haben."
                )));
            }
        }
        Shape::HttpUrl => {
            let s = text()?;
            if !is_http_url(s) {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine http(s)-URL sein."
                )));
            }
        }
        Shape::HttpUrlList => {
            let ok = value.as_array().is_some_and(|items| {
                let mut seen = std::collections::HashSet::new();
                items.len() <= MAX_TASK_PR_URLS
                    && items
                        .iter()
                        .all(|v| v.as_str().is_some_and(|s| is_http_url(s) && seen.insert(s)))
            });
            if !ok {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine Liste verschiedener http(s)-URLs sein (höchstens {MAX_TASK_PR_URLS})."
                )));
            }
        }
        Shape::ProjectKey => {
            let s = text()?;
            if !crate::numbering::is_valid_key(s) {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss mit einem Großbuchstaben beginnen und darf nur Großbuchstaben \
                     und Ziffern enthalten (höchstens {} Zeichen), z. B. „ZUN“.",
                    crate::numbering::MAX_KEY_CHARS
                )));
            }
        }
        Shape::TaskRef => {
            let s = text()?;
            if crate::numbering::parse_ref(s).is_none() {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss die Form „SCHLÜSSEL-Nummer“ haben, z. B. „ZUN-42“."
                )));
            }
        }
        Shape::TimingProjects => {
            let ok = value.as_array().is_some_and(|items| {
                let mut seen = std::collections::HashSet::new();
                items.len() <= MAX_TIMING_PROJECTS
                    && items.iter().all(|v| {
                        v.as_str()
                            .is_some_and(|s| is_timing_project_ref(s) && seen.insert(s))
                    })
            });
            if !ok {
                return Err(ValueError::invalid(format!(
                    "„{field}“ muss eine Liste verschiedener Projekte sein, Timing-Self-Links wie „/projects/123“ oder r-worktime-Pfade wie „Arbeit ▸ Kunde“ (höchstens {MAX_TIMING_PROJECTS})."
                )));
            }
        }
    }
    Ok(())
}

/// `owner/name` in GitHub style.
pub fn is_valid_repo(s: &str) -> bool {
    let Some((owner, name)) = s.split_once('/') else {
        return false;
    };
    let owner_ok = (1..=39).contains(&owner.len())
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !owner.starts_with('-')
        && !owner.ends_with('-');
    let name_ok = (1..=100).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && name != "."
        && name != "..";
    owner_ok && name_ok
}

/// Absolute URL with a scheme (any scheme).
pub fn is_absolute_url(s: &str) -> bool {
    url::Url::parse(s).is_ok()
}

/// Absolute `http`/`https` URL with a host.
pub fn is_http_url(s: &str) -> bool {
    url::Url::parse(s)
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

/// Parses an RFC 3339 timestamp (offset required).
pub fn parse_rfc3339(s: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(s, &Rfc3339).ok()
}

/// Formats a timestamp as RFC 3339.
pub fn format_rfc3339(t: OffsetDateTime) -> String {
    t.format(&Rfc3339).expect("valid timestamp formats")
}

/// Strictly parses `YYYY-MM-DD`.
pub fn parse_plain_date(s: &str) -> Option<Date> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    Date::parse(s, format_description!("[year]-[month]-[day]")).ok()
}

/// Formats a date as `YYYY-MM-DD`.
pub fn format_date(d: Date) -> String {
    d.format(format_description!("[year]-[month]-[day]"))
        .expect("valid date formats")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "tz4a98xxat96iws9zmbrgj3a";

    fn ok(kind: EntityKind, field: &str, value: Value) {
        if let Err(e) = validate_field_value(kind, field, &value) {
            panic!("{kind}.{field} = {value} rejected: {e:?}");
        }
    }

    fn bad(kind: EntityKind, field: &str, value: Value) -> RejectCode {
        match validate_field_value(kind, field, &value) {
            Ok(()) => panic!("{kind}.{field} = {value} accepted"),
            Err(e) => {
                assert!(!e.message.is_empty());
                e.code
            }
        }
    }

    #[test]
    fn goal_fields() {
        let g = EntityKind::Goal;
        ok(g, "name", json!("Sport"));
        assert_eq!(bad(g, "name", json!("")), RejectCode::InvalidValue);
        ok(g, "emoji", json!("🏃"));
        ok(g, "lead", json!("Dreimal pro Woche laufen"));
        ok(g, "storm", json!("Zu müde nach der Arbeit"));
        ok(g, "lead_per_week", json!(3));
        ok(g, "lead_per_week", json!(99));
        ok(g, "lead_per_week", Value::Null);
        assert_eq!(bad(g, "lead_per_week", json!(0)), RejectCode::InvalidValue);
        assert_eq!(
            bad(g, "lead_per_week", json!(100)),
            RejectCode::InvalidValue
        );
        assert_eq!(
            bad(g, "lead_per_week", json!("3")),
            RejectCode::InvalidValue
        );
        ok(g, "starts_on", json!("2026-09-28"));
        ok(g, "ends_on", json!("2026-12-31"));
        assert_eq!(
            bad(g, "starts_on", json!("2026-02-30")),
            RejectCode::InvalidValue
        );
        assert_eq!(
            bad(g, "starts_on", json!("2026-09-28T00:00:00Z")),
            RejectCode::InvalidValue
        );
        ok(g, "state", json!("closed"));
        assert_eq!(bad(g, "state", json!("archived")), RejectCode::InvalidValue);
        ok(g, "rank", json!("a0"));
        ok(g, "timing_projects", json!(["/projects/1", "/projects/37"]));
        ok(g, "timing_projects", json!(["Arbeit ▸ Kunde", "Privat"]));
        ok(g, "timing_projects", json!([]));
        ok(g, "timing_projects", Value::Null);
        for bad_value in [
            json!(["/projects/1", "/projects/1"]),
            json!(["/projects/abc"]),
            json!(["/projects/"]),
            json!(["Arbeit▸Kunde"]),
            json!([" Privat"]),
            json!(["Arbeit ▸ Kunde", "Arbeit ▸ Kunde"]),
            json!(["Privat\n"]),
            json!("/projects/1"),
            json!((0..51)
                .map(|i| format!("/projects/{i}"))
                .collect::<Vec<_>>()),
        ] {
            assert_eq!(
                bad(g, "timing_projects", bad_value.clone()),
                RejectCode::InvalidValue,
                "{bad_value}"
            );
        }
        ok(g, "deleted", json!(true));
        assert_eq!(bad(g, "unknown", json!("x")), RejectCode::UnknownField);
        assert_eq!(
            bad(g, "name", Value::Null),
            RejectCode::InvalidValue,
            "name is required"
        );
    }

    #[test]
    fn goal_serializes_dates_as_plain_dates() {
        let goal = Goal {
            id: Id::parse(ID).unwrap(),
            name: "Sport".into(),
            emoji: None,
            lead: None,
            lead_per_week: Some(3),
            storm: None,
            starts_on: parse_plain_date("2026-09-28"),
            ends_on: None,
            state: GoalState::default(),
            rank: None,
            timing_projects: vec!["/projects/1".into()],
            deleted: false,
        };
        let json = serde_json::to_value(&goal).unwrap();
        assert_eq!(json["starts_on"], "2026-09-28");
        assert_eq!(json["ends_on"], Value::Null);
        assert_eq!(json["state"], "active");
        assert_eq!(serde_json::from_value::<Goal>(json).unwrap(), goal);
    }

    #[test]
    fn enums_serialize_as_contract_codes() {
        assert_eq!(
            serde_json::to_value(TaskType::Aufgabe).unwrap(),
            json!("aufgabe")
        );
        assert_eq!(
            serde_json::to_value(TaskStatus::InProgress).unwrap(),
            json!("in_progress")
        );
        assert_eq!(
            serde_json::to_value(PhoenixRole::FeuerSchritt).unwrap(),
            json!("feuer_schritt")
        );
        assert_eq!(TaskStatus::default(), TaskStatus::Open);
        assert_eq!(TaskType::default(), TaskType::Aufgabe);
        assert_eq!(ProjectKind::default(), ProjectKind::Standard);
        assert_eq!(ProjectStatus::default(), ProjectStatus::Active);
        assert_eq!(AreaState::default(), AreaState::Active);
        assert_eq!(
            ProjectView::default_for(ProjectKind::Dev),
            ProjectView::Board
        );
        assert_eq!(
            ProjectView::default_for(ProjectKind::Standard),
            ProjectView::List
        );
        assert_eq!(
            "blocked".parse::<TaskStatus>().unwrap(),
            TaskStatus::Blocked
        );
        assert!("Blocked".parse::<TaskStatus>().is_err());
        assert_eq!(TaskStatus::Done.label_de(), "erledigt");
    }

    #[test]
    fn location_serde() {
        assert_eq!(Location::Inbox.to_value(), json!({"kind": "inbox"}));
        assert_eq!(Location::Loose.to_value(), json!({"kind": "loose"}));
        let id = Id::parse(ID).unwrap();
        assert_eq!(
            Location::Project { id }.to_value(),
            json!({"kind": "project", "id": ID})
        );
        assert_eq!(
            serde_json::from_value::<Location>(json!({"kind": "area", "id": ID})).unwrap(),
            Location::Area { id }
        );
        for v in [
            json!({"kind": "inbox", "id": ID}),
            json!({"kind": "area"}),
            json!({"kind": "project", "id": "x"}),
            json!({"kind": "project", "id": ID.to_uppercase()}),
            json!({"kind": "space", "id": ID}),
            json!("inbox"),
        ] {
            assert!(
                serde_json::from_value::<Location>(v.clone()).is_err(),
                "{v}"
            );
        }
    }

    #[test]
    fn due_and_week_parsing() {
        assert!(matches!(Due::parse("2026-10-11"), Some(Due::Date(_))));
        assert!(matches!(
            Due::parse("2026-10-11T09:00:00+02:00"),
            Some(Due::DateTime(_))
        ));
        assert!(Due::parse("2026-10-11T09:00:00").is_none());
        assert!(Due::parse("2026-13-01").is_none());
        assert!(Due::parse("2026-1-01").is_none());
        assert!(Due::parse("11.10.2026").is_none());
        assert_eq!(Due::parse("2026-10-11").unwrap().to_wire(), "2026-10-11");

        assert_eq!(IsoWeek::parse("2026-W45").unwrap().to_string(), "2026-W45");
        assert!(IsoWeek::parse("2026-W53").is_some()); // 2026 has 53 ISO weeks
        assert!(IsoWeek::parse("2025-W53").is_none());
        assert!(IsoWeek::parse("2026-W00").is_none());
        assert!(IsoWeek::parse("2026-W5").is_none());
        assert!(IsoWeek::parse("2026W45").is_none());
        assert!(IsoWeek::parse("2026-w45").is_none());
        let date = parse_plain_date("2026-10-11").unwrap();
        assert_eq!(IsoWeek::of(date).to_string(), "2026-W41");
        assert_eq!(format_date(IsoWeek::of(date).monday()), "2026-10-05");
    }

    #[test]
    fn unknown_fields() {
        assert_eq!(
            bad(EntityKind::Task, "priority", json!(1)),
            RejectCode::UnknownField
        );
        assert_eq!(
            bad(EntityKind::Area, "kind", json!("dev")),
            RejectCode::UnknownField
        );
        assert_eq!(
            bad(EntityKind::Project, "title", json!("x")),
            RejectCode::UnknownField
        );
        for kind in EntityKind::ALL {
            for field in fields::all(kind) {
                assert!(
                    shape_of(kind, field).is_some(),
                    "{kind}.{field} has no shape"
                );
            }
        }
    }

    #[test]
    fn titles_and_names() {
        ok(EntityKind::Task, "title", json!("Zahnarzt anrufen"));
        ok(EntityKind::Task, "title", json!("ä".repeat(500)));
        assert_eq!(
            bad(EntityKind::Task, "title", json!("ä".repeat(501))),
            RejectCode::InvalidValue
        );
        bad(EntityKind::Task, "title", json!(""));
        bad(EntityKind::Task, "title", json!("   "));
        bad(EntityKind::Task, "title", json!(null));
        bad(EntityKind::Task, "title", json!(5));
        ok(EntityKind::Area, "name", json!("Gesundheit"));
        bad(EntityKind::Area, "name", json!(null));
        bad(EntityKind::Project, "name", json!(""));
        bad(EntityKind::Project, "area_id", json!(null));
    }

    #[test]
    fn enum_fields() {
        ok(EntityKind::Task, "type", json!("bug"));
        ok(EntityKind::Task, "type", json!(null));
        bad(EntityKind::Task, "type", json!("epic"));
        ok(EntityKind::Task, "status", json!("in_progress"));
        bad(EntityKind::Task, "status", json!("closed"));
        bad(EntityKind::Task, "status", json!(1));
        ok(EntityKind::Area, "state", json!("archived"));
        bad(EntityKind::Area, "state", json!("deleted"));
        ok(EntityKind::Project, "status", json!("paused"));
        ok(EntityKind::Project, "kind", json!("dev"));
        ok(EntityKind::Project, "view", json!("board"));
        bad(EntityKind::Project, "view", json!("gantt"));
    }

    #[test]
    fn ids_and_locations() {
        ok(EntityKind::Task, "parent_id", json!(ID));
        ok(EntityKind::Task, "parent_id", json!(null));
        bad(EntityKind::Task, "parent_id", json!("abc"));
        ok(EntityKind::Project, "area_id", json!(ID));
        ok(EntityKind::Task, "location", json!({"kind": "loose"}));
        ok(
            EntityKind::Task,
            "location",
            json!({"kind": "project", "id": ID}),
        );
        ok(EntityKind::Task, "location", json!(null));
        bad(EntityKind::Task, "location", json!({"kind": "project"}));
    }

    #[test]
    fn dates() {
        ok(EntityKind::Task, "due", json!("2026-10-12"));
        ok(EntityKind::Task, "due", json!("2026-10-12T09:00:00Z"));
        ok(
            EntityKind::Task,
            "due",
            json!("2026-10-12T09:00:00.123+02:00"),
        );
        bad(EntityKind::Task, "due", json!("morgen"));
        bad(EntityKind::Task, "due", json!("2026-02-30"));
        ok(
            EntityKind::Task,
            "remind_at",
            json!("2026-10-12T09:00:00+02:00"),
        );
        bad(EntityKind::Task, "remind_at", json!("2026-10-12"));
        bad(EntityKind::Task, "remind_at", json!("2026-10-12T09:00:00"));
        ok(
            EntityKind::Task,
            "claim_expires_at",
            json!("2026-10-12T09:00:00Z"),
        );
        ok(
            EntityKind::Task,
            "flame_started_at",
            json!("2026-10-12T09:00:00Z"),
        );
        bad(EntityKind::Task, "flame_ended_at", json!(1728650000000u64));
        ok(
            EntityKind::Task,
            "undated_ack",
            json!("2026-10-12T09:00:00Z"),
        );
        ok(EntityKind::Task, "undated_ack", json!(null));
        bad(EntityKind::Task, "undated_ack", json!("2026-10-12"));
        bad(EntityKind::Task, "undated_ack", json!(true));
    }

    #[test]
    fn weight_for_whom_and_deferrals() {
        for code in ["brand", "glut", "rauch", "asche"] {
            ok(EntityKind::Task, "weight", json!(code));
        }
        ok(EntityKind::Task, "weight", json!(null));
        bad(EntityKind::Task, "weight", json!("hoch"));
        bad(EntityKind::Task, "weight", json!(1));
        for code in ["mich", "uns", "andere"] {
            ok(EntityKind::Task, "for_whom", json!(code));
        }
        bad(EntityKind::Task, "for_whom", json!("partner"));
        ok(EntityKind::Task, "deferrals", json!(0));
        ok(EntityKind::Task, "deferrals", json!(3));
        ok(EntityKind::Task, "deferrals", json!(MAX_DEFERRALS));
        ok(EntityKind::Task, "deferrals", json!(null));
        bad(EntityKind::Task, "deferrals", json!(MAX_DEFERRALS + 1));
        bad(EntityKind::Task, "deferrals", json!(-1));
        bad(EntityKind::Task, "deferrals", json!(1.5));
        bad(EntityKind::Task, "deferrals", json!("2"));
    }

    #[test]
    fn waiting_on() {
        ok(EntityKind::Task, "waiting_on", json!("Anna"));
        ok(EntityKind::Task, "waiting_on", json!("Frau Dr. Özdemir"));
        ok(
            EntityKind::Task,
            "waiting_on",
            json!("a".repeat(MAX_TITLE_CHARS)),
        );
        ok(EntityKind::Task, "waiting_on", json!(null));
        bad(EntityKind::Task, "waiting_on", json!(""));
        bad(EntityKind::Task, "waiting_on", json!("  "));
        bad(
            EntityKind::Task,
            "waiting_on",
            json!("a".repeat(MAX_TITLE_CHARS + 1)),
        );
        bad(EntityKind::Task, "waiting_on", json!(["Anna"]));
    }

    #[test]
    fn lists_links_phoenix() {
        ok(
            EntityKind::Task,
            "vault_links",
            json!(["Bereiche/Gesundheit.md", "obsidian://open?vault=x"]),
        );
        ok(EntityKind::Task, "vault_links", json!([]));
        bad(
            EntityKind::Task,
            "vault_links",
            json!("Bereiche/Gesundheit.md"),
        );
        bad(EntityKind::Task, "vault_links", json!([""]));
        bad(EntityKind::Task, "vault_links", json!([1]));
        ok(
            EntityKind::Task,
            "links",
            json!([{"url": "https://example.org"}, {"url": "https://example.org/a", "title": "A"}]),
        );
        bad(EntityKind::Task, "links", json!([{"url": "example.org"}]));
        bad(
            EntityKind::Task,
            "links",
            json!([{"url": "https://example.org", "extra": 1}]),
        );
        bad(EntityKind::Task, "links", json!([{"title": "x"}]));
        ok(EntityKind::Task, "blocked_by", json!([ID]));
        ok(EntityKind::Task, "blocked_by", json!([]));
        ok(EntityKind::Task, "blocked_by", json!(null));
        bad(EntityKind::Task, "blocked_by", json!(ID));
        bad(EntityKind::Task, "blocked_by", json!([ID, ID]));
        bad(EntityKind::Task, "blocked_by", json!(["ZUN-1"]));
        bad(EntityKind::Task, "blocked_by", json!([ID.to_uppercase()]));
        let many: Vec<String> = (0..=MAX_BLOCKED_BY)
            .map(|_| crate::ids::Id::new().to_string())
            .collect();
        bad(EntityKind::Task, "blocked_by", json!(many));
        ok(
            EntityKind::Task,
            "phoenix",
            json!({"role": "flamme", "fire": "2026-W45"}),
        );
        ok(EntityKind::Task, "phoenix", json!(null));
        bad(
            EntityKind::Task,
            "phoenix",
            json!({"role": "glut", "fire": "2026-W45"}),
        );
        bad(
            EntityKind::Task,
            "phoenix",
            json!({"role": "flamme", "fire": "2026-45"}),
        );
        bad(EntityKind::Task, "phoenix", json!({"role": "flamme"}));
    }

    #[test]
    fn recurrences() {
        let r = "recurrence";
        for value in [
            json!(null),
            json!({"every": 1, "unit": "day", "from": "due"}),
            json!({"from": "done", "unit": "year", "every": 999}),
            json!({"every": 2, "unit": "week", "weekdays": ["th", "mo"], "from": "due"}),
            json!({"every": 1, "unit": "week", "weekdays": ["mo", "tu", "we", "th", "fr", "sa", "su"], "from": "done"}),
            json!({"every": 1, "unit": "month", "day": "last", "from": "due"}),
            json!({"every": 3, "unit": "month", "day": 31, "from": "done"}),
            json!({"every": 1, "unit": "month", "day": 1, "from": "due"}),
            json!({"every": 1, "unit": "year", "day": 28, "from": "due"}),
            json!({"every": 2, "unit": "year", "day": "last", "from": "done"}),
            json!({"every": 1, "unit": "month", "day": "last_workday", "from": "due"}),
        ] {
            ok(EntityKind::Task, r, value);
        }
        for value in [
            json!("monatlich"),
            json!([]),
            json!({}),
            json!({"every": 0, "unit": "day", "from": "due"}),
            json!({"every": 1000, "unit": "day", "from": "due"}),
            json!({"every": -1, "unit": "day", "from": "due"}),
            json!({"every": 1.5, "unit": "day", "from": "due"}),
            json!({"every": "1", "unit": "day", "from": "due"}),
            json!({"unit": "day", "from": "due"}),
            json!({"every": 1, "unit": "hour", "from": "due"}),
            json!({"every": 1, "from": "due"}),
            json!({"every": 1, "unit": "day"}),
            json!({"every": 1, "unit": "day", "from": "start"}),
            json!({"every": 1, "unit": "day", "from": "due", "until": "2027-01-01"}),
            json!({"every": 1, "unit": "week", "weekdays": [], "from": "due"}),
            json!({"every": 1, "unit": "week", "weekdays": ["mo", "mo"], "from": "due"}),
            json!({"every": 1, "unit": "week", "weekdays": ["montag"], "from": "due"}),
            json!({"every": 1, "unit": "week", "weekdays": ["MO"], "from": "due"}),
            json!({"every": 1, "unit": "week", "weekdays": "mo", "from": "due"}),
            json!({"every": 1, "unit": "week", "weekdays": null, "from": "due"}),
            json!({"every": 1, "unit": "day", "weekdays": ["mo"], "from": "due"}),
            json!({"every": 1, "unit": "month", "weekdays": ["mo"], "from": "due"}),
            json!({"every": 1, "unit": "month", "day": 0, "from": "due"}),
            json!({"every": 1, "unit": "month", "day": 32, "from": "due"}),
            json!({"every": 1, "unit": "month", "day": "first", "from": "due"}),
            json!({"every": 1, "unit": "month", "day": "last_weekday", "from": "due"}),
            json!({"every": 1, "unit": "week", "day": "last_workday", "from": "due"}),
            json!({"every": 1, "unit": "month", "day": "15", "from": "due"}),
            json!({"every": 1, "unit": "month", "day": null, "from": "due"}),
            json!({"every": 1, "unit": "month", "day": 15, "weekdays": ["mo"], "from": "due"}),
            json!({"every": 1, "unit": "day", "day": 29, "from": "due"}),
            json!({"every": 1, "unit": "week", "day": "last", "from": "due"}),
            json!({"every": 1, "unit": "year", "day": 0, "from": "due"}),
            json!({"every": 1, "unit": "year", "weekdays": ["mo"], "from": "due"}),
        ] {
            assert_eq!(
                bad(EntityKind::Task, r, value.clone()),
                RejectCode::InvalidValue,
                "{value}"
            );
        }
        let message = |value: Value| {
            validate_field_value(EntityKind::Task, r, &value)
                .unwrap_err()
                .message
        };
        assert!(
            message(json!({"every": 1, "unit": "day", "weekdays": ["mo"], "from": "due"}))
                .contains("wöchentlich")
        );
        assert!(
            message(json!({"every": 1, "unit": "week", "day": 1, "from": "due"}))
                .contains("monatlichen und jährlichen")
        );
        assert!(message(json!({"every": 1, "unit": "day", "from": "due", "x": 1})).contains("„x“"));
        ok(EntityKind::Task, "recurrence_prev", json!(ID));
        ok(EntityKind::Task, "recurrence_prev", json!(null));
        bad(EntityKind::Task, "recurrence_prev", json!("ZUN-1"));
    }

    #[test]
    fn planning_fields() {
        ok(EntityKind::Task, "planned_on", json!("2026-11-23"));
        ok(EntityKind::Task, "planned_on", json!(null));
        bad(EntityKind::Task, "planned_on", json!("23.11.2026"));
        bad(EntityKind::Task, "planned_on", json!("2026-02-30"));
        ok(EntityKind::Task, "day_rank", json!("a0"));
        bad(EntityKind::Task, "day_rank", json!(1));
        ok(EntityKind::Task, "goal_id", json!(ID));
        ok(EntityKind::Task, "goal_id", json!(null));
        bad(EntityKind::Task, "goal_id", json!("ZUN-1"));
        let interval = |start: &str, end: &str| json!({"start": start, "end": end});
        ok(
            EntityKind::Task,
            "flame_log",
            json!([interval("2026-11-23T08:00:00Z", "2026-11-23T08:15:00Z")]),
        );
        ok(EntityKind::Task, "flame_log", json!([]));
        ok(EntityKind::Task, "flame_log", json!(null));
        bad(
            EntityKind::Task,
            "flame_log",
            json!([interval("2026-11-23T08:15:00Z", "2026-11-23T08:00:00Z")]),
        );
        bad(
            EntityKind::Task,
            "flame_log",
            json!([interval("2026-11-23T08:00:00Z", "2026-11-23T08:00:00Z")]),
        );
        bad(
            EntityKind::Task,
            "flame_log",
            json!([interval("2026-11-23", "2026-11-24")]),
        );
        bad(
            EntityKind::Task,
            "flame_log",
            json!([{"start": "2026-11-23T08:00:00Z", "end": "2026-11-23T09:00:00Z", "x": 1}]),
        );
        bad(EntityKind::Task, "flame_log", json!({"start": "x"}));
        let many: Vec<Value> = (0..1001)
            .map(|_| interval("2026-11-23T08:00:00Z", "2026-11-23T08:15:00Z"))
            .collect();
        bad(EntityKind::Task, "flame_log", Value::Array(many.clone()));
        ok(
            EntityKind::Task,
            "flame_log",
            Value::Array(many[..1000].to_vec()),
        );
    }

    #[test]
    fn recurrence_typed_view_round_trips() {
        let wire = json!({"every": 2, "unit": "week", "weekdays": ["th", "mo"], "from": "due"});
        let r: Recurrence = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(r.every, 2);
        assert_eq!(r.unit, RecurrenceUnit::Week);
        assert_eq!(r.weekdays, Some(vec![WeekdayCode::Th, WeekdayCode::Mo]));
        assert_eq!(r.day, None);
        assert_eq!(r.from, RecurrenceFrom::Due);
        assert_eq!(Value::from(r), wire);
        let wire = json!({"every": 1, "unit": "month", "day": "last", "from": "done"});
        let r: Recurrence = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(r.day, Some(MonthDay::Last));
        assert_eq!(Value::from(r), wire);
        let r: Recurrence =
            serde_json::from_value(json!({"every": 1, "unit": "month", "day": 31, "from": "due"}))
                .unwrap();
        assert_eq!(r.day, Some(MonthDay::Day(31)));
        assert_eq!(Value::from(MonthDay::Day(31)), json!(31));
        assert!(serde_json::from_value::<Recurrence>(json!({"every": 1, "unit": "day"})).is_err());
        for code in WeekdayCode::ALL {
            assert_eq!(WeekdayCode::of(code.weekday()), *code);
        }
    }

    #[test]
    fn repo_and_urls() {
        ok(EntityKind::Project, "repo", json!("rubeen/zunder"));
        ok(EntityKind::Project, "repo", json!("some-org/my.repo_name"));
        bad(EntityKind::Project, "repo", json!("zunder"));
        bad(EntityKind::Project, "repo", json!("a/b/c"));
        bad(EntityKind::Project, "repo", json!("-a/b"));
        bad(EntityKind::Project, "repo", json!("https://github.com/a/b"));
        ok(
            EntityKind::Task,
            "pr_url",
            json!("https://github.com/owner/repo/pull/1"),
        );
        bad(
            EntityKind::Task,
            "pr_url",
            json!("github.com/owner/repo/pull/1"),
        );
        bad(EntityKind::Task, "pr_url", json!("ftp://example.org/x"));
    }

    #[test]
    fn pr_urls() {
        let pr = |n: usize| format!("https://github.com/owner/repo/pull/{n}");
        ok(EntityKind::Task, "pr_urls", json!([]));
        ok(EntityKind::Task, "pr_urls", Value::Null);
        ok(
            EntityKind::Task,
            "pr_urls",
            json!([pr(1), "https://github.com/owner/other/pull/1"]),
        );
        let max: Vec<String> = (1..=MAX_TASK_PR_URLS).map(pr).collect();
        ok(EntityKind::Task, "pr_urls", json!(max));
        let too_many: Vec<String> = (1..=MAX_TASK_PR_URLS + 1).map(pr).collect();
        bad(EntityKind::Task, "pr_urls", json!(too_many));
        bad(EntityKind::Task, "pr_urls", json!([pr(1), pr(1)]));
        bad(EntityKind::Task, "pr_urls", json!(["ftp://example.org/x"]));
        bad(
            EntityKind::Task,
            "pr_urls",
            json!(["github.com/o/r/pull/1"]),
        );
        bad(EntityKind::Task, "pr_urls", json!([1]));
        bad(EntityKind::Task, "pr_urls", json!(pr(1)));
    }

    #[test]
    fn session_url_and_ask_summary() {
        ok(
            EntityKind::Task,
            "session_url",
            json!("https://claude.ai/code/session_01abc"),
        );
        bad(
            EntityKind::Task,
            "session_url",
            json!("claude.ai/code/session_01abc"),
        );
        ok(
            EntityKind::Task,
            "ask_summary",
            json!("Postgres oder SQLite für den Cache?"),
        );
        ok(
            EntityKind::Task,
            "ask_summary",
            json!("a".repeat(MAX_ASK_SUMMARY_CHARS)),
        );
        bad(
            EntityKind::Task,
            "ask_summary",
            json!("a".repeat(MAX_ASK_SUMMARY_CHARS + 1)),
        );
        bad(EntityKind::Task, "ask_summary", json!("   "));
        bad(
            EntityKind::Task,
            "ask_summary",
            json!("Zeile eins\nZeile zwei"),
        );
    }

    #[test]
    fn deleted_and_text() {
        ok(EntityKind::Task, "deleted", json!(true));
        ok(EntityKind::Task, "deleted", json!(false));
        ok(EntityKind::Area, "deleted", json!(null));
        bad(EntityKind::Task, "deleted", json!("true"));
        ok(EntityKind::Task, "description", json!("# Markdown"));
        bad(EntityKind::Task, "description", json!(["x"]));
        ok(EntityKind::Task, "rank", json!("a0"));
        ok(EntityKind::Task, "clickup_id", json!("86abc"));
    }
}
