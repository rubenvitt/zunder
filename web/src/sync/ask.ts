// Shape of a comment's `ask` (structured question) and `answers` (structured answer),
// mirroring zunder_core::ask. The messages match the core so the UI shows the same reason
// as the server. Lengths count code points like `title`.

import { isCanonicalId } from "./ids";
import type { JsonValue } from "./types";
import { isHttpUrl } from "./url";

export const MAX_ASK_QUESTIONS = 4;
export const MIN_ASK_OPTIONS = 2;
export const MAX_ASK_OPTIONS = 6;
export const MAX_ASK_QUESTION_CHARS = 300;
export const MAX_ASK_HEADER_CHARS = 24;
export const MAX_ASK_LABEL_CHARS = 60;
export const MAX_ASK_DESCRIPTION_CHARS = 200;
export const MAX_ASK_CONTEXT_CHARS = 20_000;
export const MAX_ASK_DOCUMENT_TITLE_CHARS = 120;
export const MAX_ASK_DOCUMENT_CHARS = 200_000;
export const MAX_ASK_DECISIONS = 12;
export const MAX_ASK_DECISION_CHARS = 300;
export const MAX_ASK_NOTES = 6;
export const MAX_ASK_NOTE_CHARS = 300;
export const MAX_ANSWER_CHARS = 2000;
export const MAX_QUESTION_ATTACHMENTS = 3;
export const MAX_ASK_ATTACHMENTS = 8;

export type AskKind = "questions" | "approval";

export interface AskOption {
  label: string;
  description: string | null;
  /** ID of an attachment (screenshot or mockup) showing this option. */
  attachment: string | null;
}

export interface AskQuestion {
  header: string | null;
  question: string;
  options: AskOption[];
  /** Index into `options`. */
  recommended: number | null;
  multi: boolean;
  /** IDs of attachments shown with the question; kept by the server until the answer. */
  attachments: string[];
}

/** The draft of an approval: `markdown` and/or an http(s) `url`. */
export interface AskDocument {
  title: string;
  markdown: string | null;
  url: string | null;
}

export interface Ask {
  kind: AskKind;
  /** Markdown background of the agent. */
  context: string | null;
  questions: AskQuestion[];
  document: AskDocument | null;
  decisions: { text: string }[];
  notes: string[];
}

export interface QuestionAnswer {
  selected: string[];
  other: string | null;
}

export interface DecisionAnswer {
  ok: boolean;
  note: string | null;
}

export interface Answers {
  ask_comment_id: string;
  answers: QuestionAnswer[];
  verdict: "approved" | "changes" | null;
  decisions: DecisionAnswer[];
  note: string | null;
}

type Obj = { [key: string]: JsonValue };
type Result<T> = { ok: T } | { error: string };

const isObj = (v: JsonValue | undefined): v is Obj => v !== null && typeof v === "object" && !Array.isArray(v);
const chars = (s: string) => [...s].length;
const blank = (s: string) => /^\p{White_Space}*$/u.test(s);
const fail = (error: string): { error: string } => ({ error });

const ASK_FORM =
  "„ask“ muss null oder ein Objekt {\"kind\"?: \"questions\"|\"approval\", \"context\"?, \"questions\"?: […], \"document\"?, \"decisions\"?, \"notes\"?} sein (unbekannte Schlüssel sind nicht erlaubt).";
const ANSWERS_FORM =
  "„answers“ muss null oder ein Objekt {\"ask_comment_id\", \"answers\"?: […], \"verdict\"?: \"approved\"|\"changes\", \"decisions\"?: […], \"note\"?} sein (unbekannte Schlüssel sind nicht erlaubt).";

const ATTACHMENT_ID = "„ask“: ein Anhang muss eine Anhang-ID sein (aus upload_attachment).";

/** Only the listed keys, each `undefined` or of the right type; false on any other key. */
function onlyKeys(o: Obj, keys: string[]): boolean {
  return Object.keys(o).every((k) => keys.includes(k));
}

/** Optional text (absent or null), else null for a value of the wrong type. */
function optText(o: Obj, key: string): string | null | undefined {
  const v = o[key];
  if (v === undefined || v === null) return null;
  return typeof v === "string" ? v : undefined;
}

