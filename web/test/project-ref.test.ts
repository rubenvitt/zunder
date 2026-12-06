import { describe, expect, it } from "vitest";
import { isTimingProjectRef } from "../src/sync/types";

describe("isTimingProjectRef", () => {
  it("nimmt Timing-Self-Links und r-worktime-Pfade wie der Core", () => {
    for (const ok of ["/projects/1", "Arbeit ▸ Kunde", "Privat"]) expect(isTimingProjectRef(ok)).toBe(true);
    for (const bad of ["/projects/abc", "Arbeit▸Kunde", " Privat", "Privat\n", "", 1])
      expect(isTimingProjectRef(bad)).toBe(false);
  });
});
