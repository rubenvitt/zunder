// Rückfrage (status feedback): which comment is the question, and a calm excerpt of it.

import { describe, expect, it } from "vitest";
import { askAge, askEntries, askHeadline, cardExcerpt, pendingQuestion, plainExcerpt, sessionUrlOf } from "../src/sync/feedback";
import type { Comment, Task } from "../src/sync/types";

function comment(id: string, author: string | null, body = id): Comment {
  return { id, task_id: "t", body, author, deleted: false, created_hlc: `1760000000000:0000${id.length}:test`, updated_hlc: "" } as Comment;
}

function task(id: string, extra: Partial<Task> = {}): Task {
  return {
    id,
    title: id,
    status: "open",
    parent_id: null,
    deleted: false,
    rank: null,
    session_url: null,
    ask_summary: null,
    created_hlc: "1760000000000:00000:test",
    status_hlc: "1760000000000:00000:test",
    ...extra,
  } as Task;
}

const at = (ms: number) => `${String(ms).padStart(13, "0")}:00000:test`;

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
    const q = pendingQuestion([comment("a", "claude"), comment("b", null), comment("cc", null)]);
    expect(q?.comment.id).toBe("a");
    expect(q?.answered).toBe(true);
    // The latest answer is the one to show.
    expect(q?.answer?.id).toBe("cc");
    expect(pendingQuestion([comment("a", "claude")])?.answer).toBeNull();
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

describe("askEntries", () => {
  it("collects asking roots and subtasks, oldest status change first, without duplicates", () => {
    const root = task("root", { status: "feedback", status_hlc: at(1760000300000) });
    const epic = task("epic", { status: "in_progress" });
    const sub = task("sub", { parent_id: "epic", status: "feedback", status_hlc: at(1760000100000) });
    const deep = task("deep", { parent_id: "sub", status: "feedback", status_hlc: at(1760000200000) });
    const children: Record<string, Task[]> = { epic: [sub, deep], root: [], sub: [deep] };
    // "sub" is also passed as a root (a filtered board may list it): it counts once.
    const out = askEntries([root, epic, sub], (id) => children[id] ?? []);
    expect(out.map((t) => t.id)).toEqual(["sub", "deep", "root"]);
  });

  it("ignores deleted tasks and other statuses", () => {
    const epic = task("epic", { status: "feedback", deleted: true });
    const gone = task("gone", { parent_id: "x", status: "feedback", deleted: true });
    const review = task("review", { parent_id: "x", status: "review" });
    const asking = task("asking", { parent_id: "x", status: "feedback" });
    const x = task("x", { status: "in_progress" });
    const out = askEntries([epic, x], (id) => (id === "x" ? [gone, review, asking] : []));
    expect(out.map((t) => t.id)).toEqual(["asking"]);
  });

  it("breaks ties of the status change by rank order", () => {
    const a = task("a", { status: "feedback", rank: "b" });
    const b = task("b", { status: "feedback", rank: "a" });
    expect(askEntries([a, b], () => []).map((t) => t.id)).toEqual(["b", "a"]);
  });
});

describe("sessionUrlOf", () => {
  const grand = task("grand", { session_url: "https://claude.ai/code/session_grand" });
  const parent = task("parent", { parent_id: "grand" });
  const child = task("child", { parent_id: "parent" });
  const tasks: Record<string, Task> = { grand, parent, child };
  const parentOf = (t: Task) => (t.parent_id ? tasks[t.parent_id] : undefined);

  it("takes the task's own link", () => {
    expect(sessionUrlOf(task("own", { parent_id: "parent", session_url: "https://claude.ai/code/session_own" }), parentOf)).toBe("https://claude.ai/code/session_own");
  });

  it("falls back to the nearest ancestor with a link", () => {
    expect(sessionUrlOf(child, parentOf)).toBe("https://claude.ai/code/session_grand");
  });

  it("is null without a link up the chain, and survives a cycle", () => {
    expect(sessionUrlOf(task("lone"), parentOf)).toBeNull();
    const loop: Record<string, Task> = { a: task("a", { parent_id: "b" }), b: task("b", { parent_id: "a" }) };
    expect(sessionUrlOf(loop.a!, (t) => (t.parent_id ? loop[t.parent_id] : undefined))).toBeNull();
  });
});