function list(o: Obj, key: string): JsonValue[] | undefined {
  const v = o[key];
  if (v === undefined) return [];
  return Array.isArray(v) ? v : undefined;
}

function tooLong(what: string, max: number, s: string): string | null {
  return chars(s) > max ? `${what} darf höchstens ${max} Zeichen lang sein.` : null;
}

function nonBlank(what: string, s: string): string | null {
  return blank(s) ? `${what} darf nicht leer sein.` : null;
}

function checkQuestion(v: JsonValue): Result<AskQuestion> {
  if (!isObj(v) || !onlyKeys(v, ["header", "question", "options", "recommended", "multi", "attachments"])) return fail(ASK_FORM);
  const header = optText(v, "header");
  const rec = v.recommended;
  const multi = v.multi;
  const attachments = list(v, "attachments");
  if (
    header === undefined ||
    !attachments ||
    !attachments.every((a) => typeof a === "string") ||
    typeof v.question !== "string" ||
    !Array.isArray(v.options) ||
    !(rec === undefined || rec === null || (typeof rec === "number" && Number.isInteger(rec) && rec >= 0)) ||
    !(multi === undefined || typeof multi === "boolean")
  ) {
    return fail(ASK_FORM);
  }
  const options: AskOption[] = [];
  for (const o of v.options) {
    if (!isObj(o) || !onlyKeys(o, ["label", "description", "attachment"]) || typeof o.label !== "string") return fail(ASK_FORM);
    const description = optText(o, "description");
    const attachment = optText(o, "attachment");
    if (description === undefined || attachment === undefined) return fail(ASK_FORM);
    options.push({ label: o.label, description, attachment });
  }
  const err =
    nonBlank("„ask“: eine Frage", v.question) ??
    tooLong("„ask“: eine Frage", MAX_ASK_QUESTION_CHARS, v.question) ??
    (header === null ? null : tooLong("„ask“: „header“", MAX_ASK_HEADER_CHARS, header));
  if (err) return fail(err);
  if (options.length < MIN_ASK_OPTIONS || options.length > MAX_ASK_OPTIONS) {
    return fail(`„ask“: jede Frage braucht ${MIN_ASK_OPTIONS} bis ${MAX_ASK_OPTIONS} Optionen.`);
  }
  const seen = new Set<string>();
  for (const o of options) {
    const e =
      nonBlank("„ask“: eine Option", o.label) ??
      tooLong("„ask“: eine Option", MAX_ASK_LABEL_CHARS, o.label) ??
      (seen.has(o.label) ? `„ask“: die Option „${o.label}“ kommt in einer Frage doppelt vor.` : null) ??
      (o.description === null ? null : tooLong("„ask“: eine Beschreibung", MAX_ASK_DESCRIPTION_CHARS, o.description));
    if (e) return fail(e);
    seen.add(o.label);
  }
  const ids = attachments as string[];
  if (ids.length > MAX_QUESTION_ATTACHMENTS) return fail(`„ask“: höchstens ${MAX_QUESTION_ATTACHMENTS} Anhänge je Frage.`);
  if ([...ids, ...options.flatMap((o) => (o.attachment === null ? [] : [o.attachment]))].some((id) => !isCanonicalId(id))) {
    return fail(ATTACHMENT_ID);
  }
  if (typeof rec === "number" && rec >= options.length) return fail("„ask“: „recommended“ muss ein Index einer Option sein.");
  return { ok: { header, question: v.question, options, recommended: typeof rec === "number" ? rec : null, multi: multi === true, attachments: ids } };
}

function checkDocument(v: JsonValue): Result<AskDocument> {
  if (!isObj(v) || !onlyKeys(v, ["title", "markdown", "url"]) || typeof v.title !== "string") return fail(ASK_FORM);
  const markdown = optText(v, "markdown");
  const url = optText(v, "url");
  if (markdown === undefined || url === undefined) return fail(ASK_FORM);
  const err =
    nonBlank("„ask“: der Titel des Dokuments", v.title) ?? tooLong("„ask“: der Titel des Dokuments", MAX_ASK_DOCUMENT_TITLE_CHARS, v.title);
  if (err) return fail(err);
  if ((markdown === null || blank(markdown)) && url === null) return fail("„ask“: ein „document“ braucht „markdown“ oder „url“.");
  if (markdown !== null) {
    const e = tooLong("„ask“: „markdown“", MAX_ASK_DOCUMENT_CHARS, markdown);
    if (e) return fail(e);
  }
  if (url !== null && !isHttpUrl(url)) return fail("„ask“: die „url“ des Dokuments muss eine http(s)-URL sein.");
  return { ok: { title: v.title, markdown, url } };
}

