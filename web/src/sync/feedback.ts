// Rückfrage (status "feedback", dev projects only): an agent waits on the owner's answer. The
// question is the agent's latest comment; a comment of the owner after it is the answer. Board
// cards and the detail panel read it from here.

import type { Comment } from "./types";

export interface Question {
  /** The agent's latest comment (author set), or the latest comment when no agent wrote one. */
  comment: Comment;
  /** The owner commented after it: answered, the task only waits to be handed back. */
  answered: boolean;
}

/** What the task asks, from its comments (oldest first); null without comments. */
export function pendingQuestion(comments: readonly Comment[]): Question | null {
  let last = -1;
  for (let i = comments.length - 1; i >= 0; i--) {
    if (comments[i]!.author) {
      last = i;
      break;
    }
  }
  if (last < 0) {
    // Nobody signed: the latest note is all there is to show.
    const latest = comments[comments.length - 1];
    return latest ? { comment: latest, answered: false } : null;
  }
  return { comment: comments[last]!, answered: comments.slice(last + 1).some((c) => !c.author) };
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
