// Claude's proposals over MCP (ZUN-74, design 2026-12-11): a quiet line under the goal in the
// task detail, the reason for Heute's place in the detail of a planned task, and the folded block
// "Vorschläge" under Heute. Nothing here pushes itself forward: no counts, no badges, nothing to
// confirm. Offline, in the app without a connection or on an old server there simply is no hint.

import { createMemo, createResource, For, onCleanup, onMount, Show } from "solid-js";
import { planForToday } from "../state/actions";
import { api, data, taskIndex } from "../state/store";
import { effectiveGoal } from "../sync/planning";
import { isClosed } from "../sync/derived";
import type { ClaudeProposal, DayProposals, Task } from "../sync/types";

/** "0,8" */
export function confidenceText(c: number | null): string {
  return c === null ? "" : c.toLocaleString("de-DE", { maximumFractionDigits: 2 });
}

const goalName = (g: { name: string; emoji: string | null }) => (g.emoji ? `${g.emoji} ${g.name}` : g.name);

/** What the goal proposal names, in words. */
function proposedGoal(p: ClaudeProposal): string {
  if (p.value === null) return "unklar";
  if (p.value === "none") return "kein Ziel";
  const g = data.goals[p.value];
  return g && !g.deleted ? goalName(g) : "ein entferntes Ziel";
}

async function quietly<T>(ask: () => Promise<T>): Promise<T | null> {
  try {
    return await ask();
  } catch {
    return null;
  }
}

/** Claude's last goal proposal under the goal field; a tap takes it over while the field is empty. */
export function GoalProposalHint(props: { task: Task; onTake: (goalId: string) => boolean }) {
  const [proposal] = createResource(
    () => props.task.id,
    (id) => quietly(() => api().taskProposals(id)).then((r) => r?.goal ?? null),
  );
  const takeable = () => {
    const p = proposal();
    if (!p?.value || p.value === "none" || p.auto) return null;
    const g = data.goals[p.value];
    if (!g || g.deleted || g.state !== "active") return null;
    return effectiveGoal(taskIndex(), data.goals, props.task) ? null : p.value;
  };
  const text = (p: ClaudeProposal) => {
    const sure = p.confidence === null ? "" : ` (sicher ${confidenceText(p.confidence)}${p.auto ? ", automatisch gesetzt" : ""})`;
    return `Claude: ${proposedGoal(p)}. ${p.reason}${sure}`;
  };
  return (
    <Show when={proposal()}>
      {(p) => (
        <Show when={takeable()} fallback={<p class="claude-hint" data-testid="goal-proposal">{text(p())}</p>}>
          {(goalId) => (
            <button type="button" class="claude-hint claude-hint-take" data-testid="goal-proposal" title="Tippen übernimmt das Ziel" onClick={() => props.onTake(goalId())}>
              {text(p())}
            </button>
          )}
        </Show>
      )}
    </Show>
  );
}

/** Why Claude put a planned task into the day: shown only in the detail, so the list stays quiet. */
export function DayReasonHint(props: { task: Task }) {
  const [day] = createResource(
    () => props.task.planned_on,
    (date) => quietly(() => api().dayProposals(date)),
  );
  const entry = () => day()?.entries.find((e) => e.task_id === props.task.id && e.auto) ?? null;
  return (
    <Show when={entry()}>
      {(e) => (
        <p class="claude-hint" data-testid="day-reason">
          Claude: {e().reason} (sicher {confidenceText(e().confidence)})
        </p>
      )}
    </Show>
  );
}

/** How often Heute asks again while it is open. */
const REFRESH_MS = 5 * 60 * 1000;

/**
 * Under Heute: what Claude proposed for the day below the threshold, folded. A tap puts the task
 * at the end of the day; then it leaves the block.
 */
export function DayProposalsBlock(props: { today: string }) {
  const [day, { refetch }] = createResource(
    () => props.today,
    (date): Promise<DayProposals | null> => quietly(() => api().dayProposals(date)),
  );
  onMount(() => {
    const timer = setInterval(() => void refetch(), REFRESH_MS);
    const onVisible = () => {
      if (document.visibilityState === "visible") void refetch();
    };
    document.addEventListener("visibilitychange", onVisible);
    onCleanup(() => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisible);
    });
  });
  const open = createMemo(() =>
    (day()?.entries ?? [])
      .filter((e) => !e.auto)
      .map((e) => ({ entry: e, task: data.tasks[e.task_id] }))
      .filter((x): x is { entry: ClaudeProposal; task: Task } => !!x.task && !x.task.deleted && !isClosed(x.task.status) && x.task.planned_on !== props.today),
  );
  return (
    <Show when={open().length > 0}>
      <details class="group today-proposals" data-testid="today-proposals">
        <summary>Vorschläge</summary>
        <p class="muted group-hint">Claude war sich bei diesen nicht sicher genug. Ein Tipp hängt sie hinten an Heute an.</p>
        <ul class="today-proposal-list">
          <For each={open()}>
            {(x) => (
              <li>
                <button type="button" class="today-proposal" title="Hinten an Heute anhängen" onClick={() => planForToday(x.task.id, "back")}>
                  <span class="today-proposal-title">{x.task.title}</span>
                  <span class="today-proposal-reason">
                    {x.entry.reason} (sicher {confidenceText(x.entry.confidence)})
                  </span>
                </button>
              </li>
            )}
          </For>
        </ul>
      </details>
    </Show>
  );
}
