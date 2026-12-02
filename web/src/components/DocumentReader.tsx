// The draft of an approval, read inside Zunder: rendered like a description, in a dialog
// (full screen on the phone), with its own link when the agent gave one.

import { Show } from "solid-js";
import type { AskDocument } from "../sync/ask";
import { Icon } from "./Icon";
import { MarkdownField } from "./MarkdownField";
import { Modal } from "./Modal";
import { safeHref } from "./TaskLinks";

export function DocumentReader(props: { document: AskDocument; onClose: () => void }) {
  const href = () => (props.document.url ? safeHref(props.document.url) : undefined);
  return (
    <Modal label={props.document.title} onClose={props.onClose} class="doc-reader">
      <header class="doc-reader-head">
        <div class="doc-reader-titles">
          <span class="doc-reader-eyebrow">Entwurf</span>
          <h2>{props.document.title}</h2>
        </div>
        <Show when={href()}>
          {(url) => (
            <a class="btn btn-small btn-ghost doc-reader-link" href={url()} target="_blank" rel="noopener noreferrer" title="Entwurf in neuem Tab öffnen">
              öffnen ↗
            </a>
          )}
        </Show>
        <button type="button" class="btn btn-ghost btn-icon" aria-label="Schließen" title="Schließen (Esc)" onClick={() => props.onClose()}>
          <Icon name="x" size={18} />
        </button>
      </header>
      <div class="doc-reader-body">
        <Show when={props.document.markdown} fallback={<p class="muted">Den Entwurf gibt es nur als Link.</p>}>
          {(md) => <MarkdownField readonly class="doc-reader-text" label={props.document.title} value={md()} />}
        </Show>
      </div>
    </Modal>
  );
}
