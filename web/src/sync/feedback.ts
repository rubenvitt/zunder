// Rückfrage (status "feedback", dev projects only): an agent waits on the owner's answer. The
// question is the agent's latest comment; a comment of the owner after it is the answer. The bar
// "Wartet auf dich", board cards and the detail panel read it from here.

import { compareTasks } from "./derived";
import { compareHlc, hlcWallMs } from "./hlc";
import type { Ask } from "./ask";
import type { Comment, Task } from "./types";

/** Entries the bar "Wartet auf dich" shows before it folds the rest behind "n weitere". */
export const ASK_BAR_FOLD = 3;

/**
 * What waits on the owner within a board: live tasks in feedback among `roots` and their
 * subtasks, the longest waiting first (status change, then rank order), each once.
 */
export function askEntries(roots: readonly Task[], descendantsOf: (id: string) => Task[]): Task[] {
  const seen = new Map<string, Task>();
  for (const root of roots) {
    for (const t of [root, ...descendantsOf(root.id)]) {
      if (!t.deleted && t.status === "feedback") seen.set(t.id, t);
    }
  }
  return [...seen.values()].sort((a, b) => compareHlc(a.status_hlc, b.status_hlc) || compareTasks(a, b));
}

/** The agent's chat: the task's own link, else the nearest ancestor's, else null. */
export function sessionUrlOf(task: Task, parentOf: (t: Task) => Task | undefined): string | null {
  const seen = new Set<string>();
  for (let t: Task | undefined = task; t && !seen.has(t.id); t = parentOf(t)) {
    if (t.session_url) return t.session_url;
    seen.add(t.id);
  }
  return null;
}

/**
 * One line for the bar: the agent's summary, else the first structured question, else the
 * document's title, else the question's first line, else "Wartet auf dich".
 */
export function askHeadline(task: Task, comments: readonly Comment[]): string {
  if (task.ask_summary) return task.ask_summary;
  const question = pendingQuestion(comments);
  const ask = question?.ask;
  const structured = ask?.questions[0]?.question.trim() || ask?.document?.title.trim();
  if (structured) return structured;
  const first = question ? cardExcerpt(question.comment.body).split("\n")[0]!.trim() : "";
  return first || "Wartet auf dich";
}

/** How long the task has waited, from its status change: "seit 5 Min.", "seit 2 Std.", "seit 3 Tagen". */
export function askAge(statusHlc: string, nowMs: number): string {
  const since = hlcWallMs(statusHlc);
  if (!Number.isFinite(since)) return "";
  const minutes = Math.floor(Math.max(0, nowMs - since) / 60_000);
  if (minutes < 1) return "gerade eben";
  if (minutes < 60) return `seit ${minutes} Min.`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `seit ${hours} Std.`;
  const days = Math.floor(hours / 24);
  return days === 1 ? "seit 1 Tag" : `seit ${days} Tagen`;
}

export interface Question {
  /**
   * The agent's latest comment (author set, no `answers`), or the latest comment when there is none.
   * A plain follow-up of the agent does not replace an unanswered structured question before it:
   * then this is the comment with the `ask`.
   */
  comment: Comment;
  /** The structured question of that comment, null for plain text. */
  ask: Ask | null;
  /** The owner answered after it (a comment with `answers` or without author): the task only waits to be handed back. */
  answered: boolean;
  /** That answer (the latest one), null while unanswered. */
  answer: Comment | null;
}

/** What the task asks, from its comments (oldest first); null without comments. */
export function pendingQuestion(comments: readonly Comment[]): Question | null {
  let last = -1;
  for (let i = comments.length - 1; i >= 0; i--) {
    const c = comments[i]!;
    if (c.author && !c.answers) {
      last = i;
      break;
    }
  }
  if (last < 0) {
    // Nobody signed: the latest note is all there is to show.
    const latest = comments[comments.length - 1];
    return latest ? { comment: latest, ask: latest.ask ?? null, answered: false, answer: null } : null;
  }
  const isAnswer = (c: Comment) => !c.author || !!c.answers;
  if (!comments[last]!.ask) {
    // A plain follow-up (a hint, a correction) keeps the form of the question it follows.
    for (let i = last - 1; i >= 0 && !isAnswer(comments[i]!); i--) {
      if (comments[i]!.ask) {
        last = i;
        break;
      }
    }
  }
  const comment = comments[last]!;
  const answer = comments.slice(last + 1).findLast(isAnswer) ?? null;
  return { comment, ask: comment.ask ?? null, answered: answer !== null, answer };
}

/** The excerpt for a board card: without blank lines, the card shows three lines at most. */
export function cardExcerpt(markdown: string, max = 220): string {
  return plainExcerpt(markdown, max).replace(/\n{2,}/g, "\n");
}

/**
 * Markdown as one calm line of reading text for a card or banner: code blocks, headings, list
 * markers, emphasis and link targets go, line breaks stay (the view clamps the lines).
 */
export function plainExcerpt(markdown: string, max = 280): string {
  const text = markdown
    .replace(/```[\s\S]*?```/g, " … ")
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/^[ \t]{0,3}#{1,6}[ \t]+/gm, "")
    .replace(/^[ \t]{0,3}>[ \t]?/gm, "")
    .replace(/^[ \t]*[-*+][ \t]+(?:\[[ xX]\][ \t]+)?/gm, "• ")
    .replace(/^[ \t]*(\d+)[.)][ \t]+/gm, "$1. ")
    .replace(/(\*\*|__)(.+?)\1/g, "$2")
    .replace(/(^|[^\w*])[*_]([^*_\n]+)[*_](?=[^\w*]|$)/g, "$1$2")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/[ \t]+/g, " ")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
  return text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
}