function checkAsk(v: JsonValue | undefined): Result<Ask> {
  if (!isObj(v) || !onlyKeys(v, ["kind", "context", "questions", "document", "decisions", "notes"])) return fail(ASK_FORM);
  const kind = v.kind === undefined ? "questions" : v.kind;
  const context = optText(v, "context");
  const rawQuestions = list(v, "questions");
  const rawDecisions = list(v, "decisions");
  const rawNotes = list(v, "notes");
  if (
    (kind !== "questions" && kind !== "approval") ||
    context === undefined ||
    !rawQuestions ||
    !rawDecisions ||
    !rawNotes ||
    (v.document !== undefined && v.document !== null && !isObj(v.document))
  ) {
    return fail(ASK_FORM);
  }
  const questions: AskQuestion[] = [];
  const decisions: { text: string }[] = [];
  for (const q of rawQuestions) {
    const r = checkQuestion(q);
    if ("error" in r) return r;
    questions.push(r.ok);
  }
  for (const d of rawDecisions) {
    if (!isObj(d) || !onlyKeys(d, ["text"]) || typeof d.text !== "string") return fail(ASK_FORM);
    decisions.push({ text: d.text });
  }
  if (!rawNotes.every((n) => typeof n === "string")) return fail(ASK_FORM);
  const notes = rawNotes as string[];
  let document: AskDocument | null = null;
  if (isObj(v.document)) {
    const r = checkDocument(v.document);
    if ("error" in r) return r;
    document = r.ok;
  }
  if (context !== null) {
    const e = tooLong("„ask“: „context“", MAX_ASK_CONTEXT_CHARS, context);
    if (e) return fail(e);
  }
  if (questions.length > MAX_ASK_QUESTIONS) return fail(`„ask“: höchstens ${MAX_ASK_QUESTIONS} Fragen.`);
  if (kind === "questions" && questions.length === 0) return fail("„ask“: mindestens eine Frage nötig.");
  const attachments = attachmentIds({ questions });
  if (attachments.length > MAX_ASK_ATTACHMENTS) return fail(`„ask“: höchstens ${MAX_ASK_ATTACHMENTS} Anhänge je Rückfrage.`);
  const seenAttachments = new Set<string>();
  for (const id of attachments) {
    if (seenAttachments.has(id)) return fail(`„ask“: der Anhang „${id}“ kommt doppelt vor.`);
    seenAttachments.add(id);
  }
  if (kind === "approval" && document === null) return fail("„ask“: eine Freigabe braucht ein „document“.");
  if (decisions.length > MAX_ASK_DECISIONS) return fail(`„ask“: höchstens ${MAX_ASK_DECISIONS} Entscheidungen.`);
  for (const d of decisions) {
    const e = nonBlank("„ask“: eine Entscheidung", d.text) ?? tooLong("„ask“: eine Entscheidung", MAX_ASK_DECISION_CHARS, d.text);
    if (e) return fail(e);
  }
  if (notes.length > MAX_ASK_NOTES) return fail(`„ask“: höchstens ${MAX_ASK_NOTES} Hinweise.`);
  for (const n of notes) {
    const e = nonBlank("„ask“: ein Hinweis", n) ?? tooLong("„ask“: ein Hinweis", MAX_ASK_NOTE_CHARS, n);
    if (e) return fail(e);
  }
  return { ok: { kind, context, questions, document, decisions, notes } };
}

