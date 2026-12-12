// Materializes merged entity states into typed entities with contract defaults.
// Malformed values (which the server should never accept) fall back to defaults
// instead of crashing the UI.

import { isDateOnly } from "./dates";
import type { EntityState } from "./merge";
import { parseAnswers, parseAsk } from "./ask";
import { parseRecurrence } from "./recurrence";
import {
  AREA_STATES,
  FOR_WHOMS,
  GOAL_STATES,
  isTimingProjectRef,
  MAX_DEFERRALS,
  MAX_LEAD_PER_WEEK,
  PHOENIX_ROLES,
  PROJECT_KINDS,
  PROJECT_STATUSES,
  PROJECT_VIEWS,
  TASK_STATUSES,
  TASK_TYPES,
  WEIGHTS,
  type Area,
  type FlameInterval,
  type Comment,
  type Goal,
  type Hlc,
  type JsonValue,
  type Link,
  type Location,
  type Phoenix,
  type Project,
  type Task,
} from "./types";

function value(e: EntityState, field: string): JsonValue | undefined {
  return e.fields[field]?.value;
}

function str(v: JsonValue | undefined): string | null {
  return typeof v === "string" ? v : null;
}

function oneOf<T extends string>(v: JsonValue | undefined, allowed: readonly T[], fallback: T): T {
  return typeof v === "string" && (allowed as readonly string[]).includes(v) ? (v as T) : fallback;
}

function optionalOneOf<T extends string>(v: JsonValue | undefined, allowed: readonly T[]): T | null {
  return typeof v === "string" && (allowed as readonly string[]).includes(v) ? (v as T) : null;
}

/** A whole number from 0 to MAX_DEFERRALS; anything else counts as 0. */
function count(v: JsonValue | undefined): number {
  return typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= MAX_DEFERRALS ? v : 0;
}

/** created = smallest HLC ever applied (contract 2.4), updated = largest field HLC. */
function hlcRange(e: EntityState): { min: Hlc; max: Hlc } {
  let max = e.created_hlc;
  for (const f of Object.values(e.fields)) if (f.hlc > max) max = f.hlc;
  return { min: e.created_hlc, max };
}

export function parseLocation(v: JsonValue | undefined): Location | null {
  if (!v || typeof v !== "object" || Array.isArray(v)) return null;
  const kind = v.kind;
  if (kind === "inbox" || kind === "loose") return { kind };
  if ((kind === "area" || kind === "project") && typeof v.id === "string") return { kind, id: v.id };
  return null;
}

export function parseLinks(v: JsonValue | undefined): Link[] {
  if (!Array.isArray(v)) return [];
  const out: Link[] = [];
  for (const item of v) {
    if (item && typeof item === "object" && !Array.isArray(item) && typeof item.url === "string") {
      out.push(typeof item.title === "string" ? { url: item.url, title: item.title } : { url: item.url });
    }
  }
  return out;
}

export function parsePhoenix(v: JsonValue | undefined): Phoenix | null {
  if (!v || typeof v !== "object" || Array.isArray(v)) return null;
  if (typeof v.fire !== "string") return null;
  const role = v.role;
  if (typeof role !== "string" || !(PHOENIX_ROLES as readonly string[]).includes(role)) return null;
  return { role: role as Phoenix["role"], fire: v.fire };
}

function stringArray(v: JsonValue | undefined): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
}

/** The finished flames; a malformed list counts as empty (like the core's typed view). */
function flameLog(v: JsonValue | undefined): FlameInterval[] {
  if (!Array.isArray(v)) return [];
  const out: FlameInterval[] = [];
  for (const x of v) {
    if (!x || typeof x !== "object" || Array.isArray(x) || typeof x.start !== "string" || typeof x.end !== "string") return [];
    out.push({ start: x.start, end: x.end });
  }
  return out;
}

export function toArea(e: EntityState): Area {
  const { min, max } = hlcRange(e);
  return {
    id: e.id,
    deleted: value(e, "deleted") === true,
    created_hlc: min,
    updated_hlc: max,
    name: str(value(e, "name")) ?? "",
    state: oneOf(value(e, "state"), AREA_STATES, "active"),
    vault_path: str(value(e, "vault_path")),
  };
}

export function toProject(e: EntityState): Project {
  const { min, max } = hlcRange(e);
  const kind = oneOf(value(e, "kind"), PROJECT_KINDS, "standard");
  return {
    id: e.id,
    deleted: value(e, "deleted") === true,
    created_hlc: min,
    updated_hlc: max,
    name: str(value(e, "name")) ?? "",
    area_id: str(value(e, "area_id")) ?? "",
    status: oneOf(value(e, "status"), PROJECT_STATUSES, "active"),
    kind,
    repo: str(value(e, "repo")),
    description: str(value(e, "description")),
    view: oneOf(value(e, "view"), PROJECT_VIEWS, kind === "dev" ? "board" : "list"),
    key: str(value(e, "key")),
  };
}

