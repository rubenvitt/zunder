// Wire types mirroring the implementation contract (section 2 and 3).

import type { Answers, Ask } from "./ask";

/** HLC string "<wall_ms:13>:<counter:5>:<node>". */
export type Hlc = string;

export type EntityKind = "area" | "project" | "task" | "comment" | "goal";

export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

export interface Op {
  op_id: string;
  entity: EntityKind;
  entity_id: string;
  field: string;
  value: JsonValue;
  hlc: Hlc;
}

// ---- Field value types -------------------------------------------------

export type AreaState = "active" | "archived";
export type ProjectStatus = "active" | "paused" | "completed";
export type ProjectKind = "standard" | "dev";
export type ProjectView = "list" | "board";
/** State of a goal (core: model::GoalState). */
export type GoalState = "active" | "closed";
export type TaskType = "aufgabe" | "bug" | "feature";
export type TaskStatus = "open" | "in_progress" | "feedback" | "review" | "blocked" | "done" | "dropped";
export type PhoenixRole = "feuer_schritt" | "flamme";
/** Weight for the owner after Covey's quadrants (core: model::Weight). */
export type Weight = "brand" | "glut" | "rauch" | "asche";
/** Whom a task is for (core: model::ForWhom). */
export type ForWhom = "mich" | "uns" | "andere";
export type RecurrenceUnit = "day" | "week" | "month" | "year";
export type RecurrenceFrom = "due" | "done";
export type WeekdayCode = "mo" | "tu" | "we" | "th" | "fr" | "sa" | "su";

export type Location =
  | { kind: "inbox" }
  | { kind: "loose" }
  | { kind: "area"; id: string }
  | { kind: "project"; id: string };

export interface Link {
  url: string;
  title?: string;
}

export interface Phoenix {
  role: PhoenixRole;
  fire: string;
}

/** Day of the month of a recurrence: a fixed day, the last day or the last workday (Monday to Friday, no holidays). */
export type MonthDay = number | "last" | "last_workday";

/**
 * Recurrence of a task (contract 2.4): every `every` units, optionally on given weekdays
 * (weekly) or a given day of the month (monthly, yearly), anchored at the due date or the completion.
 */
export interface Recurrence {
  every: number;
  unit: RecurrenceUnit;
  /** Only with unit "week": non-empty, distinct, in stored order. */
  weekdays?: WeekdayCode[];
  /** Only with unit "month" or "year" (yearly: in the month of the due date): 1–31 (shorter months: their last day), "last" or "last_workday" (last Monday to Friday). */
  day?: MonthDay;
  from: RecurrenceFrom;
}

export const AREA_STATES: readonly AreaState[] = ["active", "archived"];
export const PROJECT_STATUSES: readonly ProjectStatus[] = ["active", "paused", "completed"];
export const PROJECT_KINDS: readonly ProjectKind[] = ["standard", "dev"];
export const PROJECT_VIEWS: readonly ProjectView[] = ["list", "board"];
export const GOAL_STATES: readonly GoalState[] = ["active", "closed"];
/** Highest value of a goal's `lead_per_week` (core: model::MAX_LEAD_PER_WEEK). */
export const MAX_LEAD_PER_WEEK = 99;

/** Most Timing projects one goal may name (core: model::MAX_TIMING_PROJECTS). */
export const MAX_TIMING_PROJECTS = 50;

/**
 * A goal's project: Timing self link `/projects/<digits>` or an r-worktime path
 * as r-worktime writes it, `Arbeit ▸ Kunde` (core: model::is_timing_project_ref).
 */
export function isTimingProjectRef(v: unknown): v is string {
  if (typeof v !== "string") return false;
  if (/^\/projects\/[0-9]+$/.test(v)) return true;
  const path = v
    .split("▸")
    .map((s) => s.trim())
    .filter((s) => s.length > 0)
    .join(" ▸ ");
  return path === v && path.length > 0 && !path.startsWith("/") && [...path].length <= 500 && !/[\u0000-\u001f\u007f-\u009f]/.test(path);
}
export const TASK_TYPES: readonly TaskType[] = ["aufgabe", "bug", "feature"];
export const TASK_STATUSES: readonly TaskStatus[] = ["open", "in_progress", "feedback", "review", "blocked", "done", "dropped"];

