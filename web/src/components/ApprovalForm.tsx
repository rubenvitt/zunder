// An approval (`kind: "approval"`): read the draft inside Zunder, nod off each decision of the
// agent ("passt", or "ändern" with a note), then exactly one of „Freigeben“ or „Änderungen
// anfordern“. The one that fits the draft so far is the primary button. Either one hands the task
// back and closes its detail: the owner is done with it and returns to the list.

import { createSignal, Index, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { detailId, setDetailId } from "../state/ui";
import type { Ask } from "../sync/ask";
import { canApprove, canRequestChanges, initialDraft, questionsComplete, type AskDraft } from "../sync/ask-form";
import type { Task } from "../sync/types";
import { AskContext, AskFoot, AskNotes, formId, QuestionFields, sendAnswers, submitShortcut } from "./AskForm";
import { DocumentReader } from "./DocumentReader";
import { Icon } from "./Icon";
import { safeHref } from "./TaskLinks";

/** The draft: a card that opens the reader, and its own link when it has one. */
function DocumentCard(props: { ask: Ask }) {
  const [reading, setReading] = createSignal(false);
  const doc = () => props.ask.document!;
  const href = () => (doc().url ? safeHref(doc().url!) : undefined);
  return (
    <div class="ask-doc">
      <Show
        when={doc().markdown}
        fallback={
          <div class="ask-doc-main">
            <span class="ask-doc-icon" aria-hidden="true">
              <Icon name="document" size={18} />
            </span>
            <span class="ask-doc-titles">
              <span class="ask-doc-eyebrow">Entwurf</span>
              <span class="ask-doc-title">{doc().title}</span>
            </span>
          </div>
        }
      >
        <button type="button" class="ask-doc-main ask-doc-open" onClick={() => setReading(true)}>
          <span class="ask-doc-icon" aria-hidden="true">
            <Icon name="document" size={18} />
          </span>
          <span class="ask-doc-titles">
            <span class="ask-doc-eyebrow">Entwurf lesen</span>
            <span class="ask-doc-title">{doc().title}</span>
          </span>
          <Icon name="right" size={16} />
        </button>
      </Show>
      <Show when={href()}>
        {(url) => (
          <a class="ask-doc-link" href={url()} target="_blank" rel="noopener noreferrer" title="Entwurf in neuem Tab öffnen">
            öffnen ↗
          </a>
        )}
      </Show>
      <Show when={reading()}>
        <DocumentReader document={doc()} onClose={() => setReading(false)} />
      </Show>
    </div>
  );
}

export function ApprovalForm(props: { task: Task; commentId: string; ask: Ask }) {
  const [draft, setDraft] = createStore<AskDraft>(initialDraft(props.ask));
  const [noteOpen, setNoteOpen] = createSignal(false);
  const [sending, setSending] = createSignal(false);
  const id = formId();
  let noteInput: HTMLTextAreaElement | undefined;
  const rejected = () => draft.decisions.some((d) => !d.ok);
  // Changes are what the owner is after once a decision says "ändern" or the note is open.
  const wantsChanges = () => rejected() || noteOpen();
  const approvable = () => canApprove(props.ask, draft) && !sending();
  // Without a decision to change, the button first opens the note (then needs it).
  const changeable = () => !sending() && (canRequestChanges(props.ask, draft) || (!wantsChanges() && questionsComplete(props.ask, draft)));
  const send = (verdict: "approved" | "changes") => {
    setSending(true);
    if (!sendAnswers(props.task, props.commentId, props.ask, draft, verdict)) setSending(false);
    else if (detailId() === props.task.id) setDetailId(null);
  };
  const approve = () => {
    if (approvable()) send("approved");
  };
  const requestChanges = () => {
    if (!changeable()) return;
    if (canRequestChanges(props.ask, draft)) send("changes");
    else {
      setNoteOpen(true);
      queueMicrotask(() => noteInput?.focus());
    }
  };
  const primary = () => (wantsChanges() ? requestChanges() : approve());
  return (
    <form
      class="ask-structured"
      onSubmit={(e) => {
        e.preventDefault();
        primary();
      }}
      onKeyDown={submitShortcut(primary)}
    >
      <DocumentCard ask={props.ask} />
      <Show when={props.ask.decisions.length > 0}>
        <section class="ask-decisions" aria-labelledby={`${id}-decisions`}>
          <h4 id={`${id}-decisions`} class="ask-section-title">
            Entscheidungen des Agenten
          </h4>
          <Index each={props.ask.decisions}>
            {(d, i) => {
              const state = () => draft.decisions[i]!;
              const set = (ok: boolean) => setDraft("decisions", i, "ok", ok);
              return (
                <div class="ask-decision" classList={{ changing: !state().ok }} role="group" aria-labelledby={`${id}-d${i}`}>
                  <span class="ask-decision-text" id={`${id}-d${i}`}>
                    {d().text}
                  </span>
                  <span class="ask-seg">
                    <label class="ask-seg-item ok" classList={{ checked: state().ok }}>
                      <input class="sr-only" type="radio" name={`${id}-d${i}`} checked={state().ok} onChange={() => set(true)} />
                      <Icon name="check" size={14} />
                      passt
                    </label>
                    <label class="ask-seg-item change" classList={{ checked: !state().ok }}>
                      <input class="sr-only" type="radio" name={`${id}-d${i}`} checked={!state().ok} onChange={() => set(false)} />
                      <Icon name="pencil" size={14} />
                      ändern
                    </label>
                  </span>
                  <Show when={!state().ok}>
                    <textarea
                      ref={(el) => queueMicrotask(() => el.focus())}
                      class="field ask-decision-note"
                      rows={2}
                      maxLength={2000}
                      required
                      aria-label="Was soll anders sein?"
                      placeholder="Was soll anders sein? …"
                      value={state().note}
                      onInput={(e) => setDraft("decisions", i, "note", e.currentTarget.value)}
                    />
                  </Show>
                </div>
              );
            }}
          </Index>
        </section>
      </Show>
      <QuestionFields ask={props.ask} draft={draft} setDraft={setDraft} id={id} />
      <AskNotes notes={props.ask.notes} />
      <AskContext markdown={props.ask.context} />
      <Show when={noteOpen() || draft.note}>
        <textarea
          ref={noteInput}
          class="field ask-note-input"
          rows={2}
          maxLength={2000}
          aria-label="Anmerkung"
          placeholder="Anmerkung … was insgesamt anders sein soll"
          value={draft.note}
          onInput={(e) => setDraft("note", e.currentTarget.value)}
        />
      </Show>
      <AskFoot task={props.task}>
        <button
          class="btn"
          classList={{ "btn-primary": !wantsChanges() }}
          type="button"
          disabled={!approvable()}
          title={rejected() ? "Erst wenn alle Entscheidungen passen" : "Entwurf freigeben, Aufgabe zurück auf „In Arbeit“"}
          onClick={approve}
        >
          <Icon name="check" size={15} />
          Freigeben
        </button>
        <button
          class="btn"
          classList={{ "btn-primary": wantsChanges() }}
          type="button"
          disabled={!changeable()}
          title="Änderungen anfordern, Aufgabe zurück auf „In Arbeit“"
          onClick={requestChanges}
        >
          Änderungen anfordern
        </button>
      </AskFoot>
    </form>
  );
}
