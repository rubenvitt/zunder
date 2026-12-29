// Server settings (browser session only): the Timing bridge for flames and the
// GitHub token for PR status (stored settings override the server's environment
// variables field by field), the calendar feed of flames and timed tasks, Jev for task proposals, plus the
// link to the agent log.

import { createEffect, createMemo, createResource, createSignal, For, Show } from "solid-js";
import { Icon } from "../components/Icon";
import { isTauri } from "../platform/runtime";
import { formatInstant } from "../sync/dates";
import type { KiSettings, KiSettingsUpdate, CalendarSettings, GithubSettings, CreatedCalendarFeed, JevEval, JevEvalAnswer, JevEvalRow, JevSettings, JevSettingsUpdate, SettingSource, SuggestionTally, TimingProject, TimingSettings, TimingSettingsUpdate } from "../sync/types";
import { setJevConfigured } from "../state/jev";
import { api, areaList, now } from "../state/store";
import { copyText, toast } from "../state/ui";
import { PLAIN_INPUT } from "../components/inputs";

export function SettingsView() {
  return isTauri() ? <SettingsInApp /> : <ServerSettings />;
}

/** Tauri app: server settings need a browser session on the server. */
function SettingsInApp() {
  return (
    <div class="view view-settings">
      <header class="view-head">
        <h1>Einstellungen</h1>
      </header>
      <p class="view-lead">Die Einstellungen des Servers (z. B. Timing) änderst du in der Web-Oberfläche deines Zunder-Servers; dafür ist die Anmeldung im Browser nötig.</p>
      <a class="btn" href="#/verbindung">
        Zur Verbindung
      </a>
    </div>
  );
}

/** The sections of the page by their `aria-label`: jump marks at the top. */
const SECTIONS = ["Timing", "GitHub", "Vorschläge", "Kalender", "KI-Protokoll"];

function ServerSettings() {
  return (
    <div class="view view-settings">
      <header class="view-head">
        <h1>Einstellungen</h1>
      </header>
      <p class="view-lead">Einstellungen dieses Zunder-Servers. Sie gelten sofort und haben Vorrang vor den Umgebungsvariablen des Servers.</p>
      <nav class="settings-nav" aria-label="Abschnitte">
        <For each={SECTIONS}>
          {(name) => (
            <button
              type="button"
              class="chip chip-button"
              onClick={() => document.querySelector(`.settings-section[aria-label="${name}"]`)?.scrollIntoView({ behavior: "smooth", block: "start" })}
            >
              {name}
            </button>
          )}
        </For>
      </nav>
      <TimingSection />
      <GithubSection />
      <ProposalsSection />
      <CalendarSection />
      <section class="group settings-section" aria-label="KI-Protokoll">
        <h2>KI-Protokoll</h2>
        <p class="muted">Was Agenten über MCP (z. B. Claude) in Zunder geändert haben: angelegte, geänderte und gelöschte Aufgaben, Projekte, Bereiche und Kommentare.</p>
        <a class="btn" href="#/ki-protokoll">
          <Icon name="history" size={14} /> Protokoll öffnen
        </a>
      </section>
    </div>
  );
}

function sourceText(source: SettingSource | null, variable: string): string {
  if (source === "settings") return "aus den Einstellungen";
  if (source === "env") return `aus ${variable}`;
  return "";
}

type ProjectList = { projects: TimingProject[] } | { error: string };

/** "Arbeit › Zunder": the project with its parents. */
function projectLabel(p: TimingProject): string {
  return (p.title_chain.length ? p.title_chain : [p.title]).join(" › ");
}

