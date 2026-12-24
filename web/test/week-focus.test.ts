import { createRoot } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireOf } from "../src/sync/dates";
import type { WeekFocus } from "../src/sync/types";
import { createWeekFocus, WEEK_FOCUS_REFRESH_MS } from "../src/state/week-focus";

describe("createWeekFocus", () => {
  beforeEach(() => vi.useFakeTimers({ now: new Date("2026-12-23T10:00:00") }));
  afterEach(() => vi.useRealTimers());

  const focus = (over: Partial<WeekFocus> = {}): WeekFocus => ({
    week: fireOf(new Date()),
    text: "Workshop halten",
    url: "https://laterne.test/?woche=2026-W52",
    updated_at: "2026-12-23T08:00:00Z",
    ...over,
  });

  function setup(answer: () => Promise<WeekFocus | null>) {
    const fetch = vi.fn(answer);
    let dispose = () => {};
    const tracker = createRoot((d) => {
      dispose = d;
      return createWeekFocus(fetch, () => Date.now());
    });
    return { tracker, fetch, done: dispose };
  }

  it("asks when watched, again after the refresh, and stops when nobody watches", async () => {
    const { tracker, fetch, done } = setup(async () => focus());
    expect(tracker.focus()).toBeNull();
    const stop = tracker.watch();
    await vi.advanceTimersByTimeAsync(0);
    expect(tracker.focus()?.text).toBe("Workshop halten");
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS);
    expect(fetch).toHaveBeenCalledTimes(2);
    stop();
    stop();
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS * 2);
    expect(fetch).toHaveBeenCalledTimes(2);
    done();
  });

  it("shows nothing without a focus, offline or for another week", async () => {
    let answer: () => Promise<WeekFocus | null> = async () => focus();
    const { tracker, done } = setup(() => answer());
    const stop = tracker.watch();
    await vi.advanceTimersByTimeAsync(0);
    expect(tracker.focus()).not.toBeNull();

    answer = () => Promise.reject(new Error("offline"));
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS);
    expect(tracker.focus()).toBeNull();

    answer = async () => focus();
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS);
    expect(tracker.focus()).not.toBeNull();
    answer = async () => null;
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS);
    expect(tracker.focus()).toBeNull();

    answer = async () => focus({ week: "2026-W51" });
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS);
    expect(tracker.focus()).toBeNull();
    answer = async () => focus({ text: "  " });
    await vi.advanceTimersByTimeAsync(WEEK_FOCUS_REFRESH_MS);
    expect(tracker.focus()).toBeNull();
    stop();
    done();
  });

  it("drops a known focus once its week is over, before the next answer", async () => {
    const { tracker, done } = setup(async () => focus());
    const stop = tracker.watch();
    await vi.advanceTimersByTimeAsync(0);
    expect(tracker.focus()).not.toBeNull();
    // Sunday night to Monday: the clock moves on, the stored answer is last week's.
    vi.setSystemTime(new Date("2026-12-28T00:01:00"));
    expect(tracker.focus()).toBeNull();
    stop();
    done();
  });
});
