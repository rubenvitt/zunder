import { describe, expect, it } from "vitest";
import { columnOf, statusAfterMove } from "../src/components/board-columns";
import { boardStatuses } from "../src/labels";

describe("Board-Spalten", () => {
  it("Rückfrage liegt in „In Arbeit“, alles andere in der eigenen Spalte", () => {
    expect(columnOf("feedback")).toBe("in_progress");
    expect(columnOf("review")).toBe("review");
    expect(columnOf("open")).toBe("open");
  });

  it("Rückfrage bleibt beim Umsortieren in „In Arbeit“ erhalten", () => {
    expect(statusAfterMove("feedback", "in_progress")).toBe("feedback");
    expect(statusAfterMove("feedback", "review")).toBe("review");
    expect(statusAfterMove("open", "in_progress")).toBe("in_progress");
  });

  it("Dev-Board hat fünf Spalten ohne Rückfrage", () => {
    expect(boardStatuses(true)).toEqual(["open", "in_progress", "review", "blocked", "done"]);
    expect(boardStatuses(false)).toEqual(["open", "in_progress", "blocked", "done"]);
  });
});