/** Statuses only dev projects allow: an agent waits on the owner's answer, or a PR on its review. */
export const DEV_STATUSES: readonly TaskStatus[] = ["feedback", "review"];
export const PHOENIX_ROLES: readonly PhoenixRole[] = ["feuer_schritt", "flamme"];
export const WEIGHTS: readonly Weight[] = ["brand", "glut", "rauch", "asche"];
export const FOR_WHOMS: readonly ForWhom[] = ["mich", "uns", "andere"];
/** Highest value of `deferrals` (core: model::MAX_DEFERRALS). */
export const MAX_DEFERRALS = 9999;
export const RECURRENCE_UNITS: readonly RecurrenceUnit[] = ["day", "week", "month", "year"];
export const RECURRENCE_FROMS: readonly RecurrenceFrom[] = ["due", "done"];
export const WEEKDAY_CODES: readonly WeekdayCode[] = ["mo", "tu", "we", "th", "fr", "sa", "su"];

export const AREA_FIELDS = ["name", "state", "vault_path", "deleted"] as const;
export const PROJECT_FIELDS = ["name", "area_id", "status", "kind", "repo", "description", "view", "key", "deleted"] as const;
export const TASK_FIELDS = [
  "title",
  "description",
  "type",
  "status",
  "location",
  "parent_id",
  "due",
  "remind_at",
  "vault_links",
  "links",
  "phoenix",
  "claimed_by",
  "claim_expires_at",
  "plan",
  "branch",
  "pr_url",
  "pr_urls",
  "session_url",
  "ask_summary",
  "timing_ref",
  "flame_started_at",
  "flame_ended_at",
  "clickup_id",
  "rank",
  "undated_ack",
  "recurrence",
  "recurrence_prev",
  "blocked_by",
  "weight",
  "for_whom",
  "deferrals",
  "waiting_on",
  "goal_id",
  "planned_on",
  "day_rank",
  "flame_log",
  "ref",
  "source",
  "deleted",
] as const;

export const COMMENT_FIELDS = ["task_id", "body", "author", "ask", "answers", "deleted"] as const;

export const GOAL_FIELDS = [
  "name",
  "emoji",
  "lead",
  "lead_per_week",
  "storm",
  "starts_on",
  "ends_on",
  "state",
  "rank",
  "timing_projects",
  "deleted",
] as const;

export type AreaField = (typeof AREA_FIELDS)[number];
export type ProjectField = (typeof PROJECT_FIELDS)[number];
export type TaskField = (typeof TASK_FIELDS)[number];
export type CommentField = (typeof COMMENT_FIELDS)[number];
export type GoalField = (typeof GOAL_FIELDS)[number];

export const FIELDS_BY_ENTITY: Record<EntityKind, readonly string[]> = {
  area: AREA_FIELDS,
  project: PROJECT_FIELDS,
  task: TASK_FIELDS,
  comment: COMMENT_FIELDS,
  goal: GOAL_FIELDS,
};

// ---- Materialized entities (winning values with defaults applied) ------

interface EntityMeta {
  id: string;
  deleted: boolean;
  /** Smallest known HLC of the entity. */
  created_hlc: Hlc;
  /** Largest known HLC of the entity. */
  updated_hlc: Hlc;
}

export interface Area extends EntityMeta {
  name: string;
  state: AreaState;
  vault_path: string | null;
}

export interface Project extends EntityMeta {
  name: string;
  area_id: string;
  status: ProjectStatus;
  kind: ProjectKind;
  repo: string | null;
  description: string | null;
  view: ProjectView;
  /** Prefix of the task references (`ZUN` → `ZUN-42`). */
  key: string | null;
}

