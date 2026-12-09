// Antwort-Logik für strukturierte Rückfragen: Entwurf, Prüfung, Antwortobjekt und Markdown.

import { describe, expect, it } from "vitest";
import type { Answers, Ask, AskQuestion } from "../src/sync/ask";
import { validateAnswers } from "../src/sync/ask";
import { answerMarkdown, buildAnswers, canApprove, canRequestChanges, initialDraft, questionsComplete, type AskDraft } from "../src/sync/ask-form";

const ID = "a".repeat(24);

function question(extra: Partial<AskQuestion> = {}): AskQuestion {
  return {
    header: "Speicher",
    question: "Welche Datenbank?",
    options: [
      { label: "SQLite", description: null, attachment: null },
      { label: "a*b|c", description: null, attachment: null },
      { label: "Postgres", description: null, attachment: null },
    ],
    recommended: 1,
    multi: false,
    attachments: [],
    ...extra,
  };
}

function ask(extra: Partial<Ask> = {}): Ask {
  return { kind: "questions", context: null, questions: [question()], document: null, decisions: [], notes: [], ...extra };
}

const approval = (decisions: string[] = []): Ask =>
  ask({ kind: "approval", questions: [], document: { title: "Entwurf", markdown: "# x", url: null }, decisions: decisions.map((text) => ({ text })) });

describe("initialDraft", () => {
  it("preselects the recommendation and starts decisions on ok", () => {
    const a = ask({ questions: [question(), question({ recommended: null })], decisions: [{ text: "A" }, { text: "B" }] });
    const d = initialDraft(a);
    expect(d.questions).toEqual([
      { selected: ["a*b|c"], other: null },
      { selected: [], other: null },
    ]);
    expect(d.decisions).toEqual([
      { ok: true, note: "" },
      { ok: true, note: "" },
    ]);
    expect(d.note).toBe("");
  });
});

describe("questionsComplete", () => {
  it("needs a selection or a non-empty other per question", () => {
    const a = ask();
    const d = initialDraft(a);
    expect(questionsComplete(a, d)).toBe(true);
    d.questions[0] = { selected: [], other: null };
    expect(questionsComplete(a, d)).toBe(false);
    d.questions[0] = { selected: [], other: "  \n " };
    expect(questionsComplete(a, d)).toBe(false);
    d.questions[0] = { selected: [], other: "Etwas anderes" };
    expect(questionsComplete(a, d)).toBe(true);
  });

  it("allows several selections for multi", () => {
    const a = ask({ questions: [question({ multi: true })] });
    const d: AskDraft = { ...initialDraft(a), questions: [{ selected: ["SQLite", "Postgres"], other: null }] };
    expect(questionsComplete(a, d)).toBe(true);
    expect(buildAnswers(ID, a, d).answers[0]!.selected).toEqual(["SQLite", "Postgres"]);
  });
});

describe("approval gates", () => {
  it("approves without decisions but needs a note to request changes", () => {
    const a = approval();
    const d = initialDraft(a);
    expect(canApprove(a, d)).toBe(true);
    expect(canRequestChanges(a, d)).toBe(false);
    d.note = "  ";
    expect(canRequestChanges(a, d)).toBe(false);
    d.note = "Bitte kürzen";
    expect(canRequestChanges(a, d)).toBe(true);
  });

  it("blocks approving once a decision is rejected, and both without its note", () => {
    const a = approval(["A", "B"]);
    const d = initialDraft(a);
    d.decisions[1] = { ok: false, note: "" };
    expect(canApprove(a, d)).toBe(false);
    expect(canRequestChanges(a, d)).toBe(false);
    d.decisions[1] = { ok: false, note: "Lieber anders" };
    expect(canApprove(a, d)).toBe(false);
    expect(canRequestChanges(a, d)).toBe(true);
  });

  it("needs complete questions for both", () => {
    const a = ask({ ...approval(["A"]), questions: [question({ recommended: null })] });
    const d = initialDraft(a);
    expect(canApprove(a, d)).toBe(false);
    d.decisions[0] = { ok: false, note: "x" };
    expect(canRequestChanges(a, d)).toBe(false);
  });

  it("blocks requesting changes with a note on one decision but a blank one on another", () => {
    const a = approval(["A", "B"]);
    const d = initialDraft(a);
    d.decisions[0] = { ok: false, note: "x" };
    d.decisions[1] = { ok: false, note: " " };
    expect(canRequestChanges(a, d)).toBe(false);
  });
});

