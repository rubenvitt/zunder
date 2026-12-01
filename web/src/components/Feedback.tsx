// Rückfrage (status "feedback"): an agent waits on the owner's answer. The detail opens with the
// question, a reply that hands the task back in one go and the way to the agent's chat.

import { createSignal, Show } from "solid-js";
import { pendingQuestion, plainExcerpt, sessionUrlOf } from "../sync/feedback";
import type { Task } from "../sync/types";
import { hlcLabel, STATUS_LABELS } from "../labels";
import { answerFeedback, setStatus, shorten } from "../state/actions";
import { commentsOf, data } from "../state/store";
import { toast } from "../state/ui";
import { Icon } from "./Icon";
import { safeHref } from "./TaskLinks";

/** Who asked, for a heading: the comment's author, or "Notiz" for one of the owner's own. */
function asker(author: string | null): string {
  return author ?? "Notiz";
}

/** The agent's chat (the task's own link or its nearest ancestor's), when it is a safe http(s) link. */
export function chatHref(task: Task): string | undefined {
  const url = sessionUrlOf(task, (t) => (t.parent_id ? data.tasks[t.parent_id] : undefined));
  return url ? safeHref(url) : undefined;
}

/**
 * Top of the detail while the task waits on the owner: the question, a reply field and the
 * hand-back. "Antworten" writes the comment and in_progress in one push; the full question
 * (Markdown) stays below under Kommentare, one click away. The agent's summary, when it gave one,
 * heads the panel; its chat is one click away when the task (or an ancestor) links it.
 */
export function FeedbackPanel(props: { task: Task }) {
  const [draft, setDraft] = createSignal("");
  let input: HTMLTextAreaElement | undefined;
  const question = () => pendingQuestion(commentsOf(props.task.id));
  const state = () => (question()?.answered ? "Beantwortet, noch nicht zurückgegeben" : "Wartet auf deine Antwort");
  const reply = (handBack: boolean) => {
    const body = draft();
    if (!body.trim()) {
      input?.focus();
      return;
    }
    if (answerFeedback(props.task.id, body, handBack)) {
      setDraft("");
      toast(handBack ? `Antwort gesendet, „${shorten(props.task.title)}“ → ${STATUS_LABELS.in_progress}` : "Antwort gespeichert, die Rückfrage bleibt offen");
    }
  };
  const handBackOnly = () => {
    if (setStatus(props.task.id, "in_progress")) toast(`„${shorten(props.task.title)}“ → ${STATUS_LABELS.in_progress}`);
  };
  const showFull = (id: string) => {
    const el = document.querySelector<HTMLElement>(`.comment[data-comment-id="${CSS.escape(id)}"]`);
    if (!el) return;
    el.scrollIntoView({ behavior: "smooth", block: "center" });
    el.classList.remove("flash");
    void el.offsetWidth; // restart the animation
    el.classList.add("flash");
  };
  return (
    <section class="ask-panel" aria-labelledby={`ask-${props.task.id}`}>
      <header class="ask-panel-head">
        <span class="ask-badge" aria-hidden="true">
          <Icon name="comment" size={16} />
        </span>
        <div class="ask-panel-titles">
          <h3 id={`ask-${props.task.id}`}>{props.task.ask_summary ?? state()}</h3>
          <Show when={question()} fallback={<span class="muted">Der Agent hat keine Frage hinterlassen. Plan und Beschreibung sagen, worum es geht.</span>}>
            {(q) => (
              <span class="muted">
                {/* The summary took the heading: the state moves into this line. */}
                <Show when={props.task.ask_summary}>{state()} · </Show>
                <span class="ask-author">{asker(q().comment.author)}</span> · {hlcLabel(q().comment.created_hlc)}
              </span>
            )}
          </Show>
        </div>
      </header>
      <Show when={question()}>
        {(q) => (
          <>
            <blockquote class="ask-question">{plainExcerpt(q().comment.body, 900)}</blockquote>
            <button type="button" class="link-button ask-full" onClick={() => showFull(q().comment.id)}>
              Ganze Frage in den Kommentaren
            </button>
          </>
        )}
      </Show>
      <form
        class="ask-form"
        onSubmit={(e) => {
          e.preventDefault();
          reply(true);
        }}
      >
        <textarea
          ref={input}
          class="field ask-input"
          rows={3}
          placeholder="Deine Antwort … (Markdown, ⌘/Strg+Enter sendet und gibt zurück)"
          aria-label="Antwort auf die Rückfrage"
          value={draft()}
          onInput={(e) => setDraft(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
              e.preventDefault();
              reply(true);
            } else if (e.key === "Escape" && draft()) {
              e.stopPropagation();
              setDraft("");
            }
          }}
        />
        <div class="ask-actions">
          <button class="btn btn-primary btn-small" type="submit" disabled={!draft().trim()} title="Antwort als Kommentar, Aufgabe zurück auf „In Arbeit“">
            <Icon name="right" size={14} />
            Antworten und zurückgeben
          </button>
          <button class="btn btn-small" type="button" disabled={!draft().trim()} onClick={() => reply(false)} title="Nur kommentieren, die Rückfrage bleibt offen">
            Nur kommentieren
          </button>
          <span class="spacer" />
          <Show when={chatHref(props.task)}>
            {(href) => (
              <a class="btn btn-small" href={href()} target="_blank" rel="noopener noreferrer" title="Chat des Agenten in neuem Tab öffnen">
                Im Chat antworten ↗
              </a>
            )}
          </Show>
          <button class="btn btn-ghost btn-small" type="button" onClick={handBackOnly} title="Ohne Kommentar zurück auf „In Arbeit“, z. B. wenn du schon im Chat geantwortet hast">
            Ohne Antwort zurückgeben
          </button>
        </div>
      </form>
    </section>
  );
}
