// "Wartet auf dich": a slim strip above the board while agents wait on the owner's answer. One
// line per question (summary, age, the agent's chat one click away); the detail answers it.
// Nothing renders while nobody waits.

import { createSignal, createUniqueId, For, Show } from "solid-js";
import { ASK_BAR_FOLD, askAge, askHeadline, pendingQuestion } from "../sync/feedback";
import type { Task } from "../sync/types";
import { hlcLabel } from "../labels";
import { commentsOf, data, now, taskIndex } from "../state/store";
import { shorten } from "../state/actions";
import { openTask } from "../state/ui";
import { chatHref } from "./Feedback";
import { Icon } from "./Icon";
import { RefButton } from "./TaskBits";

export function AskBar(props: { tasks: Task[]; showProject?: boolean }) {
  const [expanded, setExpanded] = createSignal(false);
  const listId = createUniqueId();
  const folds = () => props.tasks.length > ASK_BAR_FOLD;
  const shown = () => (folds() && !expanded() ? props.tasks.slice(0, ASK_BAR_FOLD) : props.tasks);
  return (
    <Show when={props.tasks.length > 0}>
      <section class="ask-bar" aria-label="Wartet auf dich">
        <h2 class="ask-bar-head">
          <Icon name="comment" size={14} />
          <span>
            Wartet auf dich · <span class="ask-bar-count">{props.tasks.length}</span>
          </span>
        </h2>
        <Show when={folds()}>
          <button type="button" class="btn btn-ghost btn-small ask-bar-more" aria-expanded={expanded()} aria-controls={listId} onClick={() => setExpanded(!expanded())}>
            {expanded() ? "Weniger" : `${props.tasks.length - ASK_BAR_FOLD} weitere`}
          </button>
        </Show>
        <ul class="ask-bar-list" id={listId}>
          <For each={shown()}>{(task) => <AskEntry task={task} showProject={props.showProject} />}</For>
        </ul>
      </section>
    </Show>
  );
}

function AskEntry(props: { task: Task; showProject?: boolean }) {
  const comments = () => commentsOf(props.task.id);
  const answered = () => !!pendingQuestion(comments())?.answered;
  const project = () => {
    const loc = taskIndex().location(props.task);
    return loc.kind === "project" ? data.projects[loc.id] : undefined;
  };
  return (
    // The row opens the detail anywhere; the button inside carries it for keyboard and screen readers.
    <li class="ask-entry" classList={{ answered: answered() }} data-task-id={props.task.id} onClick={() => openTask(props.task.id)}>
      <RefButton task={props.task} />
      <button type="button" class="ask-entry-open" title={`„${props.task.title}“ öffnen`}>
        <span class="ask-entry-text">{askHeadline(props.task, comments())}</span>
        <span class="ask-entry-meta">
          <Show when={answered()}>
            <span class="ask-entry-state">beantwortet</span>
          </Show>
          <Show when={props.showProject && project()}>{(p) => <span class="ask-entry-project">{p().name}</span>}</Show>
          <span class="ask-entry-age" title={hlcLabel(props.task.status_hlc)}>
            {askAge(props.task.status_hlc, now())}
          </span>
        </span>
      </button>
      <span class="ask-entry-chat">
        <Show when={chatHref(props.task)}>
          {(href) => (
            <a class="btn btn-small ask-chat" href={href()} target="_blank" rel="noopener noreferrer" aria-label={`Chat zu „${shorten(props.task.title)}“ öffnen`} title="Chat des Agenten in neuem Tab öffnen" onClick={(e) => e.stopPropagation()}>
              <span class="ask-chat-text" aria-hidden="true">
                Chat ↗
              </span>
              <span class="ask-chat-icon" aria-hidden="true">
                <Icon name="external" size={14} />
              </span>
            </a>
          )}
        </Show>
      </span>
    </li>
  );
}
