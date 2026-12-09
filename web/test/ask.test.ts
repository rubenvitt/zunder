// Shape of a comment's `ask` and `answers`: the same cases as zunder_core::ask (tests there)
// and the shared vector 70-kommentar-ask.json. Every rejection names the rule that fired.

import { describe, expect, it } from "vitest";
import { attachmentIds, parseAnswers, parseAsk, validateAnswers, validateAsk } from "../src/sync/ask";
import type { JsonValue } from "../src/sync/types";

type Obj = { [k: string]: JsonValue };

const CID = "c0mment00000000000000001";
const FORM = "ein Objekt";
const a = (n: number) => "a".repeat(n);
const opts = (n: number): JsonValue => Array.from({ length: n }, (_, i) => ({ label: `Option ${i}` }));
const q = (extra: Obj = {}): Obj => ({ question: "Welches Backend?", options: opts(2), ...extra });
const asks = (question: Obj): Obj => ({ questions: [question] });
const approval = (key: string, value: JsonValue): Obj => ({
  kind: "approval",
  document: { title: "ADR-0129", markdown: "# Entwurf" },
  decisions: ["a", "b", "c", "d"].map((text) => ({ text })),
  notes: ["HUEL-02 läuft unabhängig."],
  [key]: value,
});
const doc = (key: string, value: JsonValue): Obj => approval("document", { title: "T", markdown: "# M", [key]: value });

const ok = (v: JsonValue) => expect(validateAsk(v), JSON.stringify(v).slice(0, 200)).toBeNull();
const rej = (v: JsonValue, fragment: string) => {
  const e = validateAsk(v);
  expect(e, JSON.stringify(v).slice(0, 200)).not.toBeNull();
  expect(e).toContain(fragment);
};
const limit = (max: number, fragment: string, make: (s: string) => JsonValue) => {
  ok(make(a(max)));
  rej(make(a(max + 1)), fragment);
};

