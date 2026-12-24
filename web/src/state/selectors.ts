// Task selections for the views. All functions are reactive (read the store).

import { localDate, parseDue } from "../sync/dates";
import { compareHlc } from "../sync/hlc";
import { weekBalance, type WeekBalance } from "../sync/balance";
import { openCommitments } from "../sync/commitments";
import { dayLoads, dueOnDay, type DayLoad } from "../sync/dayload";
import { pickFocus, type Focus } from "../sync/focus";
import { awaitsAnswer } from "../sync/handback";
import { compareTasks, isClosed, isDevLocation, isFlameRunning, isHiddenByAge, rootOf, statusChangedMs, weightRank } from "../sync/derived";
import { todayList } from "../sync/planning";
import type { Location, Task } from "../sync/types";
import { data, now, taskIndex } from "./store";

/** Open tasks in rank order, then recently closed ones (newest first). */
export function sortForList(tasks: Task[]): Task[] {
  const open = tasks.filter((t) => !isClosed(t.status)).sort(compareTasks);
  const closed = tasks.filter((t) => isClosed(t.status)).sort((a, b) => statusChangedMs(b) - statusChangedMs(a));
  return [...open, ...closed];
}

/**
 * A done root in a dev project stays on the board past the 3-day window while something below it
 * is still open; otherwise its open subtasks (a question, a PR in review) would vanish with it.
 */
function keptByOpenWork(t: Task): boolean {
  const index = taskIndex();
  return t.status === "done" && !index.isDeleted(t) && isDevLocation(index.location(t), (id) => data.projects[id]) && index.hasOpenDescendants(t.id);
}

function visibleRoots(filter: (t: Task) => boolean): Task[] {
  const index = taskIndex();
  const nowMs = now();
  const out: Task[] = [];
  for (const t of index.byId.values()) {
    if (!index.isRoot(t) || !filter(t)) continue;
    if (index.isVisible(t, nowMs) || keptByOpenWork(t)) out.push(t);
  }
  return out;
}

/** Board archive: done roots past the 3-day window, most recently closed first. */
function archivedDone(filter: (t: Task) => boolean): Task[] {
  const index = taskIndex();
  const nowMs = now();
  const out: Task[] = [];
  for (const t of index.byId.values()) {
    if (t.status !== "done" || !index.isRoot(t) || index.isDeleted(t) || !isHiddenByAge(t, nowMs)) continue;
    if (filter(t) && !keptByOpenWork(t)) out.push(t);
  }
  // Full HLC, not just its wall time: tasks closed in the same millisecond keep their order.
  return out.sort((a, b) => compareHlc(b.status_hlc, a.status_hlc) || compareTasks(a, b));
}

function atLocation(location: Location) {
  return (t: Task) => {
    const loc = taskIndex().location(t);
    if (loc.kind !== location.kind) return false;
    return loc.kind === "inbox" || loc.kind === "loose" || (loc as { id: string }).id === (location as { id: string }).id;
  };
}

/** Open root tasks per area and project id: the numbers in the tree of Bereiche. */
export function openCountsByPlace(): Map<string, number> {
  const index = taskIndex();
  const nowMs = now();
  const out = new Map<string, number>();
  for (const t of index.byId.values()) {
    if (isClosed(t.status) || !index.isRoot(t) || !index.isVisible(t, nowMs)) continue;
    const loc = index.location(t);
    if (loc.kind === "area" || loc.kind === "project") out.set(loc.id, (out.get(loc.id) ?? 0) + 1);
  }
  return out;
}

export function tasksAt(location: Location): Task[] {
  return sortForList(visibleRoots(atLocation(location)));
}

export function archivedAt(location: Location): Task[] {
  return archivedDone(atLocation(location));
}

/** Inbox wants to reach zero: closed tasks leave it immediately. */
export function inboxTasks(): Task[] {
  return visibleRoots((t) => t.location.kind === "inbox" && !isClosed(t.status)).sort(compareTasks);
}

