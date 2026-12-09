import { createMemo, createSignal, createUniqueId, For, onCleanup, onMount, Show, untrack } from "solid-js";
import { captureContext } from "../capture/context";
import { haptic } from "../platform/haptics";
import { parseCapture, slugify } from "../capture/parse";
import { IMAGE_ALT, imageMarkdown, imagesFrom } from "../files";
import { formatDue, localDate, parseDue } from "../sync/dates";
import { isCrowded } from "../sync/dayload";
import { isDevLocation } from "../sync/derived";
import { CAPTURE_SHORTHAND, COMMITMENT_QUESTION, crowdedPickHint, describeRecurrence, FOR_WHOM_HINTS, FOR_WHOM_LABELS, locationLabel, waitingLabel, WEIGHT_HINTS, WEIGHT_LABELS } from "../labels";
import { createTask, selfCommitted, shorten } from "../state/actions";
import { uploadImage } from "../state/images";
import { route } from "../state/router";
import { dueCountOn } from "../state/selectors";
import { areaList, data, now, projectList } from "../state/store";
import { askToast, captureHelpShown, setCaptureOpen, toast, toggleCaptureHelp } from "../state/ui";
import { Icon } from "./Icon";
import { Modal } from "./Modal";

/** The shorthand examples (labels: CAPTURE_SHORTHAND), static: nothing here runs per keystroke. */
export function ShorthandList(props: { id?: string; class?: string; hidden?: boolean }) {
  return (
    <dl id={props.id} class={`shorthand ${props.class ?? ""}`} hidden={props.hidden}>
      <For each={CAPTURE_SHORTHAND}>
        {(item) => (
          <>
            <dt>
              <For each={item.examples}>{(example) => <code>{example}</code>}</For>
            </dt>
            <dd>{item.meaning}</dd>
          </>
        )}
      </For>
    </dl>
  );
}

/** A pasted image in quick capture: preview right away, `url` once stored. */
interface CaptureImage {
  key: string;
  preview: string;
  url: string | null;
}

