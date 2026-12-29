import { createRoot } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { sourceName, timingLabel } from "../src/labels";
import { createDayHours, REFRESH_MS } from "../src/state/day-hours";
import type { DayHours } from "../src/sync/types";

describe("timingLabel with a source", () => {
  it("names Worktime or Timing", () => {
    expect(timingLabel(90, "worktime")).toBe("1,5 h Worktime");
    expect(timingLabel(40, "timing")).toBe("40 min Timing");
    expect(sourceName()).toBe("Timing");
  });
});

describe("createDayHours", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  function setup(answer: (from: string, to: string) => Promise<DayHours>) {
    const calls: string[] = [];
    const fetch = vi.fn((from: string, to: string) => {
      calls.push(`${from}|${to}`);
      return answer(from, to);
    });
    let dispose = () => {};
    const tracker = createRoot((d) => {
      dispose = d;
      return createDayHours(() => fetch, () => Date.now());
    });
    return { tracker, calls, done: () => (tracker.dispose(), dispose()) };
  }

  it("asks for the watched days right away and again after the refresh", async () => {
    const { tracker, calls, done } = setup(async () => ({ status: "ok", days: { "2026-12-29": 90 } }));
    const stop = tracker.watch("2026-12-16", "2026-12-29");
    expect(tracker.minutes("2026-12-29")).toBeUndefined();
    await vi.advanceTimersByTimeAsync(0);
    expect(tracker.minutes("2026-12-29")).toBe(90);
    expect(tracker.minutes("2026-12-28")).toBeUndefined();
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(calls).toEqual(["2026-12-16|2026-12-29", "2026-12-16|2026-12-29"]);
    stop();
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(calls).toHaveLength(2);
    done();
  });

  it("shows nothing without r-worktime and keeps the last answer offline", async () => {
    let mode: "ok" | "not_configured" | "offline" = "ok";
    const { tracker, done } = setup(async (): Promise<DayHours> => {
      if (mode === "offline") throw new Error("offline");
      return mode === "ok" ? { status: "ok", days: { "2026-12-29": 30 } } : { status: "not_configured", days: {} };
    });
    tracker.watch("2026-12-29", "2026-12-29");
    await vi.advanceTimersByTimeAsync(0);
    expect(tracker.minutes("2026-12-29")).toBe(30);
    mode = "offline";
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(tracker.minutes("2026-12-29")).toBe(30);
    mode = "not_configured";
    await vi.advanceTimersByTimeAsync(REFRESH_MS);
    expect(tracker.minutes("2026-12-29")).toBeUndefined();
    done();
  });

  it("keeps known days outside a new window", async () => {
    const { tracker, done } = setup(async (from): Promise<DayHours> =>
      from === "2026-12-16" ? { status: "ok", days: { "2026-12-16": 60 } } : { status: "ok", days: { "2026-12-02": 20 } },
    );
    tracker.watch("2026-12-16", "2026-12-29");
    await vi.advanceTimersByTimeAsync(0);
    tracker.watch("2026-12-02", "2026-12-15");
    expect(tracker.minutes("2026-12-16")).toBe(60);
    await vi.advanceTimersByTimeAsync(0);
    expect(tracker.minutes("2026-12-16")).toBe(60);
    expect(tracker.minutes("2026-12-02")).toBe(20);
    done();
  });
});