export function devProjectIds(): Set<string> {
  const ids = new Set<string>();
  for (const p of Object.values(data.projects)) {
    if (!p.deleted && p.kind === "dev" && p.status !== "completed" && data.areas[p.area_id]?.deleted !== true) ids.add(p.id);
  }
  return ids;
}

function inDevProject(ids: Set<string>) {
  return (t: Task) => {
    const loc = taskIndex().location(t);
    return loc.kind === "project" && ids.has(loc.id);
  };
}

export function devTasks(): Task[] {
  return visibleRoots(inDevProject(devProjectIds()));
}

/**
 * Rückfragen: live tasks of active dev projects (subtasks included) that wait on the owner's
 * answer (status feedback), oldest status change first. "Dev" in the sidebar counts them.
 */
export function feedbackTasks(): Task[] {
  const index = taskIndex();
  const inDev = inDevProject(devProjectIds());
  const out: Task[] = [];
  for (const t of index.byId.values()) if (t.status === "feedback" && !index.isDeleted(t) && inDev(t)) out.push(t);
  return out.sort((a, b) => compareHlc(a.status_hlc, b.status_hlc) || compareTasks(a, b));
}

/**
 * Root tasks of all open Rückfragen, hidden roots (closed long ago) included: the bar "Wartet auf
 * dich" lists what the badge counts. Limited to `projectIds` when given.
 */
export function askingRoots(projectIds?: Set<string>): Task[] {
  const index = taskIndex();
  const roots = new Map<string, Task>();
  for (const t of feedbackTasks()) {
    const loc = index.location(t);
    if (projectIds && !(loc.kind === "project" && projectIds.has(loc.id))) continue;
    const root = rootOf(t, index.lookup);
    roots.set(root.id, root);
  }
  return [...roots.values()];
}

/** Archive of the Dev board, limited to `projectIds` when given. */
export function devArchive(projectIds?: Set<string>): Task[] {
  return archivedDone(inDevProject(projectIds ?? devProjectIds()));
}

export interface TodaySections {
  /** Heute's order (rule in sync/planning): planned for today, left over, due without a plan. */
  list: Task[];
  /** The running flame, else the first open task of the list (none when the plan is done). */
  focus: Task | null;
  has_plan: boolean;
  plan_done: boolean;
  /** Today's reminders of open tasks that are not in the list (nor the focus). */
  reminders: Task[];
  /** Today's reminders of tasks that still wait on someone (Wiedervorlage), outside dev projects. */
  followUps: Task[];
}

/** Heute (design 5.1): the order with its focus, today's reminders and follow-ups (subtasks included). */
export function todaySections(): TodaySections {
  const index = taskIndex();
  const today = localDate(new Date(now()));
  const { items, focus, has_plan, plan_done } = todayList(index, today);
  const shown = new Set(items.map((t) => t.id));
  if (focus) shown.add(focus.id);
  const reminders: Task[] = [];
  const followUps: Task[] = [];
  for (const t of index.byId.values()) {
    if (!t.remind_at || shown.has(t.id) || isClosed(t.status) || index.isDeleted(t)) continue;
    const at = new Date(t.remind_at);
    if (Number.isNaN(at.getTime()) || localDate(at) !== today) continue;
    const dev = isDevLocation(index.location(t), (id) => data.projects[id]);
    (awaitsAnswer(t, dev) ? followUps : reminders).push(t);
  }
  const byReminder = (a: Task, b: Task) => Date.parse(a.remind_at!) - Date.parse(b.remind_at!);
  reminders.sort(byReminder);
  followUps.sort(byReminder);
  return { list: items, focus, has_plan, plan_done, reminders, followUps };
}

/**
 * The number beside Heute (design 5.3): open tasks of the order plus reminders and follow-ups,
 * each once; the running flame does not count.
 */