describe("ask", () => {
  it("accepts valid questions and approvals", () => {
    ok({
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
    });
    ok(asks(q({ multi: true })));
    ok(approval("kind", "approval"));
    ok({ questions: [q()], document: { title: "T", url: "https://x.de/a" } });
    ok(doc("url", "https://x.de/a"));
    ok({ ...approval("questions", [q()]), notes: [] });
  });

  it("accepts null where the core does", () => {
    ok(asks(q({ header: null })));
    ok(asks(q({ recommended: null })));
    ok({ questions: [q()], context: null, document: null });
    ok(asks({ question: "F?", options: [{ label: "A", description: null }, { label: "B" }] }));
    ok(doc("url", null));
    ok(approval("document", { title: "T", url: "https://x.de", markdown: null }));
  });

  it("rejects null where the core does", () => {
    rej({ kind: null, questions: [q()] }, FORM);
    rej({ questions: null }, FORM);
    rej(asks(q({ multi: null })), FORM);
    rej(approval("decisions", null), FORM);
    rej(approval("notes", null), FORM);
    rej(null, FORM);
  });

  it("rejects malformed shapes", () => {
    rej("text", FORM);
    rej({ kind: "x", questions: [q()] }, FORM);
    rej({ questions: [q()], extra: 1 }, FORM);
    rej(asks(q({ extra: 1 })), FORM);
    rej(asks(q({ recommended: -1 })), FORM);
  });

  it("checks counts at the limit", () => {
    rej({ questions: [] }, "mindestens eine Frage");
    ok({ questions: [q(), q(), q(), q()] });
    rej({ questions: [q(), q(), q(), q(), q()] }, "höchstens 4 Fragen");
    ok(asks({ question: "F?", options: opts(2) }));
    rej(asks({ question: "F?", options: opts(1) }), "2 bis 6 Optionen");
    ok(asks({ question: "F?", options: opts(6) }));
    rej(asks({ question: "F?", options: opts(7) }), "2 bis 6 Optionen");
    const decisions = (n: number) => Array.from({ length: n }, (_, i) => ({ text: String(i) }));
    ok(approval("decisions", decisions(12)));
    rej(approval("decisions", decisions(13)), "höchstens 12 Entscheidungen");
    ok(approval("notes", Array(6).fill("a")));
    rej(approval("notes", Array(7).fill("a")), "höchstens 6 Hinweise");
  });

  it("checks character limits at the limit", () => {
    limit(300, "eine Frage darf höchstens 300", (s) => asks(q({ question: s })));
    limit(24, "„header“ darf höchstens 24", (s) => asks(q({ header: s })));
    limit(60, "eine Option darf höchstens 60", (s) => asks({ question: "F?", options: [{ label: s }, { label: "B" }] }));
    limit(200, "eine Beschreibung darf höchstens 200", (s) => asks({ question: "F?", options: [{ label: "A", description: s }, { label: "B" }] }));
    limit(20_000, "„context“ darf höchstens 20000", (s) => ({ questions: [q()], context: s }));
    limit(120, "Titel des Dokuments darf höchstens 120", (s) => doc("title", s));
    limit(200_000, "„markdown“ darf höchstens 200000", (s) => doc("markdown", s));
    limit(300, "eine Entscheidung darf höchstens 300", (s) => approval("decisions", [{ text: s }]));
    limit(300, "ein Hinweis darf höchstens 300", (s) => approval("notes", [s]));
  });

  it("counts code points, not UTF-16 units", () => {
    ok(asks(q({ question: "😀".repeat(300) })));
    rej(asks(q({ question: "😀".repeat(301) })), "höchstens 300");
    ok(asks({ question: "F?", options: [{ label: "ä".repeat(60) }, { label: "B" }] }));
  });

  it("checks the rules of a question", () => {
    rej(asks({ question: "F?", options: [{ label: "A" }, { label: "A" }] }), "doppelt");
    rej(asks(q({ question: "  " })), "eine Frage darf nicht leer");
    ok(asks(q({ recommended: 1 })));
    rej(asks(q({ recommended: 2 })), "„recommended“");
  });

  it("checks attachments like the core", () => {
    const A1 = "a77ach00000000000000000a";
    const A2 = "a77ach00000000000000000b";
    ok(asks(q({ attachments: [A1] })));
    ok(asks(q({ attachments: [] })));
    ok(asks({ question: "F?", options: [{ label: "A", attachment: A1 }, { label: "B", attachment: null }] }));
    ok(asks({ question: "F?", attachments: [A1], options: [{ label: "A", attachment: A2 }, { label: "B" }] }));
    rej(asks(q({ attachments: null })), FORM);
    rej(asks(q({ attachments: "x" })), FORM);
    rej(asks(q({ attachments: ["nope"] })), "Anhang-ID");
    rej(asks({ question: "F?", options: [{ label: "A", attachment: "../x" }, { label: "B" }] }), "Anhang-ID");
    rej(asks(q({ attachments: [A1, A2, A1, A2] })), "höchstens 3 Anhänge je Frage");
    rej(asks(q({ attachments: [A1, A1] })), "doppelt");
    rej({ questions: [q({ attachments: [A1] }), q({ attachments: [A1] })] }, "doppelt");
    const ids = Array.from({ length: 9 }, (_, i) => `a77ach0000000000000000${String(i).padStart(2, "0")}`);
    const q3 = (n: number) => q({ attachments: ids.slice(n * 3, n * 3 + 3) });
    ok({ questions: [q3(0), q3(1), q({ attachments: ids.slice(6, 8) })] });
    rej({ questions: [q3(0), q3(1), q3(2)] }, "höchstens 8 Anhänge je Rückfrage");
    const parsed = parseAsk({ questions: [{ question: "F?", attachments: [A1], options: [{ label: "A", attachment: A2 }, { label: "B" }] }] });
    expect(parsed && attachmentIds(parsed)).toEqual([A1, A2]);
  });

  it("checks the rules of an approval", () => {
    rej({ kind: "approval", decisions: [] }, "braucht ein „document“");
    rej(approval("document", { title: "T" }), "„markdown“ oder „url“");
    rej(approval("document", { title: "T", markdown: "  " }), "„markdown“ oder „url“");
    rej(doc("url", "ftp://x.de/a"), "http(s)-URL");
    rej(doc("url", "/relativ"), "http(s)-URL");
  });

  it("parses a stored ask with defaults and null for anything malformed", () => {
    const ask = parseAsk({ questions: [q()] });
    expect(ask?.kind).toBe("questions");
    expect(ask?.questions[0]).toMatchObject({ header: null, recommended: null, multi: false, attachments: [] });
    expect(ask?.questions[0]?.options[0]).toEqual({ label: "Option 0", description: null, attachment: null });
    expect(parseAsk({ questions: [] })).toBeNull();
    expect(parseAsk({ kind: null, questions: [q()] })).toBeNull();
    expect(parseAsk(undefined)).toBeNull();
  });
});

