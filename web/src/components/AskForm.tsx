// A structured Rückfrage as a form: each question with its options (the recommendation
// preselected), an own answer only when needed, the agent's reasoning folded away and one
// primary action. The pieces below are shared with the approval (ApprovalForm).

import { createSignal, For, Index, Show, type JSX } from "solid-js";
import { createStore, type SetStoreFunction } from "solid-js/store";
import type { Ask, AskQuestion } from "../sync/ask";
import { answerMarkdown, buildAnswers, initialDraft, questionsComplete, type AskDraft } from "../sync/ask-form";
import type { Task } from "../sync/types";
import { STATUS_LABELS } from "../labels";
import { setStatus, shorten, submitAnswers } from "../state/actions";
import { toast } from "../state/ui";
import { AskAttachment, QuestionAttachments } from "./AskAttachment";
import { MarkdownField } from "./MarkdownField";

let seq = 0;
/** A prefix for the ids that tie labels and descriptions to their inputs. */
export function formId(): string {
  seq += 1;
  return `ask-form-${seq}`;
}

/** Sends the answer: one comment with `answers` and the task back to in_progress. */
export function sendAnswers(task: Task, commentId: string, ask: Ask, draft: AskDraft, verdict?: "approved" | "changes"): boolean {
  const answers = buildAnswers(commentId, ask, draft, verdict);
  if (!submitAnswers(task.id, commentId, answers, answerMarkdown(ask, answers))) return false;
  const what = answers.verdict === "approved" ? "Freigegeben" : answers.verdict === "changes" ? "Änderungen angefordert" : "Antwort gesendet";
  toast(`${what}, „${shorten(task.title)}“ → ${STATUS_LABELS.in_progress}`);
  return true;
}

/**
 * ⌘/Strg+Enter anywhere in the form runs `run` (it checks itself whether it may). A plain Enter on
 * an option does nothing: with the recommendation preselected, the browser's implicit submit would
 * answer with one keypress. Space and the arrows pick as usual.
 */
export function submitShortcut(run: () => void) {
  return (e: KeyboardEvent) => {
    if (e.key !== "Enter") return;
    if (e.metaKey || e.ctrlKey) {
      e.preventDefault();
      run();
    } else if (e.target instanceof HTMLInputElement && (e.target.type === "radio" || e.target.type === "checkbox")) {
      e.preventDefault();
    }
  };
}

/** One option row: the whole row is the label, the description muted under the label. */
function OptionRow(props: {
  type: "radio" | "checkbox";
  name: string;
  id: string;
  label: string;
  description?: string | null;
  /** Screenshot or mockup of this option. */
  attachment?: string | null;
  recommended?: boolean;
  checked: boolean;
  onChange: () => void;
}) {
  const described = () => [props.recommended ? `${props.id}-rec` : "", props.description ? `${props.id}-desc` : ""].filter(Boolean).join(" ");
  return (
    <label class="ask-option" classList={{ checked: props.checked }}>
      <input
        type={props.type}
        name={props.name}
        checked={props.checked}
        aria-labelledby={`${props.id}-label`}
        aria-describedby={described() || undefined}
        onChange={() => props.onChange()}
      />
      <span class="ask-option-text">
        <span class="ask-option-line">
          <span class="ask-option-label" id={`${props.id}-label`}>
            {props.label}
          </span>
          <Show when={props.recommended}>
            <span class="ask-rec" id={`${props.id}-rec`}>
              empfohlen
            </span>
          </Show>
        </span>
        <Show when={props.description}>
          <span class="ask-option-desc" id={`${props.id}-desc`}>
            {props.description}
          </span>
        </Show>
        <Show when={props.attachment}>{(id) => <AskAttachment id={id()} variant="option" label={props.label} />}</Show>
      </span>
    </label>
  );
}

/** The questions of an ask, bound to the draft. */
export function QuestionFields(props: { ask: Ask; draft: AskDraft; setDraft: SetStoreFunction<AskDraft>; id: string }) {
  const count = () => props.ask.questions.length;
  return (
    <Index each={props.ask.questions}>
      {(q, i) => <QuestionField question={q()} index={i} count={count()} draft={props.draft} setDraft={props.setDraft} id={`${props.id}-q${i}`} />}
    </Index>
  );
}