export interface Task extends EntityMeta {
  title: string;
  description: string | null;
  type: TaskType;
  status: TaskStatus;
  location: Location;
  parent_id: string | null;
  due: string | null;
  remind_at: string | null;
  vault_links: string[];
  links: Link[];
  phoenix: Phoenix | null;
  claimed_by: string | null;
  claim_expires_at: string | null;
  plan: string | null;
  branch: string | null;
  pr_url: string | null;
  /** Further PRs besides `pr_url`, e.g. in other repos. */
  pr_urls: string[];
  session_url: string | null;
  ask_summary: string | null;
  timing_ref: string | null;
  flame_started_at: string | null;
  flame_ended_at: string | null;
  clickup_id: string | null;
  rank: string | null;
  /** When the task was marked as deliberately undated ("bewusst undatiert"). */
  undated_ack: string | null;
  /** Set = the task is recurring. */
  recurrence: Recurrence | null;
  /** Previous instance of the series, written by the server only (may name a deleted task). */
  recurrence_prev: string | null;
  /** IDs of the tasks this one waits for, as stored (may name deleted tasks, which no longer block). */
  blocked_by: string[];
  /** Weight for the owner; null = not weighed. */
  weight: Weight | null;
  /** Whom the task is for; null = not stated. */
  for_whom: ForWhom | null;
  /** How often the task was put off with "Heute nicht" (0 = never). */
  deferrals: number;
  /** Who has the decision (a name, e.g. after handing a Rauch task back); null = nobody. */
  waiting_on: string | null;
  /** The goal the task serves (may name a deleted goal). */
  goal_id: string | null;
  /** The day the task is planned for ("Heute"), YYYY-MM-DD; null = not planned. */
  planned_on: string | null;
  /** Order among the tasks of the planned day. */
  day_rank: string | null;
  /** Finished flames; written by the server only. */
  flame_log: FlameInterval[];
  /** Reference such as `ZUN-42`, assigned by the server (never by a client). */
  ref: string | null;
  /** Which client created the task (Zunder, Claude, an intake channel); written by the server only. */
  source: string | null;
  /** HLC of the winning status op, or created_hlc when the status was never set. */
  status_hlc: Hlc;
}

/** A finished flame (core: model::FlameInterval), both RFC 3339. */
export interface FlameInterval {
  start: string;
  end: string;
}

export interface Comment extends EntityMeta {
  task_id: string;
  /** Markdown. */
  body: string;
  /** Agent or tool that wrote it; null = the owner. */
  author: string | null;
  /** Structured question (null = plain text or malformed). */
  ask: Ask | null;
  /** Structured answer (null = plain text or malformed). */
  answers: Answers | null;
}

export interface Goal extends EntityMeta {
  name: string;
  emoji: string | null;
  lead: string | null;
  /** 1 to 99; null = not set. */
  lead_per_week: number | null;
  storm: string | null;
  /** Calendar date YYYY-MM-DD. */
  starts_on: string | null;
  /** Calendar date YYYY-MM-DD. */
  ends_on: string | null;
  state: GoalState;
  rank: string | null;
  /** Timing project self links (`/projects/1`) whose time entries count for the goal; Claude keeps them. */
  timing_projects: string[];
}

// ---- HTTP API payloads ---------------------------------------------------

export interface SnapshotField {
  value: JsonValue;
  hlc: Hlc;
  /** Not part of the minimal contract; used for the op_id tie-break when the server sends it. */
  op_id?: string;
}

export interface SnapshotEntity {
  entity: EntityKind;
  entity_id: string;
  /** Smallest HLC of any op of the entity (derived created_at); optional for older servers. */
  created_hlc?: Hlc;
  fields: Record<string, SnapshotField>;
}

export interface Snapshot {
  cursor: number;
  entities: SnapshotEntity[];
}

export interface Rejection {
  op_id: string;
  code: string;
  message: string;
}

export interface Warning {
  entity_id: string;
  code: string;
  message: string;
}

export interface PushRequest {
  client_id: string;
  ops: Op[];
}

export interface PushResponse {
  accepted: string[];
  rejected: Rejection[];
  warnings: Warning[];
  cursor: number;
}

export interface PullResponse {
  ops: { seq: number; op: Op }[];
  cursor: number;
  has_more: boolean;
}

/** One commit of an agent (MCP tool call) in `GET /api/agent-log`. */
export interface AgentAction {
  /** Largest `seq` of the commit. */
  seq: number;
  /** mcp:<token> | mcp:oauth:<client> */
  source: string;
  /** RFC 3339 (UTC). */
  received_at: string;
  changes: AgentChange[];
}