describe("buildAnswers", () => {
  it("builds a valid answer for questions", () => {
    const a = ask({ questions: [question(), question({ multi: true })] });
    const d = initialDraft(a);
    d.questions[1] = { selected: ["Postgres", "SQLite"], other: "  mit Replikation " };
    const r = buildAnswers(ID, a, d);
    expect(r).toEqual({
      ask_comment_id: ID,
      answers: [
        { selected: ["a*b|c"], other: null },
        { selected: ["SQLite", "Postgres"], other: "mit Replikation" },
      ],
      verdict: null,
      decisions: [],
      note: null,
    });
    expect(validateAnswers(r as never)).toBeNull();
  });

  it("keeps at most one selection without multi and only labels of the question", () => {
    const a = ask();
    const d = initialDraft(a);
    d.questions[0] = { selected: ["Postgres", "SQLite", "Unbekannt"], other: null };
    expect(buildAnswers(ID, a, d).answers[0]!.selected).toEqual(["SQLite"]);
    d.questions[0] = { selected: ["Unbekannt"], other: "frei" };
    const r = buildAnswers(ID, a, d);
    expect(r.answers[0]).toEqual({ selected: [], other: "frei" });
    expect(validateAnswers(r as never)).toBeNull();
  });

  it("builds approvals and changes", () => {
    const a = approval(["A", "B"]);
    const d = initialDraft(a);
    const ok = buildAnswers(ID, a, d, "approved");
    expect(ok.verdict).toBe("approved");
    expect(ok.decisions).toEqual([
      { ok: true, note: null },
      { ok: true, note: null },
    ]);
    expect(validateAnswers(ok as never)).toBeNull();

    d.decisions[1] = { ok: false, note: " Lieber anders " };
    d.note = "Danke";
    const ch = buildAnswers(ID, a, d, "changes");
    expect(ch.verdict).toBe("changes");
    expect(ch.decisions[1]).toEqual({ ok: false, note: "Lieber anders" });
    expect(ch.note).toBe("Danke");
    expect(validateAnswers(ch as never)).toBeNull();
  });
});

describe("answerMarkdown", () => {
  it("escapes labels and indents multi-line other", () => {
    const a = ask({ questions: [question({ multi: true }), question({ header: null, question: "Review Focus?" })] });
    const r: Answers = {
      ask_comment_id: ID,
      answers: [
        { selected: ["a*b|c", "SQLite"], other: null },
        { selected: [], other: "Zeile eins\nZeile zwei" },
      ],
      verdict: null,
      decisions: [],
      note: null,
    };
    expect(answerMarkdown(a, r)).toBe("**Speicher:** a\\*b\\|c, SQLite\n**Review Focus?:** Zeile eins\n  Zeile zwei");
  });

  it("joins labels and other", () => {
    const a = ask();
    const r: Answers = { ask_comment_id: ID, answers: [{ selected: ["SQLite"], other: "aber lokal" }], verdict: null, decisions: [], note: null };
    expect(answerMarkdown(a, r)).toBe("**Speicher:** SQLite — aber lokal");
  });

  it("keeps headers, questions, labels and decisions on one line", () => {
    const a = ask({
      questions: [
        question({ header: "Spei\ncher", options: [{ label: "SQ\nLite", description: null, attachment: null }, { label: "Postgres", description: null, attachment: null }] }),
        question({ header: null, question: "Welche\n\nDatenbank?" }),
      ],
      decisions: [{ text: "Name\n\nneu" }],
    });
    const r: Answers = {
      ask_comment_id: ID,
      answers: [
        { selected: ["SQ\nLite"], other: null },
        { selected: ["SQLite"], other: null },
      ],
      verdict: "changes",
      decisions: [{ ok: false, note: "anders" }],
      note: null,
    };
    expect(answerMarkdown(a, r)).toBe("**Spei cher:** SQ Lite\n**Welche Datenbank?:** SQLite\n\n**Änderungen angefordert**\n- Name neu → anders");
  });

  it("writes approvals with changed decisions and the note", () => {
    const a = approval(["Weiter so", "Name *neu*"]);
    const ok: Answers = { ask_comment_id: ID, answers: [], verdict: "approved", decisions: [{ ok: true, note: null }, { ok: true, note: null }], note: null };
    expect(answerMarkdown(a, ok)).toBe("**Freigegeben**");
    const ch: Answers = {
      ask_comment_id: ID,
      answers: [],
      verdict: "changes",
      decisions: [{ ok: true, note: null }, { ok: false, note: "besser\nanders" }],
      note: "Insgesamt _gut_",
    };
    expect(answerMarkdown(a, ch)).toBe("**Änderungen angefordert**\n- Name \\*neu\\* → besser\n  anders\n\nInsgesamt \\_gut\\_");
  });
});