export function toTask(e: EntityState): Task {
  const { min, max } = hlcRange(e);
  return {
    id: e.id,
    deleted: value(e, "deleted") === true,
    created_hlc: min,
    updated_hlc: max,
    title: str(value(e, "title")) ?? "",
    description: str(value(e, "description")),
    type: oneOf(value(e, "type"), TASK_TYPES, "aufgabe"),
    status: oneOf(value(e, "status"), TASK_STATUSES, "open"),
    location: parseLocation(value(e, "location")) ?? { kind: "inbox" },
    parent_id: str(value(e, "parent_id")),
    due: str(value(e, "due")),
    remind_at: str(value(e, "remind_at")),
    vault_links: stringArray(value(e, "vault_links")),
    links: parseLinks(value(e, "links")),
    phoenix: parsePhoenix(value(e, "phoenix")),
    claimed_by: str(value(e, "claimed_by")),
    claim_expires_at: str(value(e, "claim_expires_at")),
    plan: str(value(e, "plan")),
    branch: str(value(e, "branch")),
    pr_url: str(value(e, "pr_url")),
    pr_urls: stringArray(value(e, "pr_urls")),
    session_url: str(value(e, "session_url")),
    ask_summary: str(value(e, "ask_summary")),
    timing_ref: str(value(e, "timing_ref")),
    flame_started_at: str(value(e, "flame_started_at")),
    flame_ended_at: str(value(e, "flame_ended_at")),
    clickup_id: str(value(e, "clickup_id")),
    rank: str(value(e, "rank")),
    undated_ack: str(value(e, "undated_ack")),
    recurrence: parseRecurrence(value(e, "recurrence")),
    recurrence_prev: str(value(e, "recurrence_prev")),
    blocked_by: stringArray(value(e, "blocked_by")),
    weight: optionalOneOf(value(e, "weight"), WEIGHTS),
    for_whom: optionalOneOf(value(e, "for_whom"), FOR_WHOMS),
    deferrals: count(value(e, "deferrals")),
    waiting_on: str(value(e, "waiting_on")),
    goal_id: str(value(e, "goal_id")),
    planned_on: plainDate(value(e, "planned_on")),
    day_rank: str(value(e, "day_rank")),
    flame_log: flameLog(value(e, "flame_log")),
    ref: str(value(e, "ref")),
    source: str(value(e, "source")),
    status_hlc: e.fields.status?.hlc ?? min,
  };
}

/** A whole number from 1 to MAX_LEAD_PER_WEEK; anything else counts as unset. */
function leadPerWeek(v: JsonValue | undefined): number | null {
  return typeof v === "number" && Number.isInteger(v) && v >= 1 && v <= MAX_LEAD_PER_WEEK ? v : null;
}

/** A calendar date YYYY-MM-DD; anything else counts as unset. */
function plainDate(v: JsonValue | undefined): string | null {
  return typeof v === "string" && isDateOnly(v) ? v : null;
}

/** A list of goal projects (Timing self links or r-worktime paths); anything else counts as none. */
function timingProjects(v: JsonValue | undefined): string[] {
  return Array.isArray(v) && v.every(isTimingProjectRef) ? [...v] : [];
}

export function toGoal(e: EntityState): Goal {
  const { min, max } = hlcRange(e);
  return {
    id: e.id,
    deleted: value(e, "deleted") === true,
    created_hlc: min,
    updated_hlc: max,
    name: str(value(e, "name")) ?? "",
    emoji: str(value(e, "emoji")),
    lead: str(value(e, "lead")),
    lead_per_week: leadPerWeek(value(e, "lead_per_week")),
    storm: str(value(e, "storm")),
    starts_on: plainDate(value(e, "starts_on")),
    ends_on: plainDate(value(e, "ends_on")),
    state: oneOf(value(e, "state"), GOAL_STATES, "active"),
    rank: str(value(e, "rank")),
    timing_projects: timingProjects(value(e, "timing_projects")),
  };
}

export function toComment(e: EntityState): Comment {
  const { min, max } = hlcRange(e);
  return {
    id: e.id,
    deleted: value(e, "deleted") === true,
    created_hlc: min,
    updated_hlc: max,
    task_id: str(value(e, "task_id")) ?? "",
    body: str(value(e, "body")) ?? "",
    author: str(value(e, "author")),
    ask: parseAsk(value(e, "ask")),
    answers: parseAnswers(value(e, "answers")),
  };
}