/** The operations of one commit on one entity. */
export interface AgentChange {
  entity: EntityKind;
  entity_id: string;
  /** The commit created the entity. */
  created: boolean;
  ops: Op[];
}

export interface AgentLogPage {
  /** Newest first. */
  actions: AgentAction[];
  /** `before` for older actions; null at the end. */
  next_before: number | null;
}

export interface HistoryEntry {
  seq: number;
  op: Op;
  /** web | api:<token> | mcp:<token> | server */
  source: string;
  /** RFC 3339 (UTC), when the server received the op. */
  received_at?: string;
}

/**
 * Answer of flame/start|stop (contract 4.2), reduced to what the UI reads. The Timing
 * part tells whether a Timing timer was started/stopped; a failure is not an HTTP error.
 */
export interface FlameResult {
  unchanged?: boolean;
  timing?: { configured?: boolean; used?: boolean; error?: string | null };
}

export interface Me {
  user_id: string;
  name: string;
  email: string;
}

export interface ApiToken {
  id: string;
  name: string;
  created_at?: string;
  last_used_at?: string | null;
}

export interface CreatedToken extends ApiToken {
  token: string;
}

/** An intake channel: lets another server create tasks in one project, see `GET /api/intake/channels`. */
export interface IntakeChannel {
  id: string;
  name: string;
  project_id: string;
  /** Name of the target project; null when the server does not know it. */
  project_name: string | null;
  created_at?: string;
  last_used_at?: string | null;
}

/** A newly created intake channel; `token` (`zi_…`) is shown only once. */
export interface CreatedIntakeChannel extends IntakeChannel {
  token: string;
}

/** A Glut task picked for "Erst für dich" on one day (client's calendar day). */
export interface FocusChoice {
  on: string;
  task_id: string;
}

/** "Erst für dich" in Heute, see `GET /api/settings/focus` (days are the client's calendar days). */
export interface FocusSettings {
  dismissed_on: string | null;
  chosen: FocusChoice | null;
}

/** `PUT /api/settings/focus`: a missing field stays, null removes it. */
export interface FocusSettingsUpdate {
  dismissed_on?: string | null;
  chosen?: FocusChoice | null;
}

/**
 * Fokus der Woche, see `GET /api/week-focus` (VCP-166): set in Laterne, shown read-only in
 * Heute. The server answers null unless `week` is its current ISO week.
 */
export interface WeekFocus {
  week: string;
  text: string;
  url: string | null;
  updated_at: string;
}

/** Where an effective setting comes from: the settings view or an environment variable. */
export type SettingSource = "settings" | "env";

/** Timing bridge settings, see `GET /api/settings/timing` (never contains the token itself). */
export interface TimingSettings {
  configured: boolean;
  token_source: SettingSource | null;
  /** Last characters of the token in effect, e.g. "…abcd". */
  token_hint: string | null;
  project: string | null;
  project_source: SettingSource | null;
  /** Whether stored settings override the environment. */
  overridden: boolean;
  env_token: boolean;
  env_project: string | null;
}

/** `PUT /api/settings/timing`: missing/empty token keeps it; missing project keeps it, "" removes it. */
export interface TimingSettingsUpdate {
  token?: string;
  project?: string;
}

/** A Timing project, see `GET /api/settings/timing/projects`. */
export interface TimingProject {
  /** Self link, e.g. "/projects/1"; what the settings store. */
  self: string;
  title: string;
  /** Titles from the root project down to this one. */
  title_chain: string[];
  color: string | null;
}

/** `POST /api/settings/timing/check`. */
export interface TimingCheck {
  ok: boolean;
  error: string | null;
}

/** GitHub token for PR status, see `GET /api/settings/github` (never contains the token itself). */
export interface GithubSettings {
  configured: boolean;
  token_source: SettingSource | null;
  /** Last characters of the token in effect, e.g. "…abcd". */
  token_hint: string | null;
  /** Whether a stored token overrides `ZUNDER_GITHUB_TOKEN`. */
  overridden: boolean;
  env_token: boolean;
  /** GitHub page that creates a fine-grained token with the needed permissions preselected. */
  create_url: string;
  /** Same for a classic token (`repo`). */
  create_classic_url: string;
}

