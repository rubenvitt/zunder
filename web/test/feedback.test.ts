// Rückfrage (status feedback): which comment is the question, and a calm excerpt of it.

import { describe, expect, it } from "vitest";
import { cardExcerpt, pendingQuestion, plainExcerpt } from "../src/sync/feedback";
import type { Comment } from "../src/sync/types";

function comment(id: string, author: string | null, body = id): Comment {
  return { id, task_id: "t", body, author, deleted: false, created_hlc: `1760000000000:0000${id.length}:test`, updated_hlc: "" } as Comment;
}

describe("pendingQuestion", () => {
  it("is nothing without comments", () => {
    expect(pendingQuestion([])).toBeNull();
  });

  it("takes the agent's latest comment, unanswered", () => {
    const q = pendingQuestion([comment("a", "claude"), comment("b", null), comment("c", "claude")]);
    expect(q?.comment.id).toBe("c");
    expect(q?.answered).toBe(false);
  });

  it("is answered once the owner wrote after it", () => {
    const q = pendingQuestion([comment("a", "claude"), comment("b", null)]);
    expect(q?.comment.id).toBe("a");
    expect(q?.answered).toBe(true);
  });

  it("falls back to the latest note when no agent signed one", () => {
    const q = pendingQuestion([comment("a", null), comment("b", null)]);
    expect(q?.comment.id).toBe("b");
    expect(q?.answered).toBe(false);
  });
});

describe("plainExcerpt", () => {
  it("drops Markdown syntax and keeps line breaks", () => {
    const md = "## Frage\n\nSoll die Liste **nach Datum** oder nach `rank` sortieren?\n\n- [ ] Option A\n- Option B\n\nSiehe [Plan](https://example.org/plan).";
    expect(plainExcerpt(md)).toBe("Frage\n\nSoll die Liste nach Datum oder nach rank sortieren?\n\n• Option A\n• Option B\n\nSiehe Plan.");
  });

  it("folds code blocks and shortens long text", () => {
    expect(plainExcerpt("Vorher\n```ts\nconst x = 1;\n```\nNachher")).toBe("Vorher\n … \nNachher");
    const long = plainExcerpt("x".repeat(400), 50);
    expect(long).toHaveLength(50);
    expect(long.endsWith("…")).toBe(true);
  });

  it("keeps the numbers of ordered lists, a question may refer to them", () => {
    expect(plainExcerpt("Zwei Wege:\n\n1. Datum\n2) Rang\n\nNimm ich 1?")).toBe("Zwei Wege:\n\n1. Datum\n2. Rang\n\nNimm ich 1?");
  });

  it("drops blank lines on cards", () => {
    expect(cardExcerpt("Zwei Wege:\n\n1. Datum\n2. Rang")).toBe("Zwei Wege:\n1. Datum\n2. Rang");
  });

  it("keeps snake_case words intact", () => {
    expect(plainExcerpt("Feld due_date oder planned_on?")).toBe("Feld due_date oder planned_on?");
  });
});
