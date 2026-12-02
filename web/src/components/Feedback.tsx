// Rückfrage (status "feedback"): an agent waits on the owner's answer. The detail opens with the
// question, an answer that hands the task back in one go and the way to the agent's chat.

import { createMemo, createSignal, Show } from "solid-js";
import { pendingQuestion, plainExcerpt, sessionUrlOf, type Question } from "../sync/feedback";
import type { Comment, Task } from "../sync/types";
import { hlcLabel, STATUS_LABELS } from "../labels";
import { answerFeedback, shorten } from "../state/actions";
import { commentsOf, data } from "../state/store";
import { toast } from "../state/ui";
import { ApprovalForm } from "./ApprovalForm";
import { AskFoot, AskForm, handBackTask } from "./AskForm";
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
 * Top of the detail while the task waits on the owner. The head says what is asked, by whom and
 * when, with the agent's chat one click away; below it the form of a structured question or
 * approval (ask), or for a plain question its text and one reply field. Every answer writes the
 * comment and in_progress in one push; the full question stays below under Kommentare.
 */
export function FeedbackPanel(props: { task: Task }) {
  const question = () => pendingQuestion(commentsOf(props.task.id));
  // The form belongs to one question: a newer one starts a fresh form.
  const structured = createMemo(
    () => {
      const q = question();
      return q?.ask ? { id: q.comment.id, ask: q.ask } : null;
    },
    null,
    { equals: (a, b) => a?.id === b?.id },
  );
  const approval = () => structured()?.ask.kind === "approval";
  // Answered but not handed back: the answer and „Zurückgeben“ first; the form only on request.
  const [againFor, setAgainFor] = createSignal<string | null>(null);
  const answered = () => {
    const q = question();
    return q?.answer && againFor() !== q.comment.id ? q.answer : null;
  };
  let section: HTMLElement | undefined;
  const answerAgain = () => {
    setAgainFor(question()?.comment.id ?? null);
    queueMicrotask(() => section?.querySelector<HTMLElement>(".ask-structured input, .ask-form textarea")?.focus());
  };
  const state = () =>
    question()?.answered ? "Beantwortet, noch nicht zurückgegeben" : approval() ? "Wartet auf deine Freigabe" : "Wartet auf deine Antwort";
  const heading = () => props.task.ask_summary ?? (approval() ? structured()!.ask.document?.title : null) ?? state();
  return (
    <section ref={section} class="ask-panel" classList={{ "ask-panel-approval": approval() }} aria-labelledby={`ask-${props.task.id}`}>
      <header class="ask-panel-head">
        <span class="ask-badge" aria-hidden="true">
          <Icon name={approval() ? "document" : "comment"} size={16} />
        </span>
        <div class="ask-panel-titles">
          <h3 id={`ask-${props.task.id}`}>{heading()}</h3>
          <Show when={question()} fallback={<span class="muted">Der Agent hat keine Frage hinterlassen. Plan und Beschreibung sagen, worum es geht.</span>}>
            {(q) => (
              <span class="muted">
                {/* Unless the state is the heading, it leads this line. */}
                <Show when={heading() !== state()}>{state()} · </Show>
                <span class="ask-author">{asker(q().comment.author)}</span> · {hlcLabel(q().comment.created_hlc)}
              </span>
            )}
          </Show>
        </div>
        <Show when={chatHref(props.task)}>
          {(href) => (
            <a class="ask-chat-link" href={href()} target="_blank" rel="noopener noreferrer" title="Chat des Agenten in neuem Tab öffnen">
              Chat ↗
            </a>
          )}
        </Show>
      </header>
      <Show
        when={answered()}
        fallback={
          <Show when={structured()} keyed fallback={<PlainReply task={props.task} question={question()} />}>
            {(s) =>
              s.ask.kind === "approval" ? <ApprovalForm task={props.task} commentId={s.id} ask={s.ask} /> : <AskForm task={props.task} commentId={s.id} ask={s.ask} />
            }
          </Show>
        }
      >
        {(answer) => <AnsweredReply task={props.task} answer={answer()} onAgain={answerAgain} />}
      </Show>
    </section>
  );
}

/** The answer is there, the task still waits: the answer in short, handing back as the one action. */
function AnsweredReply(props: { task: Task; answer: Comment; onAgain: () => void }) {
  return (
    <div class="ask-answered">
      <span class="ask-answered-label">{props.answer.author ? `Antwort von ${props.answer.author}` : "Deine Antwort"}</span>
      <blockquote class="ask-question ask-answer">{plainExcerpt(props.answer.body, 600)}</blockquote>
      <div class="ask-foot">
        <div class="ask-actions">
          <button class="btn btn-primary" type="button" onClick={() => handBackTask(props.task)} title="Aufgabe zurück auf „In Arbeit“">
            Zurückgeben
          </button>
        </div>
        <p class="ask-handback muted">
          <button type="button" class="link-button" onClick={() => props.onAgain()}>
            Erneut antworten
          </button>
        </p>
      </div>
    </div>
  );
}

/** A question without `ask`: its text, one reply field and one button. */
function PlainReply(props: { task: Task; question: Question | null }) {
  const [draft, setDraft] = createSignal("");
  let input: HTMLTextAreaElement | undefined;
  const reply = () => {
    const body = draft();
    if (!body.trim()) {
      input?.focus();
      return;
    }
    if (answerFeedback(props.task.id, body, true)) {
      setDraft("");
      toast(`Antwort gesendet, „${shorten(props.task.title)}“ → ${STATUS_LABELS.in_progress}`);
    }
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
    <>
      <Show when={props.question}>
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
          reply();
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
              reply();
            } else if (e.key === "Escape" && draft()) {
              e.stopPropagation();
              setDraft("");
            }
          }}
        />
        <AskFoot task={props.task}>
          <button class="btn btn-primary" type="submit" disabled={!draft().trim()} title="Antwort als Kommentar, Aufgabe zurück auf „In Arbeit“">
            Antworten
          </button>
        </AskFoot>
      </form>
    </>
  );
}