export function todayCount(): number {
  const s = todaySections();
  return [...s.list, ...s.reminders, ...s.followUps].filter((t) => !isFlameRunning(t)).length;
}

export interface WaitingGroup {
  name: string;
  tasks: Task[];
}

/**
 * Wartet auf andere: open tasks (subtasks included) whose `waiting_on` names someone, grouped
 * by that name regardless of case and sorted by it; within a group due first, then rank.
 */
export function waitingGroups(): WaitingGroup[] {
  const index = taskIndex();
  const groups = new Map<string, WaitingGroup>();
  for (const t of index.byId.values()) {
    const name = t.waiting_on?.trim();
    if (!name || index.isDeleted(t) || isClosed(t.status)) continue;
    const key = name.toLocaleLowerCase("de");
    let group = groups.get(key);
    if (!group) groups.set(key, (group = { name, tasks: [] }));
    group.tasks.push(t);
  }
  const due = (t: Task) => parseDue(t.due)?.at.getTime() ?? Infinity;
  const out = [...groups.values()].sort((a, b) => a.name.localeCompare(b.name, "de"));
  for (const g of out) g.tasks.sort((a, b) => due(a) - due(b) || compareTasks(a, b));
  return out;
}

/**
 * Offene Zusagen: live tasks for others, not done or dropped and waiting on nobody (subtasks
 * included), outside dev projects; due first, then rank (rule in sync/commitments).
 */
export function commitmentTasks(): Task[] {
  const index = taskIndex();
  return openCommitments(index.byId.values(), (t) => index.isDeleted(t) || isDevLocation(index.location(t), (id) => data.projects[id]));
}

/** Deleted tasks and tasks in dev projects: they count neither in the balance nor in "Erst für dich". */
function notPersonal(t: Task): boolean {
  const index = taskIndex();
  return index.isDeleted(t) || isDevLocation(index.location(t), (id) => data.projects[id]);
}

/**
 * "Erst für dich" on a day without a plan (design 5.2): the Glut task for oneself that stands in
 * Heute's box, or Glut tasks to pick (rule in sync/focus).
 */
export function focusOf(today: string): Focus {
  return pickFocus(taskIndex().byId.values(), today, notPersonal);
}

/** Wochenspiegel: the balance of `week` (rule in sync/balance, one pass over the tasks). */
export function weekBalanceOf(week: string): WeekBalance {
  return weekBalance(taskIndex().byId.values(), week, notPersonal);
}

/** Tagesvorschau: the next `days` days after `today` with their due tasks, weight first, then due time. */
export function dayLoadsAhead(today: string, days: number): DayLoad[] {
  const loads = dayLoads(taskIndex().byId.values(), today, days, notPersonal);
  const byDue = (a: Task, b: Task) =>
    weightRank(a.weight) - weightRank(b.weight) || (parseDue(a.due)?.at.getTime() ?? 0) - (parseDue(b.due)?.at.getTime() ?? 0) || compareTasks(a, b);
  for (const load of loads) load.tasks.sort(byDue);
  return loads;
}

/** Tasks besides `exceptId` due on `date`, outside dev projects (hint when picking a day). */
export function dueCountOn(date: string, exceptId?: string): number {
  return dueOnDay(taskIndex().byId.values(), date, notPersonal, exceptId);
}

export function phoenixTasks(fire: string): { steps: Task[]; flames: Task[] } {
  const index = taskIndex();
  const nowMs = now();
  const steps: Task[] = [];
  const flames: Task[] = [];
  for (const t of index.byId.values()) {
    if (!t.phoenix || t.phoenix.fire !== fire || !index.isVisible(t, nowMs)) continue;
    (t.phoenix.role === "flamme" ? flames : steps).push(t);
  }
  return { steps: sortForList(steps), flames: sortForList(flames) };
}

export function inboxCount(): number {
  return inboxTasks().length;
}
