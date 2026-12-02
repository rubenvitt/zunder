// The owner's answer to a structured Rückfrage: the form's draft, what may be sent, the `answers`
// object and its readable Markdown (the comment body, for people and agents without the UI).

import type { Answers, Ask, DecisionAnswer, QuestionAnswer } from "./ask";

export interface AskDraft {
  questions: { selected: string[]; other: string | null }[];
  decisions: { ok: boolean; note: string }[];
  note: string;
}

const blank = (s: string | null | undefined) => s === null || s === undefined || /^\p{White_Space}*$/u.test(s);

/** The recommendation preselected, every decision on "passt". */
export function initialDraft(ask: Ask): AskDraft {
  return {
    questions: ask.questions.map((q) => {
      const rec = q.recommended === null ? undefined : q.options[q.recommended];
      return { selected: rec ? [rec.label] : [], other: null };
    }),
    decisions: ask.decisions.map(() => ({ ok: true, note: "" })),
    note: "",
  };
}

/** Every question has a selection or a non-empty free answer. */
export function questionsComplete(ask: Ask, d: AskDraft): boolean {
  return ask.questions.every((_, i) => {
    const q = d.questions[i];
    return !!q && (q.selected.length > 0 || !blank(q.other));
  });
}

/** Questions complete and every decision accepted. */
export function canApprove(ask: Ask, d: AskDraft): boolean {
  return questionsComplete(ask, d) && ask.decisions.every((_, i) => d.decisions[i]?.ok !== false);
}

/** Questions complete, every rejected decision explained, and something to change or say. */
export function canRequestChanges(ask: Ask, d: AskDraft): boolean {
  if (!questionsComplete(ask, d)) return false;
  const rejected = ask.decisions.map((_, i) => d.decisions[i]).filter((x) => x?.ok === false);
  if (rejected.some((x) => blank(x!.note))) return false;
  return rejected.length > 0 || !blank(d.note);
}

const trimmed = (s: string | null | undefined): string | null => (blank(s) ? null : s!.trim());

/** The `answers` object for the draft, shaped against the ask so that it passes `validateAnswers`. */
export function buildAnswers(askCommentId: string, ask: Ask, d: AskDraft, verdict?: "approved" | "changes"): Answers {
  const answers: QuestionAnswer[] = ask.questions.map((q, i) => {
    const picked = d.questions[i]?.selected ?? [];
    let selected = q.options.map((o) => o.label).filter((l) => picked.includes(l));
    if (!q.multi) selected = selected.slice(0, 1);
    return { selected, other: trimmed(d.questions[i]?.other) };
  });
  const decisions: DecisionAnswer[] = ask.decisions.map((_, i) => {
    const x = d.decisions[i];
    return x && !x.ok ? { ok: false, note: trimmed(x.note) } : { ok: true, note: null };
  });
  const v = ask.kind === "approval" ? (verdict ?? (decisions.every((x) => x.ok) ? "approved" : "changes")) : (verdict ?? null);
  return { ask_comment_id: askCommentId, answers, verdict: v, decisions, note: trimmed(d.note) };
}

const escape = (s: string) => s.replace(/[\\`*_[\]<>|~]/g, "\\$&");
/** Escaped on one line: a line break of the agent must not end the bold run or the list entry. */
const flat = (s: string) => escape(s.trim().split(/\s+/u).join(" "));
/** Escaped, with continuation lines indented so that they belong to their entry. */
const text = (s: string) => escape(s).replace(/\r?\n/g, "\n  ");

/** Readable Markdown of the answer, one entry per line. */
export function answerMarkdown(ask: Ask, a: Answers): string {
  const blocks: string[] = [];
  const lines = ask.questions.map((q, i) => {
    const r = a.answers[i];
    const parts: string[] = [];
    if (r && r.selected.length > 0) parts.push(r.selected.map(flat).join(", "));
    if (r && !blank(r.other)) parts.push(text(r.other!.trim()));
    return `**${flat(q.header ?? q.question)}:** ${parts.join(" — ")}`;
  });
  if (lines.length > 0) blocks.push(lines.join("\n"));
  if (a.verdict) {
    const head = [a.verdict === "approved" ? "**Freigegeben**" : "**Änderungen angefordert**"];
    ask.decisions.forEach((dec, i) => {
      const r = a.decisions[i];
      if (r && !r.ok) head.push(`- ${flat(dec.text)} → ${text((r.note ?? "").trim())}`);
    });
    blocks.push(head.join("\n"));
  }
  if (!blank(a.note)) blocks.push(text(a.note!.trim()));
  return blocks.join("\n\n");
}
