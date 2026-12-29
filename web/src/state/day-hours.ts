// r-worktime minutes per day for the logbook „Erledigt“ (ZUN-67), read through `GET /api/day-hours`
// (browser) or the app command `day_hours`: private time without the flame project. The logbook
// watches the shown days: it asks right away, every few minutes while it is open and when the window
// comes back into view.
//
// Quiet by design like the goal hours: without r-worktime (`not_configured`), when it does not answer
// (`unavailable`) or for an old server, `minutes` stays `undefined` and the day head shows nothing. On a
// network error the last answer stays.

import { untrack } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import type { DayHours } from "../sync/types";
import { api } from "./store";

type Fetch = (from: string, to: string) => Promise<DayHours>;

/** How often the watched days are asked again (the server keeps today's answer as long). */
export const REFRESH_MS = 5 * 60 * 1000;

export interface DayHoursTracker {
  /** Private r-worktime minutes on `date` (`JJJJ-MM-TT`); `undefined`: none or not known. */
  minutes(date: string): number | undefined;
  /** Asks for the days `from` to `to` now and keeps them fresh until the returned function is called. */
  watch(from: string, to: string): () => void;
  dispose(): void;
}

export function createDayHours(fetch: () => Fetch, now: () => number = Date.now): DayHoursTracker {
  // Days of earlier answers stay: a longer window keeps showing what is known while it loads.
  const [state, setState] = createStore<{ days: Record<string, number> }>({ days: {} });
  let watched: { from: string; to: string } | null = null;
  let fetchedAt = 0;
  let interval: ReturnType<typeof setInterval> | null = null;
  let seq = 0;

  function inRange(date: string, from: string, to: string): boolean {
    return date >= from && date <= to;
  }

  async function ask(from: string, to: string): Promise<void> {
    const mine = ++seq;
    try {
      const answer = await fetch()(from, to);
      if (mine !== seq || watched?.from !== from || watched.to !== to) return;
      fetchedAt = now();
      const next: Record<string, number> = {};
      for (const [date, m] of Object.entries(untrack(() => state.days))) if (!inRange(date, from, to)) next[date] = m;
      if (answer.status === "ok") Object.assign(next, answer.days);
      setState("days", reconcile(next));
    } catch {
      // Offline, an old server or r-worktime unreachable: keep what is shown.
    }
  }

  const onVisible = () => {
    if (watched === null || typeof document === "undefined" || document.visibilityState !== "visible") return;
    if (now() - fetchedAt >= REFRESH_MS / 2) void ask(watched.from, watched.to);
  };
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", onVisible);

  function stop(): void {
    watched = null;
    if (interval !== null) clearInterval(interval);
    interval = null;
  }

  return {
    minutes(date) {
      return state.days[date];
    },
    watch(from, to) {
      stop();
      watched = { from, to };
      void ask(from, to);
      interval = setInterval(() => {
        if (watched !== null) void ask(watched.from, watched.to);
      }, REFRESH_MS);
      const mine = interval;
      return () => {
        if (interval === mine) stop();
      };
    },
    dispose() {
      stop();
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", onVisible);
      setState("days", reconcile({}));
    },
  };
}

let shared: DayHoursTracker | null = null;

/** The tracker the UI shares (one logbook at a time). */
export function dayHours(): DayHoursTracker {
  shared ??= createDayHours(() => (from, to) => api().dayHours(from, to));
  return shared;
}
