// Shape of a comment's `ask` and `answers` (same cases as zunder_core::ask and the shared
// vector 70-kommentar-ask.json).

import { describe, expect, it } from "vitest";
import { parseAnswers, parseAsk, validateAnswers, validateAsk } from "../src/sync/ask";
import type { JsonValue } from "../src/sync/types";

const CID = "c0mment00000000000000001";
const opts = (n: number): JsonValue => Array.from({ length: n }, (_, i) => ({ label: `Option ${i}` }));
const q = (options: JsonValue = opts(2)): JsonValue => ({ question: "Welches Backend?", options });
const approval = (extra: { [k: string]: JsonValue } = {}): JsonValue => ({
  kind: "approval",
  document: { title: "ADR-0129", markdown: "# Entwurf" },
  decisions: ["a", "b", "c", "d"].map((text) => ({ text })),
  notes: ["HUEL-02 läuft unabhängig."],
  ...extra,
});

describe("ask", () => {
  it("accepts valid questions and approvals", () => {
    const valid: JsonValue[] = [
      {
        questions: [
          {
            header: "Backend",
            question: "Welches Backend?",
            options: [{ label: "SQLite", description: "liegt schon im Projekt" }, { label: "Postgres" }],
            recommended: 0,
            multi: false,
          },
        ],
        context: "Begründung",
      },
      approval(),
      approval({ questions: [q()] }),
      { questions: [q(), q(), q(), q()] },
      { questions: [q(opts(6))] },
      { questions: [q([{ label: "ä".repeat(60) }, { label: "B" }])] },
      approval({ document: { title: "T", url: "https://x.de/a" } }),
    ];
    for (const v of valid) expect(validateAsk(v), JSON.stringify(v)).toBeNull();
  });

  it("rejects what the core rejects", () => {
    const invalid: [string, JsonValue, string?][] = [
      ["no questions", { questions: [] }, "mindestens eine Frage"],
      ["five questions", { questions: [q(), q(), q(), q(), q()] }, "höchstens 4 Fragen"],
      ["one option", { questions: [q(opts(1))] }],
      ["seven options", { questions: [q(opts(7))] }],
      ["duplicate label", { questions: [q([{ label: "A" }, { label: "A" }])] }, "doppelt"],
      ["recommended out of range", { questions: [{ question: "F?", options: opts(2), recommended: 2 }] }],
      ["label of 61 characters", { questions: [q([{ label: "a".repeat(61) }, { label: "B" }])] }],
      ["approval without document", { kind: "approval", decisions: [] }],
      ["document without markdown and url", approval({ document: { title: "T" } })],
      ["ftp url", approval({ document: { title: "T", url: "ftp://x.de/a" } })],
      ["thirteen decisions", approval({ decisions: Array.from({ length: 13 }, (_, i) => ({ text: String(i) })) })],
      ["seven notes", approval({ notes: Array(7).fill("a") })],
      ["unknown kind", { kind: "x", questions: [q()] }],
      ["unknown key", { questions: [q()], extra: 1 }],
      ["not an object", "text"],
    ];
    for (const [name, v, part] of invalid) {
      const problem = validateAsk(v);
      expect(problem, name).not.toBeNull();
      if (part) expect(problem, name).toContain(part);
    }
  });

  it("parses a stored ask with defaults and null for anything malformed", () => {
    const ask = parseAsk({ questions: [q() as { [k: string]: JsonValue }] });
    expect(ask?.kind).toBe("questions");
    expect(ask?.questions[0]).toMatchObject({ header: null, recommended: null, multi: false });
    expect(ask?.questions[0]?.options[0]).toEqual({ label: "Option 0", description: null });
    expect(parseAsk({ questions: [] })).toBeNull();
    expect(parseAsk(undefined)).toBeNull();
  });
});

describe("answers", () => {
  it("accepts valid answers", () => {
    const valid: JsonValue[] = [
      { ask_comment_id: CID, answers: [{ selected: ["SQLite"] }] },
      { ask_comment_id: CID, answers: [{ selected: [], other: "Etwas anderes" }] },
      { ask_comment_id: CID, verdict: "approved", decisions: [{ ok: true }, { ok: true }], note: "Danke" },
      { ask_comment_id: CID, verdict: "changes", decisions: [{ ok: true }, { ok: false, note: "so nicht" }] },
    ];
    for (const v of valid) expect(validateAnswers(v), JSON.stringify(v)).toBeNull();
  });

  it("rejects what the core rejects", () => {
    const invalid: [string, JsonValue, string?][] = [
      ["bad id", { ask_comment_id: "x" }],
      ["neither selected nor other", { ask_comment_id: CID, answers: [{ selected: [] }] }],
      ["blank other", { ask_comment_id: CID, answers: [{ selected: [], other: " " }] }],
      ["approved with a no", { ask_comment_id: CID, verdict: "approved", decisions: [{ ok: true }, { ok: false, note: "nein" }] }],
      ["no without note", { ask_comment_id: CID, verdict: "changes", decisions: [{ ok: false }] }, "note"],
      ["unknown verdict", { ask_comment_id: CID, verdict: "x" }],
      ["other too long", { ask_comment_id: CID, answers: [{ other: "a".repeat(2001) }] }],
    ];
    for (const [name, v, part] of invalid) {
      const problem = validateAnswers(v);
      expect(problem, name).not.toBeNull();
      if (part) expect(problem, name).toContain(part);
    }
  });

  it("parses a stored answer", () => {
    const a = parseAnswers({ ask_comment_id: CID, answers: [{ selected: ["SQLite"] }] });
    expect(a).toEqual({ ask_comment_id: CID, answers: [{ selected: ["SQLite"], other: null }], verdict: null, decisions: [], note: null });
    expect(parseAnswers({ ask_comment_id: "x" })).toBeNull();
  });
});