function checkAnswers(v: JsonValue | undefined): Result<Answers> {
  if (!isObj(v) || !onlyKeys(v, ["ask_comment_id", "answers", "verdict", "decisions", "note"])) return fail(ANSWERS_FORM);
  const rawAnswers = list(v, "answers");
  const rawDecisions = list(v, "decisions");
  const note = optText(v, "note");
  const verdict = v.verdict === undefined ? null : v.verdict;
  if (
    typeof v.ask_comment_id !== "string" ||
    !rawAnswers ||
    !rawDecisions ||
    note === undefined ||
    !(verdict === null || verdict === "approved" || verdict === "changes")
  ) {
    return fail(ANSWERS_FORM);
  }
  const answers: QuestionAnswer[] = [];
  for (const a of rawAnswers) {
    if (!isObj(a) || !onlyKeys(a, ["selected", "other"])) return fail(ANSWERS_FORM);
    const selected = list(a, "selected");
    const other = optText(a, "other");
    if (!selected || other === undefined || !selected.every((s) => typeof s === "string")) return fail(ANSWERS_FORM);
    answers.push({ selected: selected as string[], other });
  }
  const decisions: DecisionAnswer[] = [];
  for (const d of rawDecisions) {
    if (!isObj(d) || !onlyKeys(d, ["ok", "note"]) || typeof d.ok !== "boolean") return fail(ANSWERS_FORM);
    const n = optText(d, "note");
    if (n === undefined) return fail(ANSWERS_FORM);
    decisions.push({ ok: d.ok, note: n });
  }
  if (!isCanonicalId(v.ask_comment_id)) return fail("„answers“: „ask_comment_id“ muss eine Kommentar-ID sein.");
  if (answers.length > MAX_ASK_QUESTIONS) return fail(`„answers“: höchstens ${MAX_ASK_QUESTIONS} Antworten.`);
  for (const r of answers) {
    if (r.selected.length === 0 && (r.other === null || blank(r.other))) {
      return fail("„answers“: jede Antwort braucht „selected“ oder „other“.");
    }
    if (r.selected.length > MAX_ASK_OPTIONS) return fail(`„answers“: höchstens ${MAX_ASK_OPTIONS} gewählte Optionen.`);
    const seen = new Set<string>();
    for (const s of r.selected) {
      const e = tooLong("„answers“: eine gewählte Option", MAX_ASK_LABEL_CHARS, s);
      if (e) return fail(e);
      if (seen.has(s)) return fail(`„answers“: „${s}“ ist doppelt gewählt.`);
      seen.add(s);
    }
    if (r.other !== null) {
      const e = tooLong("„answers“: „other“", MAX_ANSWER_CHARS, r.other);
      if (e) return fail(e);
    }
  }
  if (decisions.length > MAX_ASK_DECISIONS) return fail(`„answers“: höchstens ${MAX_ASK_DECISIONS} Entscheidungen.`);
  for (const d of decisions) {
    if (!d.ok && (d.note === null || blank(d.note))) return fail("„answers“: eine abgelehnte Entscheidung braucht eine „note“.");
    if (d.note !== null) {
      const e = tooLong("„answers“: eine „note“", MAX_ANSWER_CHARS, d.note);
      if (e) return fail(e);
    }
  }
  if (verdict === "approved" && decisions.some((d) => !d.ok)) {
    return fail("„answers“: „approved“ verlangt, dass alle Entscheidungen passen.");
  }
  if (note !== null) {
    const e = tooLong("„answers“: „note“", MAX_ANSWER_CHARS, note);
    if (e) return fail(e);
  }
  return { ok: { ask_comment_id: v.ask_comment_id, answers, verdict, decisions, note } };
}

/** The attachment IDs of an ask in order: per question its own, then those of its options. */
export function attachmentIds(ask: Pick<Ask, "questions">): string[] {
  return ask.questions.flatMap((q) => [...q.attachments, ...q.options.flatMap((o) => (o.attachment === null ? [] : [o.attachment]))]);
}

/** German reason why `v` is not a valid `ask`, or null when it is one. */
export function validateAsk(v: JsonValue): string | null {
  const r = checkAsk(v);
  return "error" in r ? r.error : null;
}

/** German reason why `v` is not a valid `answers`, or null when it is one. */
export function validateAnswers(v: JsonValue): string | null {
  const r = checkAnswers(v);
  return "error" in r ? r.error : null;
}

/** Strictly parses a stored `ask`; null for none or a malformed value. */
export function parseAsk(v: JsonValue | undefined): Ask | null {
  const r = checkAsk(v);
  return "ok" in r ? r.ok : null;
}

/** Strictly parses a stored `answers`; null for none or a malformed value. */
export function parseAnswers(v: JsonValue | undefined): Answers | null {
  const r = checkAnswers(v);
  return "ok" in r ? r.ok : null;
}
