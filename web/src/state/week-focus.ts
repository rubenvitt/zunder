// Fokus der Woche in Heute (VCP-166): Laterne sets it from the week's Feuer-Notiz, Zunder only
// shows it. Read through `GET /api/week-focus` (browser) or the app command `week_focus`, right
// away when Heute opens, every few minutes while it is open and when the window comes back into
// view.
//
// Quiet by design: no focus, a focus of another week, offline, an old server or any other error
// all mean no line and no message.

import { createSignal, type Accessor } from "solid-js";
import { fireOf } from "../sync/dates";
import type { WeekFocus } from "../sync/types";
import { api, now as storeNow } from "./store";

/** How often Heute asks again (Laterne pushes changes within about ten minutes). */
export const WEEK_FOCUS_REFRESH_MS = 5 * 60 * 1000;

export interface WeekFocusTracker {
  /** The focus of the current week, null when there is none or it is unknown. */
  focus: Accessor<WeekFocus | null>;
  /** Asks now and keeps it fresh until the returned function is called. */
  watch(): () => void;
}

export function createWeekFocus(fetch: () => Promise<WeekFocus | null>, now: () => number = Date.now): WeekFocusTracker {
  const [known, setKnown] = createSignal<WeekFocus | null>(null);
  let fetchedAt = 0;
  let watchers = 0;
  let interval: ReturnType<typeof setInterval> | null = null;
  let seq = 0;

  async function ask(): Promise<void> {
    const mine = ++seq;
    try {
      const answer = await fetch();
      if (mine !== seq) return;
      fetchedAt = now();
      setKnown(answer && typeof answer.text === "string" && answer.text.trim() ? answer : null);
    } catch {
      if (mine === seq) setKnown(null);
    }
  }

  const onVisible = () => {
    if (watchers === 0 || typeof document === "undefined" || document.visibilityState !== "visible") return;
    if (now() - fetchedAt >= WEEK_FOCUS_REFRESH_MS / 2) void ask();
  };

  return {
    // The server already filters by its week; a line kept open past Sunday midnight goes too.
    focus: () => {
      const f = known();
      return f && f.week === fireOf(new Date(now())) ? f : null;
    },
    watch() {
      watchers++;
      if (watchers === 1) {
        void ask();
        interval = setInterval(() => void ask(), WEEK_FOCUS_REFRESH_MS);
        if (typeof document !== "undefined") document.addEventListener("visibilitychange", onVisible);
      }
      let stopped = false;
      return () => {
        if (stopped) return;
        stopped = true;
        watchers--;
        if (watchers > 0) return;
        if (interval !== null) clearInterval(interval);
        interval = null;
        if (typeof document !== "undefined") document.removeEventListener("visibilitychange", onVisible);
      };
    },
  };
}

let shared: WeekFocusTracker | null = null;

/** The tracker Heute shares (the store's clock ticks, so the week check follows it). */
export function weekFocus(): WeekFocusTracker {
  shared ??= createWeekFocus(() => api().weekFocus(), storeNow);
  return shared;
}