describe("answers", () => {
  const good = (v: JsonValue) => expect(validateAnswers(v), JSON.stringify(v).slice(0, 200)).toBeNull();
  const rejA = (v: JsonValue, fragment: string) => {
    const e = validateAnswers(v);
    expect(e, JSON.stringify(v).slice(0, 200)).not.toBeNull();
    expect(e).toContain(fragment);
  };
  const limitA = (max: number, fragment: string, make: (s: string) => JsonValue) => {
    good(make(a(max)));
    rejA(make(a(max + 1)), fragment);
  };
  const ans = (answers: JsonValue): Obj => ({ ask_comment_id: CID, answers });
  const decs = (decisions: JsonValue): Obj => ({ ask_comment_id: CID, decisions });

  it("accepts valid answers", () => {
    good(ans([{ selected: ["SQLite"] }]));
    good(ans([{ selected: [], other: "Etwas anderes" }]));
    good(ans([{ selected: ["A", "B"], other: "und mehr" }]));
    good({ ask_comment_id: CID, verdict: "approved", decisions: [{ ok: true }, { ok: true }], note: "Danke" });
    good({ ask_comment_id: CID, verdict: "changes", decisions: [{ ok: true }, { ok: false, note: "so nicht" }] });
    good({ ask_comment_id: CID });
  });

  it("handles null like the core", () => {
    good(ans([{ selected: ["A"], other: null }]));
    good({ ask_comment_id: CID, verdict: null, note: null });
    good(decs([{ ok: true, note: null }]));
    rejA(ans([{ selected: null, other: "x" }]), FORM);
    rejA({ ask_comment_id: CID, decisions: null }, FORM);
    rejA({ ask_comment_id: CID, answers: null }, FORM);
    rejA({ ask_comment_id: null }, FORM);
    rejA(null, FORM);
  });

  it("rejects invalid answers", () => {
    rejA({ ask_comment_id: "x" }, "Kommentar-ID");
    rejA(ans([{ selected: [] }]), "„selected“ oder „other“");
    rejA(ans([{ selected: [], other: " " }]), "„selected“ oder „other“");
    rejA(ans([{ selected: ["A"], extra: 1 }]), FORM);
    rejA({ ask_comment_id: CID, verdict: "x" }, FORM);
    rejA({ ask_comment_id: CID, extra: 1 }, FORM);
    rejA("text", FORM);
    rejA(ans([{ selected: ["A", "A"] }]), "doppelt gewählt");
    rejA({ ask_comment_id: CID, verdict: "approved", decisions: [{ ok: true }, { ok: false, note: "nein" }] }, "„approved“ verlangt");
    rejA({ ask_comment_id: CID, verdict: "changes", decisions: [{ ok: false }] }, "braucht eine „note“");
    rejA(decs([{ ok: false, note: "  " }]), "braucht eine „note“");
  });

  it("checks limits at the limit", () => {
    limitA(2000, "„other“ darf höchstens 2000", (s) => ans([{ other: s }]));
    limitA(60, "eine gewählte Option darf höchstens 60", (s) => ans([{ selected: [s] }]));
    limitA(2000, "eine „note“ darf höchstens 2000", (s) => decs([{ ok: false, note: s }]));
    limitA(2000, "„note“ darf höchstens 2000", (s) => ({ ask_comment_id: CID, note: s }));
    good(ans(Array(4).fill({ selected: ["A"] })));
    rejA(ans(Array(5).fill({ selected: ["A"] })), "höchstens 4 Antworten");
    const labels = (n: number) => Array.from({ length: n }, (_, i) => `L${i}`);
    good(ans([{ selected: labels(6) }]));
    rejA(ans([{ selected: labels(7) }]), "höchstens 6 gewählte");
    good(decs(Array(12).fill({ ok: true })));
    rejA(decs(Array(13).fill({ ok: true })), "höchstens 12 Entscheidungen");
    good(ans([{ other: "😀".repeat(2000) }]));
    rejA(ans([{ other: "😀".repeat(2001) }]), "„other“ darf höchstens 2000");
  });

  it("parses a stored answer", () => {
    expect(parseAnswers({ ask_comment_id: CID, answers: [{ selected: ["SQLite"] }] })).toEqual({
      ask_comment_id: CID,
      answers: [{ selected: ["SQLite"], other: null }],
      verdict: null,
      decisions: [],
      note: null,
    });
    expect(parseAnswers({ ask_comment_id: "x" })).toBeNull();
  });
});