/** `POST /api/settings/github/check`. */
export interface GithubCheck {
  ok: boolean;
  /** Account the token belongs to. */
  login: string | null;
  error: string | null;
}

/** Calendar feed, see `GET /api/settings/calendar` (never contains the feed URL). */
export interface CalendarSettings {
  enabled: boolean;
  created_at: string | null;
}

/** `POST /api/settings/calendar`: a new feed token; its URLs are shown only in this answer. */
export interface CreatedCalendarFeed extends CalendarSettings {
  /** Flames only. */
  url: string;
  /** Flames and every other task with a due time. */
  url_all: string;
}

/** A device logged in with the Zunder app, see `GET /api/devices`. */
export interface Device {
  id: string;
  name: string;
  created_at?: string;
  last_used_at?: string | null;
}

/** An app connected via OAuth (e.g. a claude.ai connector), see `GET /api/oauth/clients`. */
export interface OAuthClient {
  id: string;
  name: string;
  redirect_uris: string[];
  created_at?: string;
  last_used_at?: string | null;
}

/** Proposals at or above one probability threshold. */
export interface ThresholdTally {
  min_probability: number;
  decided: number;
  followed: number;
}

/** How often stored proposals were followed, per question. */
export interface SuggestionTally {
  /** Proposals the owner has decided on since (the task has a value now). */
  decided: number;
  /** Of those, how many equal the proposal. */
  followed: number;
  /** The same per threshold (p ≥ 0, 0.5, 0.6, 0.7, 0.8, 0.9). */
  by_threshold: ThresholdTally[];
  /** Proposals the UI set by itself (not in `decided`). */
  auto_set: number;
  /** Of those, how many the owner has changed since. */
  auto_changed: number;
}

export interface SuggestionStats {
  /** Tasks with a stored proposal. */
  asked: number;
  weight: SuggestionTally;
  for_whom: SuggestionTally;
  place: SuggestionTally;
  input_tokens: number;
}

/** `GET /api/jev`: whether Jev is set up, for every UI (browser and app). */
export interface JevStatus {
  configured: boolean;
  /** From this probability on, a proposal for an empty field is set without a tap. */
  auto_apply_min_probability: number;
}

/** State of a linked GitHub pull request. */
export type PrState = "draft" | "open" | "merged" | "closed";
/** Review of an open PR: asked for, approved or changes wanted. */
export type PrReview = "requested" | "approved" | "changes_requested";
/** Rollup of the CI checks of the PR's last commit. */
export type PrChecks = "pending" | "success" | "failure";

export interface PrStatus {
  number: number;
  title: string;
  state: PrState;
  review: PrReview | null;
  checks: PrChecks | null;
}

/**
 * `POST /api/pr-status`: status per PR link as sent. Links that are no GitHub
 * PR are missing; `null` = GitHub does not know the PR or the token may not read
 * it. `configured: false` = no GitHub token on the server, nothing was asked.
 */
export interface PrStatuses {
  configured: boolean;
  statuses: Record<string, PrStatus | null>;
}

/**
 * `GET /api/goal-hours`: Timing time entries per active goal in an ISO week, in minutes. Goals without
 * projects or without time are missing. `not_configured` = no Timing token, `unavailable` = Timing did
 * not answer (then `message`); `goals` is empty in both cases.
 */
export interface GoalHours {
  week: string;
  status: "ok" | "not_configured" | "unavailable";
  goals: Record<string, number>;
  message?: string;
  /** Backend asked; missing without one or from an older server (then read as Timing). */
  source?: HoursSource;
}

/** Where hours come from: Timing or r-worktime. */
export type HoursSource = "timing" | "worktime";

/**
 * `GET /api/day-hours?from&to` (ZUN-67): private r-worktime minutes per day `JJJJ-MM-TT`, without the
 * flame project, for the logbook. Days under a minute are missing. `not_configured` = no r-worktime
 * (also with Timing as backend), `unavailable` = r-worktime did not answer (then `message`).
 */
export interface DayHours {
  status: "ok" | "not_configured" | "unavailable";
  days: Record<string, number>;
  message?: string;
}