function QuestionField(props: { question: AskQuestion; index: number; count: number; draft: AskDraft; setDraft: SetStoreFunction<AskDraft>; id: string }) {
  const q = () => props.question;
  const state = () => props.draft.questions[props.index]!;
  const own = () => state().other !== null;
  // Short labels without descriptions sit side by side (on wide screens).
  // Options with pictures sit side by side too, to compare them.
  const inline = () => q().options.every((o) => !o.description && [...o.label].length <= 24);
  const pictured = () => q().options.some((o) => o.attachment);
  const pick = (label: string) => {
    if (q().multi) {
      const selected = state().selected.includes(label) ? state().selected.filter((l) => l !== label) : [...state().selected, label];
      props.setDraft("questions", props.index, "selected", selected);
    } else {
      props.setDraft("questions", props.index, { selected: [label], other: null });
    }
  };
  const pickOwn = () => {
    if (q().multi) props.setDraft("questions", props.index, "other", own() ? null : "");
    else props.setDraft("questions", props.index, { selected: [], other: "" });
  };
  return (
    <fieldset class="ask-q">
      <legend class="ask-q-legend">
        <Show when={props.count > 1 || q().header}>
          <span class="ask-q-eyebrow">
            <Show when={props.count > 1}>
              <span class="ask-q-count">
                {props.index + 1}/{props.count}
              </span>
            </Show>
            <Show when={props.count > 1 && q().header}>
              <span aria-hidden="true"> · </span>
            </Show>
            <Show when={q().header}>{q().header}</Show>
          </span>
        </Show>
        <span class="ask-q-text">{q().question}</span>
        <Show when={q().multi}>
          <span class="ask-q-hint">Mehrere möglich</span>
        </Show>
      </legend>
      <QuestionAttachments ids={q().attachments} question={q().question} />
      <div class="ask-options" classList={{ "ask-options-inline": inline() && !pictured(), "ask-options-pictured": pictured() }}>
        <For each={q().options}>
          {(o, k) => (
            <OptionRow
              type={q().multi ? "checkbox" : "radio"}
              name={props.id}
              id={`${props.id}-o${k()}`}
              label={o.label}
              description={o.description}
              attachment={o.attachment}
              recommended={q().recommended === k()}
              checked={state().selected.includes(o.label) && (q().multi || !own())}
              onChange={() => pick(o.label)}
            />
          )}
        </For>
        <OptionRow type={q().multi ? "checkbox" : "radio"} name={props.id} id={`${props.id}-own`} label="Eigene Antwort …" checked={own()} onChange={pickOwn} />
      </div>
      <Show when={own()}>
        <textarea
          ref={(el) => queueMicrotask(() => el.focus())}
          class="field ask-own"
          rows={2}
          maxLength={2000}
          aria-label={`Eigene Antwort zu Frage ${props.index + 1}`}
          placeholder={q().multi ? "Was noch? …" : "Deine Antwort …"}
          value={state().other ?? ""}
          onInput={(e) => props.setDraft("questions", props.index, "other", e.currentTarget.value)}
        />
      </Show>
    </fieldset>
  );
}

/** The agent's reasoning (Markdown), folded. */
export function AskContext(props: { markdown: string | null }) {
  return (
    <Show when={props.markdown}>
      {(md) => (
        <details class="ask-context">
          <summary>Begründung des Agenten</summary>
          <MarkdownField readonly class="ask-context-text" label="Begründung des Agenten" value={md()} />
        </details>
      )}
    </Show>
  );
}

/** Small hints of the agent, each with an info mark. */
export function AskNotes(props: { notes: string[] }) {
  return (
    <Show when={props.notes.length > 0}>
      <ul class="ask-notes">
        <For each={props.notes}>
          {(n) => (
            <li>
              <span class="ask-info" aria-hidden="true">
                i
              </span>
              <span class="ask-note">{n}</span>
            </li>
          )}
        </For>
      </ul>
    </Show>
  );
}

/** Back to „In Arbeit“ without a comment. */
export function handBackTask(task: Task) {
  if (setStatus(task.id, "in_progress")) toast(`„${shorten(task.title)}“ → ${STATUS_LABELS.in_progress}`);
}

/**
 * The bottom of every Rückfrage: the actions (primary first in the DOM, on the right on wide
 * screens) and the quiet way back for an answer given in the chat.
 */
export function AskFoot(props: { task: Task; children: JSX.Element }) {
  const handBack = () => handBackTask(props.task);
  return (
    <div class="ask-foot">
      <div class="ask-actions">{props.children}</div>
      <p class="ask-handback muted">
        Schon im Chat beantwortet?{" "}
        <button type="button" class="link-button" onClick={handBack} title="Ohne Kommentar zurück auf „In Arbeit“">
          Ohne Antwort zurückgeben
        </button>
      </p>
    </div>
  );
}

/** The form of a structured question (`kind: "questions"`). */
export function AskForm(props: { task: Task; commentId: string; ask: Ask }) {
  const [draft, setDraft] = createStore<AskDraft>(initialDraft(props.ask));
  const [sending, setSending] = createSignal(false);
  const id = formId();
  const ready = () => questionsComplete(props.ask, draft) && !sending();
  const send = () => {
    if (!ready()) return;
    setSending(true);
    if (!sendAnswers(props.task, props.commentId, props.ask, draft)) setSending(false);
  };
  return (
    <form
      class="ask-structured"
      onSubmit={(e) => {
        e.preventDefault();
        send();
      }}
      onKeyDown={submitShortcut(send)}
    >
      <QuestionFields ask={props.ask} draft={draft} setDraft={setDraft} id={id} />
      <AskContext markdown={props.ask.context} />
      <AskNotes notes={props.ask.notes} />
      <AskFoot task={props.task}>
        <button class="btn btn-primary" type="submit" disabled={!ready()} title="Antwort als Kommentar, Aufgabe zurück auf „In Arbeit“ (⌘/Strg+Enter)">
          Antworten
        </button>
      </AskFoot>
    </form>
  );
}