export function QuickCapture() {
  const [text, setText] = createSignal("");
  const helpId = createUniqueId();
  // Preselected from the view the capture was opened in; a #tag overrides it.
  const [preset, setPreset] = createSignal(
    untrack(() =>
      captureContext(route(), {
        hasArea: (id) => !!data.areas[id] && !data.areas[id]!.deleted,
        hasProject: (id) => !!data.projects[id] && !data.projects[id]!.deleted,
      }),
    ),
  );
  let input: HTMLInputElement | undefined;
  // Pasted screenshots: uploaded right away, written into the description on save.
  const [images, setImages] = createSignal<CaptureImage[]>([]);
  const uploading = () => images().some((i) => !i.url);
  const ready = () => (!!text().trim() || images().some((i) => i.url)) && !uploading();

  function pasteImages(e: ClipboardEvent): void {
    const files = imagesFrom(e.clipboardData);
    if (files.length === 0) return;
    e.preventDefault();
    for (const file of files) {
      const key = createUniqueId();
      const preview = URL.createObjectURL(file);
      setImages((list) => [...list, { key, preview, url: null }]);
      uploadImage(file).then(
        (url) => setImages((list) => list.map((i) => (i.key === key ? { ...i, url } : i))),
        () => removeImage(key),
      );
    }
  }

  function removeImage(key: string): void {
    const image = images().find((i) => i.key === key);
    if (image) URL.revokeObjectURL(image.preview);
    setImages((list) => list.filter((i) => i.key !== key));
    input?.focus();
  }
  onCleanup(() => images().forEach((i) => URL.revokeObjectURL(i.preview)));

  const structure = createMemo(() => ({
    areas: areaList().filter((a) => a.state === "active"),
    projects: projectList().filter((p) => p.status !== "completed"),
  }));
  // × on the rhythm chip keeps its words in the title until the field is emptied.
  const [rhythmDismissed, setRhythmDismissed] = createSignal(false);
  const parsed = createMemo(() => parseCapture(text(), new Date(now()), structure(), { recurrence: !rhythmDismissed() }));
  const target = () => parsed().location ?? preset() ?? { kind: "inbox" as const };
  const fromPreset = () => !parsed().location && preset() !== null;

  // Tagesvorschau (contract 5.1): the picked day is crowded already (outside dev projects).
  const dueCrowd = createMemo(() => {
    const info = parseDue(parsed().due);
    if (!info || info.date < localDate(new Date(now())) || isDevLocation(target(), (pid) => data.projects[pid])) return 0;
    const others = dueCountOn(info.date);
    return isCrowded(others + 1) ? others : 0;
  });

  function dismissRhythm() {
    setRhythmDismissed(true);
    input?.focus();
  }

  function clearPreset() {
    setPreset(null);
    input?.focus();
  }

  const suggestions = createMemo(() => {
    const m = /(?:^|\s)#([^\s#]*)$/.exec(text());
    if (!m) return [];
    const prefix = slugify(m[1] ?? "");
    const items = [
      ...structure().projects.map((p) => ({ slug: slugify(p.name), label: locationLabel({ kind: "project", id: p.id }), kind: "Projekt" })),
      ...structure().areas.map((a) => ({ slug: slugify(a.name), label: a.name, kind: "Bereich" })),
    ];
    return items.filter((i) => i.slug.startsWith(prefix) && i.slug !== prefix).slice(0, 5);
  });

  onMount(() => input?.focus());

  function complete(slug: string) {
    setText((t) => t.replace(/#([^\s#]*)$/, `#${slug} `));
    input?.focus();
  }

  function submit() {
    if (!ready()) return;
    const urls = images().flatMap((i) => (i.url ? [i.url] : []));
    const result = parsed();
    const location = target();
    // A screenshot alone is enough to capture; the title says what it is.
    const title = result.title.trim() || (urls.length > 1 ? "Screenshots" : IMAGE_ALT);
    const description = urls.map((url) => imageMarkdown(url)).join("\n\n") || undefined;
    // Quick capture only creates root tasks, so a rhythm is always allowed (contract 2.5).
    const id = createTask({ title, description, location, due: result.due, remind_at: result.remind_at, recurrence: result.recurrence, weight: result.weight, for_whom: result.for_whom, waiting_on: result.waiting_on });
    if (!id) return;
    haptic("success");
    // "Zugesagt oder selbst verpflichtet?" (contract 5.1), outside dev projects like the chips.
    // A task that already waits on someone is handed back and no open commitment: no question.
    if (result.for_whom === "andere" && !result.waiting_on && !isDevLocation(location, (pid) => data.projects[pid])) {
      // Asked after saving, not in the preview: Enter stays one keystroke, and the answer
      // belongs to the task that now exists. Ignoring it changes nothing.
      askToast(`Erfasst in ${locationLabel(location)}. ${COMMITMENT_QUESTION}`, [
        { label: "Zugesagt", run: () => {} },
        {
          label: "Selbst verpflichtet",
          run: () => {
            if (selfCommitted(id)) toast(`„${shorten(title)}“ ist für dich. ${FOR_WHOM_HINTS.mich}.`);
          },
        },
      ]);
    } else if (result.waiting_on) toast(`Erfasst in ${locationLabel(location)}, ${waitingLabel(result.waiting_on)}.`);
    else toast(`Erfasst in ${locationLabel(location)}.`);
    setText("");
    setCaptureOpen(false);
  }

  return (
    <Modal label="Schnellerfassung" onClose={() => setCaptureOpen(false)} class="capture">
      <form
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <div class="capture-row">
        <Icon name="plus" size={20} />
        <input
          ref={input}
          class="capture-input"
          name="capture"
          placeholder="Neue Aufgabe … z. B. „Zahnarzt anrufen morgen 9:00 #gesundheit“ (Screenshots mit ⌘/Strg+V)"
          autocomplete="off"
          autocorrect="off"
          spellcheck={false}
          value={text()}
          onInput={(e) => {
            setText(e.currentTarget.value);
            if (!e.currentTarget.value.trim()) setRhythmDismissed(false);
          }}
          onPaste={pasteImages}
          onKeyDown={(e) => {
            if (e.key === "Tab" && suggestions().length > 0) {
              e.preventDefault();
              complete(suggestions()[0]!.slug);
            } else if (e.key === "Backspace" && text() === "" && preset()) {
              e.preventDefault();
              clearPreset();
            }
          }}
          aria-label="Titel der neuen Aufgabe"
        />
        <button
          type="button"
          class="btn btn-ghost capture-help-toggle"
          aria-expanded={captureHelpShown()}
          aria-controls={helpId}
          aria-label="Beispiele für die Kurzschreibweise"
          title="Kurzschreibweise: Beispiele"
          onClick={() => {
            toggleCaptureHelp();
            input?.focus();
          }}
        >
          ?
        </button>
        </div>
        <div class="capture-preview" aria-live="polite">
          <Show when={text().trim()} fallback={<span class="muted">Landet in</span>}>
            <span class="capture-title">{parsed().title}</span>
          </Show>
          <span class="chip capture-location" classList={{ "chip-accent": fromPreset() }}>
            <Icon name={target().kind === "inbox" ? "inbox" : "folder"} size={12} />
            {locationLabel(target())}
            <Show when={fromPreset()}>
              <button type="button" class="chip-clear" title="Vorauswahl entfernen (Rücktaste im leeren Feld)" aria-label="Vorauswahl entfernen, in die Inbox" onClick={clearPreset}>
                <Icon name="x" size={10} />
              </button>
            </Show>
          </span>
          <Show when={text().trim()} fallback={<span class="muted"><kbd>#</kbd> ordnet zu, „morgen 9:00“ setzt Fälligkeit, „jeden Freitag“ einen Rhythmus, <kbd>!glut</kbd> das Gewicht, <kbd>@andere</kbd> für wen, <kbd>wartet:Anna</kbd> auf wen es wartet. <kbd>Enter</kbd> speichert.</span>}>
            <Show when={parsed().due}>
              <span class="chip chip-accent">
                <Icon name="calendar" size={12} />
                Fällig {formatDue(parsed().due, new Date(now()))}
              </span>
              <Show when={dueCrowd() > 0}>
                <span class="chip chip-warning capture-crowded" title={crowdedPickHint(dueCrowd())}>
                  dort schon {dueCrowd()} fällig
                </span>
              </Show>
            </Show>
            <Show when={parsed().weight}>
              {(w) => (
                <span class={`chip chip-weight chip-weight-${w()}`} title={WEIGHT_HINTS[w()]}>
                  <span class="weight-dot" aria-hidden="true" />
                  {WEIGHT_LABELS[w()]}
                </span>
              )}
            </Show>
            <Show when={parsed().for_whom}>
              {(f) => (
                <span class={`chip chip-for chip-for-${f()}`} title={FOR_WHOM_HINTS[f()]}>
                  {FOR_WHOM_LABELS[f()]}
                </span>
              )}
            </Show>
            <Show when={parsed().waiting_on}>
              {(name) => (
                <span class="chip chip-waiting-on" title={`Die Entscheidung liegt bei ${name()}; die Aufgabe startet blockiert`}>
                  <Icon name="user" size={12} />
                  {waitingLabel(name())}
                </span>
              )}
            </Show>
            <Show when={parsed().recurrence}>
              {(r) => (
                <span class="chip chip-accent capture-recurrence">
                  <Icon name="repeat" size={12} />
                  {describeRecurrence(r(), parsed().due)}
                  <button type="button" class="chip-clear" title="Rhythmus entfernen (Wörter bleiben im Titel)" aria-label="Rhythmus entfernen" onClick={dismissRhythm}>
                    <Icon name="x" size={10} />
                  </button>
                </span>
              )}
            </Show>
            <Show when={parsed().remind_at}>
              <span class="chip">
                <Icon name="bell" size={12} />
                Erinnerung
              </span>
            </Show>
            <Show when={parsed().unknownTags.length > 0}>
              <span class="chip chip-danger" title="Kein Bereich oder Projekt gefunden">
                {parsed().unknownTags.join(" ")} unbekannt
              </span>
            </Show>
          </Show>
        </div>
        <Show when={images().length > 0}>
          <ul class="capture-images" aria-label="Eingefügte Bilder">
            <For each={images()}>
              {(image) => (
                <li classList={{ uploading: !image.url }}>
                  <img src={image.preview} alt={IMAGE_ALT} />
                  <Show when={!image.url}>
                    <span class="capture-image-status">lädt …</span>
                  </Show>
                  <button type="button" class="chip-clear" title="Bild entfernen" aria-label="Bild entfernen" onClick={() => removeImage(image.key)}>
                    <Icon name="x" size={10} />
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Show>
        <ShorthandList id={helpId} class="capture-help" hidden={!captureHelpShown()} />
        <Show when={suggestions().length > 0}>
          <ul class="suggestions">
            <For each={suggestions()}>
              {(s) => (
                <li>
                  <button type="button" class="btn btn-ghost btn-small" onClick={() => complete(s.slug)}>
                    #{s.slug} <span class="muted">· {s.kind} {s.label}</span>
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Show>
        <div class="modal-actions">
          <button type="button" class="btn btn-ghost" onClick={() => setCaptureOpen(false)}>
            Abbrechen
          </button>
          <button type="submit" class="btn btn-primary" disabled={!ready()}>
            Erfassen <kbd aria-hidden="true">↵</kbd>
          </button>
        </div>
      </form>
    </Modal>
  );
}