/** `GET /api/settings/jev`: the decision model for proposals. Never contains the key. */
export interface JevSettings {
  configured: boolean;
  token_hint: string | null;
  /** Pinned version in effect, e.g. "jev-1.14.0". */
  model: string;
  default_model: string;
  /** Areas whose tasks, projects and names never go to Jev. */
  private_area_ids: string[];
  stats: SuggestionStats;
}

/** `PUT /api/settings/jev`: missing/empty token keeps it; model "" = default; private_area_ids replaces the list. */
export interface JevSettingsUpdate {
  token?: string;
  model?: string;
  private_area_ids?: string[];
}

export interface PlaceProposal {
  kind: "area" | "project";
  id: string;
  name: string;
}

/** Fields the UI sets from a proposal without a tap. */
export type SuggestionAuto = "weight" | "for_whom";

/** `GET`/`POST /api/tasks/{id}/suggestion`: Jev's proposal for an open root task (place only in the inbox). */
export interface Suggestion {
  task_id: string;
  model: string;
  created_at: string;
  /** null: the model found it unclear. */
  weight: Weight | null;
  weight_probabilities: Record<string, number>;
  for_whom: ForWhom | null;
  for_whom_probabilities: Record<string, number>;
  /** null: nothing fits. */
  place: PlaceProposal | null;
  place_probabilities: Record<string, number>;
  weight_probability: number | null;
  for_whom_probability: number | null;
  place_probability: number | null;
  input_tokens: number;
  /** Set without a tap: the field was empty when asked and the proposal is sure enough. Missing in old proposals. */
  auto?: SuggestionAuto[];
}

/** One of Claude's proposals over MCP (ZUN-74), as `GET /api/tasks/{id}/proposals` and `GET /api/today/proposals` give it. */
export interface ClaudeProposal {
  task_id: string;
  /** Only day proposals: JJJJ-MM-TT. */
  day?: string;
  /** Goal: a goal ID or "none"; day: the position (from 0); null: unclear. */
  value: string | null;
  confidence: number | null;
  /** One sentence, always there. */
  reason: string;
  agent: string;
  /** Zunder took it over (goal set, entry planned). */
  auto: boolean;
  created_at: number;
}

/** `GET /api/tasks/{id}/proposals`: Claude's last goal proposal. */
export interface TaskProposals {
  goal: ClaudeProposal | null;
}

/** `GET /api/today/proposals?date=`: the entries of Claude's last plan for the day, in order. */
export interface DayProposals {
  date: string;
  min_confidence: number;
  entries: ClaudeProposal[];
}

/** `GET /api/settings/ki`: thresholds and follow rate of Claude's proposals. */
export interface KiSettings {
  goal_min_confidence: number;
  day_min_confidence: number;
  default_min_confidence: number;
  stats: {
    goal_asked: number;
    goal: SuggestionTally;
    day_asked: number;
    day: SuggestionTally;
  };
}

/** `PUT /api/settings/ki`: a missing field stays, null resets it to the default. */
export interface KiSettingsUpdate {
  goal_min_confidence?: number | null;
  day_min_confidence?: number | null;
}

/** One question of a Jev eval run: `hits.decided` = proposals, `hits.followed` = correct. */
export interface JevEvalQuestion {
  /** Answered cases whose answer is known. */
  known: number;
  /** Of those, answered "unklar"/"nichts". */
  unclear: number;
  hits: SuggestionTally;
}

export interface JevEvalAnswer {
  expected: string | null;
  proposed: string | null;
  probability: number | null;
}

export interface JevEvalRow {
  task_id: string;
  title: string;
  weight: JevEvalAnswer;
  for_whom: JevEvalAnswer;
  place: JevEvalAnswer;
}

/** `POST /api/settings/jev/eval`: Jev against already sorted tasks; nothing is stored. */
export interface JevEval {
  model: string;
  asked: number;
  failed: number;
  errors: string[];
  input_tokens: number;
  weight: JevEvalQuestion;
  for_whom: JevEvalQuestion;
  place: JevEvalQuestion;
  cases: JevEvalRow[];
}

/** Answer of `POST /api/files`: a stored image (pasted screenshot). */
export interface UploadedFile {
  /** SHA-256 of the bytes, lowercase hex. */
  id: string;
  /** `/api/files/<id>`, the reference written into Markdown. */
  url: string;
  mime: string;
  size: number;
}