describe("pendingQuestion with ask", () => {
  const askOf = { kind: "questions", context: null, questions: [{ header: null, question: "Welche Datenbank?", options: [], recommended: null, multi: false }], document: null, decisions: [], notes: [] } as never;
  const answersOf = { ask_comment_id: "x", answers: [], verdict: null, decisions: [], note: null } as never;

  it("takes the younger of two questions and returns its ask", () => {
    const q = pendingQuestion([comment("a", "claude"), { ...comment("bb", "claude"), ask: askOf }]);
    expect(q?.comment.id).toBe("bb");
    expect(q?.ask?.questions[0]!.question).toBe("Welche Datenbank?");
    expect(q?.answered).toBe(false);
  });

  it("has no ask for plain questions", () => {
    expect(pendingQuestion([comment("a", "claude")])?.ask).toBeNull();
  });

  it("keeps the form when the agent follows up in plain text", () => {
    const q = pendingQuestion([{ ...comment("a", "claude"), ask: askOf }, comment("bb", "claude", "Noch ein Gedanke dazu.")]);
    expect(q?.comment.id).toBe("a");
    expect(q?.ask?.questions[0]!.question).toBe("Welche Datenbank?");
    expect(q?.answered).toBe(false);
  });

  it("does not reach past an answer for an older form", () => {
    const answered = [{ ...comment("a", "claude"), ask: askOf }, { ...comment("bb", "claude"), answers: answersOf }, comment("ccc", "claude")];
    expect(pendingQuestion(answered)).toMatchObject({ comment: { id: "ccc" }, ask: null, answered: false });
    const owner = [{ ...comment("a", "claude"), ask: askOf }, comment("bb", null), comment("ccc", "claude")];
    expect(pendingQuestion(owner)).toMatchObject({ comment: { id: "ccc" }, ask: null, answered: false });
  });

  it("recognises the answer by its answers field, even with an author", () => {
    const q = pendingQuestion([{ ...comment("a", "claude"), ask: askOf }, { ...comment("bb", "claude"), answers: answersOf }]);
    expect(q?.comment.id).toBe("a");
    expect(q?.answered).toBe(true);
  });
});

describe("askHeadline", () => {
  it("falls back to the first structured question, then the document title", () => {
    const withAsk = { ...comment("a", "claude", "Text"), ask: { kind: "questions", context: null, questions: [{ header: null, question: "Welche Datenbank?", options: [], recommended: null, multi: false }], document: null, decisions: [], notes: [] } } as never;
    expect(askHeadline(task("t"), [withAsk])).toBe("Welche Datenbank?");
    const doc = { ...comment("a", "claude", "Text"), ask: { kind: "approval", context: null, questions: [], document: { title: "Entwurf", markdown: "x", url: null }, decisions: [], notes: [] } } as never;
    expect(askHeadline(task("t"), [doc])).toBe("Entwurf");
  });

  it("prefers the agent's summary", () => {
    expect(askHeadline(task("t", { ask_summary: "Postgres oder SQLite?" }), [comment("a", "claude", "Lange Frage …")])).toBe("Postgres oder SQLite?");
  });

  it("falls back to the first line of the question", () => {
    expect(askHeadline(task("t"), [comment("a", "claude", "## Sortierung\n\nSoll die Liste **nach Datum** sortieren?")])).toBe("Sortierung");
  });

  it("says that it waits without a question", () => {
    expect(askHeadline(task("t"), [])).toBe("Wartet auf dich");
  });
});

describe("askAge", () => {
  const since = (minutes: number) => askAge(at(1760000000000), 1760000000000 + minutes * 60_000);

  it("reads as minutes, hours or days since the status change", () => {
    expect(since(0)).toBe("gerade eben");
    expect(since(5)).toBe("seit 5 Min.");
    expect(since(59)).toBe("seit 59 Min.");
    expect(since(120)).toBe("seit 2 Std.");
    expect(since(60 * 24)).toBe("seit 1 Tag");
    expect(since(60 * 24 * 3 + 5)).toBe("seit 3 Tagen");
  });

  it("is empty for an unreadable HLC", () => {
    expect(askAge("", 1760000000000)).toBe("");
  });
});
