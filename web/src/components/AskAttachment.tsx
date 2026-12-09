// Attachments of a Rückfrage: screenshots and clickable mockups an agent shows with a
// question or a single option. The server keeps them only until the question is answered,
// so a missing one is normal afterwards. Mockups run in a sandboxed frame (own opaque
// origin, no network); in the app its strict CSP also keeps their scripts off, so only
// HTML/CSS interactions (details, :target, :checked) work there.

import { createResource, createSignal, For, Match, Show, Switch } from "solid-js";
import { api } from "../state/store";
import { Icon } from "./Icon";
import { Modal } from "./Modal";

/** No network and no access to Zunder for a mockup, also inside the srcdoc frame. */
const MOCKUP_CSP =
  "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:";

/** The mockup's HTML with our CSP as the first thing in its head (after the doctype, so it stays in standards mode). */
export function sandboxedMockup(html: string): string {
  const meta = `<meta http-equiv="Content-Security-Policy" content="${MOCKUP_CSP}">`;
  const doctype = /^\s*<!doctype[^>]*>/i.exec(html);
  return doctype ? doctype[0] + meta + html.slice(doctype[0].length) : meta + html;
}

type Loaded = { kind: "image"; url: string } | { kind: "mockup"; html: string };

/**
 * One request per attachment, shared by the thumbnail and the large view; failures are not
 * kept. Object URLs live as long as the page: a handful per question.
 */
const loading = new Map<string, Promise<Loaded>>();

function load(id: string): Promise<Loaded> {
  let p = loading.get(id);
  if (!p) {
    p = api()
      .askAttachment(id)
      .then(async (blob): Promise<Loaded> => {
        if (blob.type.startsWith("image/")) return { kind: "image", url: URL.createObjectURL(blob) };
        return { kind: "mockup", html: await blob.text() };
      });
    p.catch(() => loading.delete(id));
    loading.set(id, p);
  }
  return p;
}

/** Why an attachment is missing, short. Browser: HttpError/NetworkError; app: code `network`/`not_found`. */
export function unavailable(err: unknown): string {
  const e = (err ?? {}) as { name?: string; status?: number; code?: string };
  if (e.name === "NetworkError" || e.code === "network") return "Anhang nicht geladen: Server nicht erreichbar.";
  if (e.status === 404 || e.code === "not_found") return "Anhang nicht mehr verfügbar.";
  return "Anhang ließ sich nicht laden.";
}

function MockupFrame(props: { html: string; title: string; class?: string }) {
  return <iframe class={props.class ?? "ask-att-frame"} title={props.title} sandbox="allow-scripts allow-forms" srcdoc={sandboxedMockup(props.html)} />;
}

/** The large view: the picture fitted to the screen, the mockup at a usable size. */
function AttachmentViewer(props: { loaded: Loaded; label: string; onClose: () => void }) {
  return (
    <Modal label={props.label} onClose={props.onClose} class="ask-att-viewer">
      <header class="ask-att-viewer-head">
        <span class="ask-att-viewer-title">{props.label}</span>
        <button type="button" class="btn btn-ghost btn-icon" aria-label="Schließen" title="Schließen (Esc)" onClick={() => props.onClose()}>
          <Icon name="x" size={18} />
        </button>
      </header>
      <div class="ask-att-viewer-body">
        <Switch>
          <Match when={props.loaded.kind === "image" && props.loaded}>{(l) => <img src={(l() as { url: string }).url} alt={props.label} />}</Match>
          <Match when={props.loaded.kind === "mockup" && props.loaded}>
            {(l) => <MockupFrame html={(l() as { html: string }).html} title={props.label} class="ask-att-frame ask-att-frame-large" />}
          </Match>
        </Switch>
      </div>
    </Modal>
  );
}

/**
 * One attachment. `question`: shown in full width (a mockup can be used right there);
 * `option`: a small preview inside the option row that opens the large view.
 */
export function AskAttachment(props: { id: string; label: string; variant: "question" | "option" }) {
  const [loaded] = createResource(() => props.id, load);
  const [open, setOpen] = createSignal(false);
  const kindLabel = () => (loaded()?.kind === "mockup" ? "Mockup" : "Screenshot");
  const name = () => `${kindLabel()}: ${props.label}`;
  return (
    <div class={`ask-att ask-att-${props.variant}`}>
      <Switch>
        <Match when={loaded.error}>
          <p class="ask-att-missing">{unavailable(loaded.error)}</p>
        </Match>
        <Match when={loaded.loading}>
          <div class="ask-att-loading" aria-label="Anhang lädt" />
        </Match>
        <Match when={loaded()}>
          {(l) => (
            <>
              <Show
                when={props.variant === "question" && l().kind === "mockup"}
                fallback={
                  <button
                    type="button"
                    class="ask-att-open"
                    aria-label={`${name()} vergrößern`}
                    title="Vergrößern"
                    onClick={(e) => {
                      // Inside an option row: open, do not pick.
                      e.preventDefault();
                      e.stopPropagation();
                      setOpen(true);
                    }}
                  >
                    <Show when={l().kind === "image" && l()} fallback={<MockupFrame html={(l() as { html: string }).html} title={name()} class="ask-att-frame ask-att-thumb-frame" />}>
                      {(img) => <img src={(img() as { url: string }).url} alt={name()} loading="lazy" />}
                    </Show>
                  </button>
                }
              >
                <MockupFrame html={(l() as { html: string }).html} title={name()} />
              </Show>
              <span class="ask-att-meta">
                <span class="ask-att-kind">{kindLabel()}</span>
                <button
                  type="button"
                  class="link-button ask-att-expand"
                  onClick={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setOpen(true);
                  }}
                >
                  <Icon name="expand" size={13} /> Groß ansehen
                </button>
              </span>
              <Show when={open()}>
                <AttachmentViewer loaded={l()} label={name()} onClose={() => setOpen(false)} />
              </Show>
            </>
          )}
        </Match>
      </Switch>
    </div>
  );
}

/** The attachments of a question, in a row that wraps. */
export function QuestionAttachments(props: { ids: string[]; question: string }) {
  return (
    <Show when={props.ids.length > 0}>
      <div class="ask-atts">
        <For each={props.ids}>
          {(id, i) => <AskAttachment id={id} variant="question" label={props.ids.length > 1 ? `${props.question} (${i() + 1}/${props.ids.length})` : props.question} />}
        </For>
      </div>
    </Show>
  );
}