function TimingSection() {
  const [settings, { mutate }] = createResource(async (): Promise<TimingSettings | null> => {
    try {
      return await api().timingSettings();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Timing-Einstellungen konnten nicht geladen werden.", "error");
      return null;
    }
  });
  // Timing's projects for the picker; loaded again when the token in effect changes.
  const [projectList] = createResource(
    () => {
      const s = settings();
      return s?.configured ? `${s.token_source}:${s.token_hint}` : false;
    },
    async (): Promise<ProjectList> => {
      try {
        const projects = await api().timingProjects();
        return { projects: [...projects].sort((a, b) => projectLabel(a).localeCompare(projectLabel(b), "de")) };
      } catch (err) {
        return { error: err instanceof Error ? err.message : "Timing-Projekte konnten nicht geladen werden." };
      }
    },
  );
  const projects = () => {
    const list = projectList();
    return list && "projects" in list ? list.projects : [];
  };
  const projectsError = () => {
    const list = projectList();
    return list && "error" in list ? list.error : null;
  };
  /** Title chain for a self link of a known project, otherwise the value itself. */
  const describe = (value: string) => {
    const p = projects().find((p) => p.self === value);
    return p ? projectLabel(p) : value;
  };
  const [token, setToken] = createSignal("");
  // null: the project field is untouched and shows the project in effect.
  const [project, setProject] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);

  const projectValue = () => project() ?? settings()?.project ?? "";
  const update = (): TimingSettingsUpdate => {
    const next: TimingSettingsUpdate = {};
    if (token().trim()) next.token = token().trim();
    const p = project();
    if (p !== null && p.trim() !== (settings()?.project ?? "")) next.project = p.trim();
    return next;
  };
  const dirty = () => Object.keys(update()).length > 0;

  function loaded(next: TimingSettings) {
    mutate(next);
    setToken("");
    setProject(null);
  }

  async function save(e: Event) {
    e.preventDefault();
    if (!dirty() || busy()) return;
    setBusy(true);
    try {
      loaded(await api().updateTimingSettings(update()));
      toast("Timing-Einstellungen gespeichert.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Speichern fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  async function check() {
    setBusy(true);
    try {
      const result = await api().checkTiming();
      if (result.ok) toast("Timing ist erreichbar und akzeptiert den Token.");
      else toast(result.error ?? "Timing lehnt die Verbindung ab.", "error");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Prüfen fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  async function reset() {
    const s = settings();
    if (!s) return;
    const after = s.env_token ? "Danach gelten wieder die Umgebungsvariablen des Servers." : "Danach ist Timing aus.";
    if (!confirm(`Gespeicherte Timing-Einstellungen entfernen? ${after}`)) return;
    setBusy(true);
    try {
      loaded(await api().resetTimingSettings());
      toast("Timing-Einstellungen zurückgesetzt.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Zurücksetzen fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <section class="group settings-section" aria-label="Timing">
      <h2>Timing</h2>
      <p class="muted">
        Flammen starten und stoppen einen Timer in Timing. Ohne Token speichern sie nur Start- und Endzeit. Den API-Token erstellst du in der Timing-Web-App.
      </p>
      <Show when={settings() !== null} fallback={<p class="muted">Timing-Einstellungen nicht verfügbar.</p>}>
        <Show when={settings()} fallback={<p class="muted">Lädt …</p>}>
          {(s) => (
            <>
              <p class="notice" classList={{ "notice-success": s().configured }} data-testid="timing-status">
                <Show when={s().configured} fallback="Nicht eingerichtet: Flammen nutzen Timing nicht.">
                  Eingerichtet mit Token <code>{s().token_hint}</code> ({sourceText(s().token_source, "ZUNDER_TIMING_TOKEN")})
                  <Show when={s().project} fallback=", ohne Projekt.">
                    {(p) => (
                      <>
                        , Projekt{" "}
                        <Show when={describe(p()) !== p()} fallback={<code>{p()}</code>}>
                          <strong>{describe(p())}</strong>
                        </Show>{" "}
                        ({sourceText(s().project_source, "ZUNDER_TIMING_PROJECT")}).
                      </>
                    )}
                  </Show>
                </Show>
              </p>
              <form class="form settings-form" onSubmit={save}>
                <label>
                  Timing-Token
                  <input
                    class="field"
                    type="password"
                    name="timing-token"
                    autocomplete="off"
                    spellcheck={false}
                    placeholder={s().configured ? `Leer lassen, um den Token ${s().token_hint ?? ""} zu behalten` : "Token aus der Timing-Web-App"}
                    value={token()}
                    onInput={(e) => setToken(e.currentTarget.value)}
                  />
                </label>
                {/* Not a wrapping label: clicks on the list must not reach the field. */}
                <div class="form-field">
                  <label for="timing-project">Timing-Projekt</label>
                  <ProjectCombo id="timing-project" value={projectValue()} projects={projects()} describe={describe} onChange={setProject} />
                  <span class="hint" data-testid="timing-project-hint">
                    <Show
                      when={projects().length > 0}
                      fallback={
                        <>
                          <Show when={projectsError()}>{(e) => <>Projektliste nicht geladen: {e()} </>}</Show>
                          Self-Link (z. B. /projects/1) oder Titel eines Timing-Projekts; leer = ohne Projekt.
                        </>
                      }
                    >
                      Aus der Liste wählen oder Titel eintippen; leer = ohne Projekt.
                      <Show when={projectValue() !== describe(projectValue())}>
                        {" "}
                        Gespeichert wird <code>{projectValue()}</code>.
                      </Show>
                    </Show>
                  </span>
                </div>
                <div class="inline-group">
                  <button class="btn btn-primary" type="submit" disabled={!dirty() || busy()}>
                    Speichern
                  </button>
                  <Show when={s().configured}>
                    <button class="btn" type="button" disabled={busy() || dirty()} onClick={() => void check()}>
                      <Icon name="sync" size={14} /> Verbindung prüfen
                    </button>
                  </Show>
                  <Show when={s().overridden}>
                    <button class="btn btn-ghost" type="button" disabled={busy()} onClick={() => void reset()}>
                      Zurücksetzen
                    </button>
                  </Show>
                </div>
              </form>
            </>
          )}
        </Show>
      </Show>
    </section>
  );
}

function GithubSection() {
  const [settings, { mutate }] = createResource(async (): Promise<GithubSettings | null> => {
    try {
      return await api().githubSettings();
    } catch (err) {
      toast(err instanceof Error ? err.message : "GitHub-Einstellungen konnten nicht geladen werden.", "error");
      return null;
    }
  });
  const [token, setToken] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const dirty = () => token().trim().length > 0;

  function loaded(next: GithubSettings) {
    mutate(next);
    setToken("");
  }

  async function save(e: Event) {
    e.preventDefault();
    if (!dirty() || busy()) return;
    setBusy(true);
    try {
      loaded(await api().updateGithubSettings(token().trim()));
      toast("GitHub-Token gespeichert.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Speichern fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  async function check() {
    setBusy(true);
    try {
      const result = await api().checkGithub();
      if (result.ok) toast(`GitHub akzeptiert den Token (Konto ${result.login ?? "unbekannt"}).`);
      else toast(result.error ?? "GitHub lehnt den Token ab.", "error");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Prüfen fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  async function reset() {
    const s = settings();
    if (!s) return;
    const after = s.env_token ? "Danach gilt wieder ZUNDER_GITHUB_TOKEN des Servers." : "Danach zeigen PR-Links keinen Status mehr.";
    if (!confirm(`Gespeicherten GitHub-Token entfernen? ${after}`)) return;
    setBusy(true);
    try {
      loaded(await api().resetGithubSettings());
      toast("GitHub-Token entfernt.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Zurücksetzen fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <section class="group settings-section" aria-label="GitHub">
      <h2>GitHub</h2>
      <p class="muted">
        Mit einem GitHub-Token zeigen PR-Links an Aufgaben ihren Status: offen, gemergt, Review und CI. Der Token braucht nur Leserechte und verlässt den Server nicht.
      </p>
      <Show when={settings() !== null} fallback={<p class="muted">GitHub-Einstellungen nicht verfügbar.</p>}>
        <Show when={settings()} fallback={<p class="muted">Lädt …</p>}>
          {(s) => (
            <>
              <p class="notice" classList={{ "notice-success": s().configured }} data-testid="github-status">
                <Show when={s().configured} fallback="Nicht eingerichtet: PR-Links zeigen keinen Status.">
                  Eingerichtet mit Token <code>{s().token_hint}</code> ({sourceText(s().token_source, "ZUNDER_GITHUB_TOKEN")}).
                </Show>
              </p>
              <ol class="settings-steps">
                <li>
                  <a class="btn" href={s().create_url} target="_blank" rel="noopener noreferrer" data-testid="github-create-token">
                    <Icon name="external" size={14} /> Token bei GitHub erstellen
                  </a>
                  <span class="hint">
                    Rechte sind vorausgewählt (nur lesen: <em>Pull requests</em>, <em>Commit statuses</em>). Bei <em>Repository access</em> „All repositories“ oder deine Repos wählen.
                  </span>
                </li>
                <li>Token kopieren, unten einfügen und speichern.</li>
              </ol>
              <form class="form settings-form" onSubmit={save}>
                <label>
                  GitHub-Token
                  <input
                    class="field"
                    type="password"
                    name="github-token"
                    autocomplete="off"
                    spellcheck={false}
                    placeholder={s().configured ? `Leer lassen, um den Token ${s().token_hint ?? ""} zu behalten` : "github_pat_…"}
                    value={token()}
                    onInput={(e) => setToken(e.currentTarget.value)}
                  />
                  <span class="hint">
                    Bleibt der CI-Status leer, liest der Fine-grained-Token die Checks nicht. Dann stattdessen einen{" "}
                    <a href={s().create_classic_url} target="_blank" rel="noopener noreferrer">
                      klassischen Token mit <code>repo</code>
                    </a>{" "}
                    erstellen.
                  </span>
                </label>
                <div class="inline-group">
                  <button class="btn btn-primary" type="submit" disabled={!dirty() || busy()}>
                    Speichern
                  </button>
                  <Show when={s().configured}>
                    <button class="btn" type="button" disabled={busy() || dirty()} onClick={() => void check()}>
                      <Icon name="sync" size={14} /> Token prüfen
                    </button>
                  </Show>
                  <Show when={s().overridden}>
                    <button class="btn btn-ghost" type="button" disabled={busy()} onClick={() => void reset()}>
                      Zurücksetzen
                    </button>
                  </Show>
                </div>
              </form>
            </>
          )}
        </Show>
      </Show>
    </section>
  );
}

function tallyText(label: string, t: SuggestionTally): string {
  const auto = t.auto_set > 0 ? `, ${t.auto_set} selbst gesetzt (${t.auto_changed} davon geändert)` : "";
  if (t.decided === 0) return `${label}: noch nichts entschieden${auto}`;
  return `${label}: ${t.followed} von ${t.decided} übernommen${auto}`;
}

const percent = (part: number, whole: number) => `${Math.round((part / whole) * 100)} %`;

/** "7 von 9 (78 %)" or a dash. */
function hitText(followed: number, decided: number): string {
  return decided === 0 ? "–" : `${followed} von ${decided} (${percent(followed, decided)})`;
}

/** Hits per probability threshold, one row per question (ZUN-53). */
function ThresholdTable(props: { rows: { label: string; tally: SuggestionTally; note?: string }[]; testId: string }) {
  const thresholds = () => props.rows[0]?.tally.by_threshold.map((t) => t.min_probability) ?? [];
  return (
    <div class="table-scroll">
      <table class="table jev-table" data-testid={props.testId}>
        <thead>
          <tr>
            <th>Frage</th>
            <For each={thresholds()}>{(min) => <th>{min === 0 ? "alle" : `p ≥ ${min.toLocaleString("de-DE")}`}</th>}</For>
          </tr>
        </thead>
        <tbody>
          <For each={props.rows}>
            {(r) => (
              <tr>
                <td>
                  {r.label}
                  <Show when={r.note}>
                    <span class="muted"> ({r.note})</span>
                  </Show>
                </td>
                <For each={r.tally.by_threshold}>{(t) => <td>{hitText(t.followed, t.decided)}</td>}</For>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}

const answerText = (a: JevEvalAnswer) => {
  const p = a.probability === null ? "" : ` (${Math.round(a.probability * 100)} %)`;
  return `${a.expected ?? "?"} → ${a.proposed ?? "unklar"}${p}`;
};
/** A known answer the model got wrong or left open. */
const missed = (a: JevEvalAnswer) => a.expected !== null && a.proposed !== a.expected;

/** Eval run: Jev against tasks the owner has already sorted; nothing is stored. */
function JevEvalPanel(props: { configured: boolean }) {
  const [limit, setLimit] = createSignal(25);
  const [result, setResult] = createSignal<JevEval | null>(null);
  const [running, setRunning] = createSignal(false);

  async function run() {
    if (running()) return;
    const n = Math.min(100, Math.max(1, Math.round(limit()) || 25));
    if (!confirm(`Probelauf mit bis zu ${n} schon eingeordneten Aufgaben? Ihre Titel und Beschreibungen gehen an Jev (private Bereiche nie), jede kostet Tokens. Gespeichert und geändert wird nichts.`)) return;
    setRunning(true);
    try {
      setResult(await api().evalJev(n));
    } catch (err) {
      toast(err instanceof Error ? err.message : "Probelauf fehlgeschlagen.", "error");
    } finally {
      setRunning(false);
    }
  }

  const misses = (r: JevEval): JevEvalRow[] => r.cases.filter((c) => missed(c.weight) || missed(c.for_whom) || missed(c.place));
  const note = (q: JevEval["weight"]) => `${q.known} bekannt, ${q.unclear} unklar`;

  return (
    <div class="jev-eval">
      <h3>Probelauf</h3>
      <p class="muted">
        Fragt Jev nach Aufgaben, die du schon eingeordnet hast (Gewicht, „für wen“ oder Ort gesetzt, nicht in der Inbox), und vergleicht mit deiner Einordnung. So siehst du vorab, ab welcher Wahrscheinlichkeit ein Vorschlag trägt.
      </p>
      <div class="inline-group">
        <label class="jev-eval-limit">
          Aufgaben
          <input class="field" type="number" name="jev-eval-limit" min={1} max={100} value={limit()} onInput={(e) => setLimit(e.currentTarget.valueAsNumber)} />
        </label>
        <button class="btn" type="button" disabled={!props.configured || running()} onClick={() => void run()}>
          {running() ? "Läuft …" : "Probelauf starten"}
        </button>
      </div>
      <Show when={result()}>
        {(r) => (
          <div data-testid="jev-eval">
            <p class="muted jev-stats">
              {r().asked} Aufgaben gefragt{r().failed > 0 ? `, ${r().failed} ohne Antwort` : ""}, {r().input_tokens} Eingabe-Tokens, Version <code>{r().model}</code>.
            </p>
            <Show when={r().errors.length > 0}>
              <ul class="notice notice-warning jev-errors">
                <For each={r().errors}>{(e) => <li>{e}</li>}</For>
              </ul>
            </Show>
            <ThresholdTable
              testId="jev-eval-table"
              rows={[
                { label: "Gewicht", tally: r().weight.hits, note: note(r().weight) },
                { label: "für wen", tally: r().for_whom.hits, note: note(r().for_whom) },
                { label: "Ort", tally: r().place.hits, note: note(r().place) },
              ]}
            />
            <Show when={misses(r()).length > 0}>
              <details class="jev-misses">
                <summary>{misses(r()).length} Aufgaben mit Abweichungen (deine Einordnung → Jev)</summary>
                <ul>
                  <For each={misses(r())}>
                    {(c) => (
                      <li>
                        <a href={`#/aufgabe/${c.task_id}`}>{c.title}</a>
                        <span class="muted">
                          {[missed(c.weight) && `Gewicht ${answerText(c.weight)}`, missed(c.for_whom) && `für wen ${answerText(c.for_whom)}`, missed(c.place) && `Ort ${answerText(c.place)}`]
                            .filter(Boolean)
                            .join("; ")}
                        </span>
                      </li>
                    )}
                  </For>
                </ul>
              </details>
            </Show>
          </div>
        )}
      </Show>
    </div>
  );
}

/** Vorschläge: Claude's proposals for goal and Heute (ZUN-74), then Jev's. */
function ProposalsSection() {
  return (
    <section class="group settings-section" aria-label="Vorschläge">
      <h2>Vorschläge</h2>
      <ClaudeProposalSettings />
      <JevSection />
    </section>
  );
}

/** "0,9" for a threshold input and back. */
const thresholdText = (v: number) => v.toLocaleString("de-DE", { maximumFractionDigits: 2 });

function parseThreshold(text: string): number | null {
  const v = Number(text.trim().replace(",", "."));
  return text.trim() !== "" && Number.isFinite(v) && v >= 0 && v <= 1 ? v : null;
}

/** Claude: thresholds per question and the follow rate per confidence. */
function ClaudeProposalSettings() {
  const [settings, { mutate }] = createResource(async (): Promise<KiSettings | null> => {
    try {
      return await api().kiSettings();
    } catch {
      return null;
    }
  });
  const [goalText, setGoalText] = createSignal("");
  const [dayText, setDayText] = createSignal("");
  const [saving, setSaving] = createSignal(false);
  createEffect(() => {
    const s = settings();
    if (!s) return;
    setGoalText(thresholdText(s.goal_min_confidence));
    setDayText(thresholdText(s.day_min_confidence));
  });
  async function save(e: SubmitEvent) {
    e.preventDefault();
    const goal = parseThreshold(goalText());
    const day = parseThreshold(dayText());
    if (goal === null || day === null) {
      toast("Eine Schwelle liegt zwischen 0 und 1, etwa 0,9.", "error");
      return;
    }
    const update: KiSettingsUpdate = { goal_min_confidence: goal, day_min_confidence: day };
    setSaving(true);
    try {
      mutate(await api().updateKiSettings(update));
      toast("Schwellen gespeichert.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Die Schwellen konnten nicht gespeichert werden.", "error");
    } finally {
      setSaving(false);
    }
  }
  const followText = (label: string, t: SuggestionTally) => {
    if (t.decided === 0) return `${label}: noch nichts zu messen`;
    return `${label}: ${t.followed} von ${t.decided} gefolgt (${percent(t.followed, t.decided)})`;
  };
  return (
    <div class="settings-subsection" data-testid="claude-proposals">
      <h3>Claude: Ziel und Heute</h3>
      <p class="muted">
        Ordnet Claude über MCP einer Aufgabe ein Ziel zu oder plant den Tag, nennt es eine Sicherheit und einen Satz Begründung. Ab der Schwelle übernimmt Zunder den Vorschlag selbst (ein Ziel nur in ein leeres Feld), darunter bleibt er ein
        leiser Hinweis im Aufgabendetail bzw. unter Heute. Ob du gefolgt bist, misst Zunder an deinen Aufgaben, ohne Extra-Klick; was Zunder selbst gesetzt hat, zählt getrennt. 1 schaltet die Übernahme aus.
      </p>
      <Show when={settings() !== null} fallback={<p class="muted">Nicht verfügbar.</p>}>
        <Show when={settings()} fallback={<p class="muted">Lädt …</p>}>
          {(s) => (
            <>
              <p class="muted jev-stats" data-testid="claude-stats">
                {followText("Ziel", s().stats.goal)}
                {s().stats.goal.auto_set > 0 ? `, ${s().stats.goal.auto_set} selbst gesetzt (${s().stats.goal.auto_changed} davon geändert)` : ""}; {followText("Heute", s().stats.day)}.
              </p>
              <Show when={s().stats.goal.decided + s().stats.day.decided > 0}>
                <details class="jev-thresholds">
                  <summary>Gefolgt je Sicherheit des Vorschlags</summary>
                  <ThresholdTable
                    testId="claude-stats-table"
                    rows={[
                      { label: "Ziel", tally: s().stats.goal },
                      { label: "Heute", tally: s().stats.day, note: "ab dem Folgetag" },
                    ]}
                  />
                </details>
              </Show>
              <form class="form settings-form" onSubmit={save}>
                <label>
                  Schwelle Ziel
                  <input class="field" name="ki-goal-min" inputmode="decimal" value={goalText()} onInput={(e) => setGoalText(e.currentTarget.value)} />
                </label>
                <label>
                  Schwelle Heute
                  <input class="field" name="ki-day-min" inputmode="decimal" value={dayText()} onInput={(e) => setDayText(e.currentTarget.value)} />
                </label>
                <span class="hint">Zwischen 0 und 1, Standard {thresholdText(s().default_min_confidence)}.</span>
                <div class="inline-group">
                  <button class="btn btn-primary" type="submit" disabled={saving()}>
                    Schwellen speichern
                  </button>
                </div>
              </form>
            </>
          )}
        </Show>
      </Show>
    </div>
  );
}

/** Jev: key, pinned version and the areas that never leave the server. */
function JevSection() {
  const [settings, { mutate }] = createResource(async (): Promise<JevSettings | null> => {
    try {
      return await api().jevSettings();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Jev-Einstellungen konnten nicht geladen werden.", "error");
      return null;
    }
  });
  const [token, setToken] = createSignal("");
  // null: untouched, the value in effect applies.
  const [model, setModel] = createSignal<string | null>(null);
  const [privateIds, setPrivateIds] = createSignal<string[] | null>(null);
  const [busy, setBusy] = createSignal(false);

  const activeAreas = createMemo(() => areaList().filter((a) => a.state === "active"));
  const privateValue = () => privateIds() ?? settings()?.private_area_ids ?? [];
  const samePrivate = (a: string[], b: string[]) => a.length === b.length && a.every((id) => b.includes(id));
  const update = (): JevSettingsUpdate => {
    const next: JevSettingsUpdate = {};
    const s = settings();
    if (token().trim()) next.token = token().trim();
    const m = model();
    if (m !== null && m.trim() !== (s?.model ?? "")) next.model = m.trim();
    const p = privateIds();
    if (p !== null && !samePrivate(p, s?.private_area_ids ?? [])) next.private_area_ids = p;
    return next;
  };
  const dirty = () => Object.keys(update()).length > 0;

  function loaded(next: JevSettings) {
    mutate(next);
    setJevConfigured(next.configured);
    setToken("");
    setModel(null);
    setPrivateIds(null);
  }

  function togglePrivate(id: string, on: boolean) {
    const current = privateValue().filter((x) => x !== id);
    setPrivateIds(on ? [...current, id] : current);
  }

  async function save(e: Event) {
    e.preventDefault();
    if (!dirty() || busy()) return;
    setBusy(true);
    try {
      loaded(await api().updateJevSettings(update()));
      toast("Jev-Einstellungen gespeichert.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Speichern fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  async function reset() {
    if (!confirm("Jev-Key, Version und private Bereiche entfernen? Gespeicherte Vorschläge bleiben, neue gibt es erst mit neuem Key.")) return;
    setBusy(true);
    try {
      loaded(await api().resetJevSettings());
      toast("Jev ist aus.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Zurücksetzen fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <section class="settings-subsection" aria-label="Jev">
      <h3>Jev: Gewicht, für wen und Ort</h3>
      <p class="muted">
        Jev ist ein Entscheidungsmodell von TypeSafe AI. Öffnest du eine offene Aufgabe, bei der Gewicht oder „für wen“ fehlt (in der Inbox auch der Ort), fragt Zunder Jev von selbst, im Browser wie in der App.
        Die Vorschläge stehen oben in der Detailansicht und gelten mit einem Tipp; was Jev zu mindestens 90 % sicher weiß, setzt Zunder gleich selbst in leere Felder (zurücknehmbar), den Ort nie.
        Dabei gehen Titel, Beschreibung und, für Inbox-Aufgaben, die Namen deiner aktiven Projekte und Bereiche an Jev. Aufgaben aus privaten Bereichen und Dev-Projekten gehen nie an Jev.
      </p>
      <Show when={settings() !== null} fallback={<p class="muted">Jev-Einstellungen nicht verfügbar.</p>}>
        <Show when={settings()} fallback={<p class="muted">Lädt …</p>}>
          {(s) => (
            <>
              <p class="notice" classList={{ "notice-success": s().configured }} data-testid="jev-status">
                <Show when={s().configured} fallback="Nicht eingerichtet: keine Vorschläge.">
                  Eingerichtet mit Key <code>{s().token_hint}</code>, Version <code>{s().model}</code>.
                </Show>
              </p>
              <Show when={s().stats.asked > 0}>
                <p class="muted jev-stats" data-testid="jev-stats">
                  {s().stats.asked} Vorschläge, {s().stats.input_tokens} Eingabe-Tokens. {tallyText("Gewicht", s().stats.weight)}; {tallyText("für wen", s().stats.for_whom)};{" "}
                  {tallyText("Ort", s().stats.place)}.
                </p>
                <Show when={s().stats.weight.decided + s().stats.for_whom.decided + s().stats.place.decided > 0}>
                  <details class="jev-thresholds">
                    <summary>Übernommen je Wahrscheinlichkeit des Vorschlags</summary>
                    <ThresholdTable
                      testId="jev-stats-table"
                      rows={[
                        { label: "Gewicht", tally: s().stats.weight },
                        { label: "für wen", tally: s().stats.for_whom },
                        { label: "Ort", tally: s().stats.place },
                      ]}
                    />
                  </details>
                </Show>
              </Show>
              <form class="form settings-form" onSubmit={save}>
                <label>
                  Jev-Key
                  <input
                    class="field"
                    type="password"
                    name="jev-token"
                    autocomplete="off"
                    spellcheck={false}
                    placeholder={s().configured ? `Leer lassen, um den Key ${s().token_hint ?? ""} zu behalten` : "API-Key von TypeSafe AI"}
                    value={token()}
                    onInput={(e) => setToken(e.currentTarget.value)}
                  />
                </label>
                <label>
                  Version
                  <input
                    class="field"
                    name="jev-model"
                    autocomplete="off"
                    spellcheck={false}
                    placeholder={s().default_model}
                    value={model() ?? (s().model === s().default_model ? "" : s().model)}
                    onInput={(e) => setModel(e.currentTarget.value)}
                  />
                  <span class="hint">Feste Version, leer = {s().default_model}. Aliase wie jev-latest lehnt der Server ab.</span>
                </label>
                <fieldset class="form-field jev-fieldset">
                  <legend>Private Bereiche (gehen nie an Jev)</legend>
                  <div class="jev-areas">
                    <For each={activeAreas()} fallback={<span class="muted">Keine aktiven Bereiche.</span>}>
                      {(a) => (
                        <label class="toggle small">
                          <input type="checkbox" checked={privateValue().includes(a.id)} onChange={(e) => togglePrivate(a.id, e.currentTarget.checked)} />
                          {a.name}
                        </label>
                      )}
                    </For>
                  </div>
                </fieldset>
                <div class="inline-group">
                  <button class="btn btn-primary" type="submit" disabled={!dirty() || busy()}>
                    Speichern
                  </button>
                  <Show when={s().configured || s().private_area_ids.length > 0 || s().model !== s().default_model}>
                    <button class="btn btn-ghost" type="button" disabled={busy()} onClick={() => void reset()}>
                      Zurücksetzen
                    </button>
                  </Show>
                </div>
              </form>
              <JevEvalPanel configured={s().configured} />
            </>
          )}
        </Show>
      </Show>
    </section>
  );
}

function CalendarSection() {
  const [settings, { mutate }] = createResource(async (): Promise<CalendarSettings | null> => {
    try {
      return await api().calendarSettings();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Kalender-Einstellungen konnten nicht geladen werden.", "error");
      return null;
    }
  });
  // The feed URLs contain the token and come only with the answer that created it.
  const [created, setCreated] = createSignal<CreatedCalendarFeed | null>(null);
  const [busy, setBusy] = createSignal(false);

  async function create() {
    if (settings()?.enabled && !confirm("Neue Feed-Adresse erzeugen? Die bisherige Adresse funktioniert danach nicht mehr; Kalender-Abos musst du neu einrichten.")) return;
    setBusy(true);
    try {
      const feed = await api().createCalendarFeed();
      setCreated(feed);
      mutate({ enabled: feed.enabled, created_at: feed.created_at });
    } catch (err) {
      toast(err instanceof Error ? err.message : "Feed konnte nicht erzeugt werden.", "error");
    } finally {
      setBusy(false);
    }
  }

  async function disable() {
    if (!confirm("Kalender-Feed abschalten? Abonnierte Kalender erhalten danach keine Termine mehr.")) return;
    setBusy(true);
    try {
      mutate(await api().disableCalendarFeed());
      setCreated(null);
      toast("Kalender-Feed abgeschaltet.");
    } catch (err) {
      toast(err instanceof Error ? err.message : "Abschalten fehlgeschlagen.", "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <section class="group settings-section" aria-label="Kalender">
      <h2>Kalender</h2>
      <p class="muted">
        Ein Feed zum Abonnieren in Fantastical, Apple Kalender oder Google Kalender: Flammen mit Uhrzeit als Termin von zwei Stunden, auf Wunsch auch alle anderen Aufgaben mit Uhrzeit (30 Minuten, als frei markiert). Erledigte Aufgaben behalten ein ✓, verworfene fallen heraus. Die Adresse enthält einen eigenen Schlüssel, der nur den Feed liest.
      </p>
      <Show when={settings() !== null} fallback={<p class="muted">Kalender-Einstellungen nicht verfügbar.</p>}>
        <Show when={settings()} fallback={<p class="muted">Lädt …</p>}>
          {(s) => (
            <>
              <p class="notice" classList={{ "notice-success": s().enabled }} data-testid="calendar-status">
                <Show when={s().enabled} fallback="Kein Feed eingerichtet.">
                  Feed eingerichtet.
                  <Show when={s().created_at}>{(at) => <> Adresse erzeugt: {formatInstant(at(), new Date(now()))}.</>}</Show>
                </Show>
              </p>
              <Show when={created()}>
                {(c) => (
                  <div class="notice notice-success new-token">
                    <p>Die Adressen werden nur jetzt angezeigt. Zum Abonnieren in die Kalender-App kopieren:</p>
                    <FeedUrl label="Nur Flammen" url={c().url} testId="calendar-url" />
                    <FeedUrl label="Flammen und alle Aufgaben mit Uhrzeit" url={c().url_all} testId="calendar-url-all" />
                    <div class="inline-group">
                      <button class="btn btn-ghost btn-small" type="button" onClick={() => setCreated(null)}>
                        Ausblenden
                      </button>
                    </div>
                  </div>
                )}
              </Show>
              <div class="inline-group">
                <button class="btn" classList={{ "btn-primary": !s().enabled }} type="button" disabled={busy()} onClick={() => void create()}>
                  <Icon name="calendar" size={14} /> {s().enabled ? "Neue Adresse erzeugen" : "Feed einrichten"}
                </button>
                <Show when={s().enabled}>
                  <button class="btn btn-ghost" type="button" disabled={busy()} onClick={() => void disable()}>
                    Abschalten
                  </button>
                </Show>
              </div>
            </>
          )}
        </Show>
      </Show>
    </section>
  );
}

function FeedUrl(props: { label: string; url: string; testId: string }) {
  return (
    <div class="feed-url">
      <span class="hint">{props.label}</span>
      <code class="token-value" data-testid={props.testId}>
        {props.url}
      </code>
      <button class="btn btn-small" type="button" aria-label={`${props.label}: Adresse kopieren`} onClick={() => copyText(props.url, "Feed-Adresse kopiert.")}>
        <Icon name="copy" size={14} /> Kopieren
      </button>
    </div>
  );
}

/**
 * Combo box for the Timing project: typing filters Timing's projects, choosing
 * one stores its self link, anything else typed is kept as a project title.
 */
function ProjectCombo(props: {
  id: string;
  value: string;
  projects: TimingProject[];
  describe: (value: string) => string;
  onChange: (value: string) => void;
}) {
  const id = props.id;
  // null: the field shows the value (a known project by its title chain).
  const [text, setText] = createSignal<string | null>(null);
  const [open, setOpen] = createSignal(false);
  // Highlighted option; -1: none (Enter then submits the form).
  const [active, setActive] = createSignal(-1);
  let listEl: HTMLUListElement | undefined;

  const shown = () => text() ?? props.describe(props.value);
  const matches = createMemo(() => {
    const q = (text() ?? "").trim().toLowerCase();
    if (!q) return props.projects;
    return props.projects.filter((p) => projectLabel(p).toLowerCase().includes(q));
  });
  const expanded = () => open() && props.projects.length > 0;

  function choose(p: TimingProject) {
    props.onChange(p.self);
    setText(null);
    setOpen(false);
  }

  function show() {
    if (!open()) setActive(-1);
    setOpen(true);
  }

  function move(delta: number) {
    show();
    const n = matches().length;
    if (n === 0) return;
    setActive((i) => (i < 0 ? (delta > 0 ? 0 : n - 1) : (i + delta + n) % n));
    listEl?.querySelector(`[data-index="${active()}"]`)?.scrollIntoView({ block: "nearest" });
  }

  return (
    <div class="combo">
      <input
        id={id}
        class="field"
        name="timing-project"
        role="combobox"
        {...PLAIN_INPUT}
        aria-autocomplete="list"
        aria-expanded={expanded()}
        aria-controls={`${id}-list`}
        aria-activedescendant={expanded() && matches()[active()] ? `${id}-${active()}` : undefined}
        placeholder={props.projects.length ? "Projekt suchen …" : "/projects/1 oder Projekttitel"}
        value={shown()}
        onFocus={show}
        onClick={show}
        onBlur={() => {
          setOpen(false);
          setText(null);
        }}
        onInput={(e) => {
          const typed = e.currentTarget.value;
          setText(typed);
          setOpen(true);
          // While typing, Enter takes the best match.
          setActive(typed.trim() ? 0 : -1);
          // Typing a project's full title chain picks that project.
          const wanted = typed.trim().toLowerCase();
          const exact = props.projects.find((p) => projectLabel(p).toLowerCase() === wanted);
          props.onChange(exact ? exact.self : typed.trim());
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            move(1);
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            move(-1);
          } else if (e.key === "Enter" && expanded() && matches()[active()]) {
            e.preventDefault();
            choose(matches()[active()]!);
          } else if (e.key === "Escape" && expanded()) {
            e.preventDefault();
            e.stopPropagation();
            setOpen(false);
          }
        }}
      />
      <Show when={expanded()}>
        <ul class="combo-list" id={`${id}-list`} role="listbox" aria-label="Projekte aus Timing" ref={listEl}>
          <For each={matches()}>
            {(p, i) => (
              <li
                id={`${id}-${i()}`}
                data-index={i()}
                role="option"
                aria-selected={p.self === props.value}
                class="combo-option"
                classList={{ active: i() === active() }}
                // Keep the focus in the field, so blur does not close the list first.
                onMouseDown={(e) => e.preventDefault()}
                onMouseMove={() => setActive(i())}
                onClick={() => choose(p)}
              >
                <span class="combo-dot" style={{ background: p.color ?? "var(--border)" }} aria-hidden="true" />
                <span class="combo-label">{projectLabel(p)}</span>
                <Show when={p.self === props.value}>
                  <Icon name="check" size={14} />
                </Show>
              </li>
            )}
          </For>
          <Show when={matches().length === 0}>
            <li class="combo-empty" role="presentation">
              Kein Timing-Projekt passt; der Text wird als Projekttitel gespeichert.
            </li>
          </Show>
        </ul>
      </Show>
    </div>
  );
}
