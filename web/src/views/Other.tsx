// Dev, Phönix, API tokens and login.

import { createMemo, createResource, createSignal, For, onMount, Show } from "solid-js";
import { Board } from "../components/Board";
import { EmptyState } from "../components/EmptyState";
import { Icon } from "../components/Icon";
import { Logo } from "../components/Logo";
import { TaskList } from "../components/TaskList";
import { createTaskFilter, TaskFilterBar } from "../components/TaskFilter";
import { isTauri } from "../platform/runtime";
import { fireOf, formatInstant, isValidFire, shiftFire } from "../sync/dates";
import { isFlameRunning } from "../sync/derived";
import type { ApiToken, CreatedIntakeChannel, CreatedToken, Device, IntakeChannel, OAuthClient, Task } from "../sync/types";
import { flame } from "../state/actions";
import { navigate, route } from "../state/router";
import { api, areaList, data, now, projectList, taskIndex } from "../state/store";
import { askingRoots, devArchive, devProjectIds, devTasks, phoenixTasks } from "../state/selectors";
import { copyText, devProjectFilter, registerList, setDevProjectFilter, setStructureEdit, toast } from "../state/ui";
import { PLAIN_INPUT } from "../components/inputs";

/** A remembered filter may sit off-screen in the sideways-scrolling chip row (mobile). */
function revealPressed(row: HTMLElement) {
  const chip = row.querySelector<HTMLElement>('[data-project-id][aria-pressed="true"]');
  if (chip && row.scrollWidth > row.clientWidth) row.scrollLeft = chip.offsetLeft - row.offsetLeft - 8;
}

export function DevView() {
  const projects = createMemo(() => projectList().filter((p) => devProjectIds().has(p.id)));
  const all = createMemo(() => devTasks().filter((t) => t.status !== "dropped"));
  const projectOf = (t: Task) => {
    const loc = taskIndex().location(t);
    return loc.kind === "project" ? loc.id : "";
  };
  // Filter ids of projects that are no longer dev projects are ignored, not dropped.
  const selected = createMemo(() => new Set(devProjectFilter().filter((id) => devProjectIds().has(id))));
  const counts = createMemo(() => {
    const out = new Map<string, number>();
    for (const t of all()) out.set(projectOf(t), (out.get(projectOf(t)) ?? 0) + 1);
    return out;
  });
  const inProjects = createMemo(() => (selected().size === 0 ? all() : all().filter((t) => selected().has(projectOf(t)))));
  const filter = createTaskFilter();
  const tasks = createMemo(() => filter.apply(inProjects()));
  function toggle(id: string) {
    const next = new Set(selected());
    if (next.has(id)) next.delete(id);
    else next.add(id);
    // Every project picked is the same as no filter.
    setDevProjectFilter(next.size === projects().length ? [] : [...next]);
  }
  return (
    <div class="view view-wide">
      <header class="view-head">
        <h1>Dev</h1>
        <span class="muted">{devProjectIds().size} Dev-Projekte</span>
      </header>
      <Show when={devProjectIds().size > 0} fallback={
          <EmptyState icon="code" figure={{ name: "branches", label: "Ein Commit-Graph mit einem Zweig" }} title="Noch keine Dev-Projekte." hint="Ein Projekt mit der Art „Dev“ bekommt Board, Bugs, Features und Review.">
            <button class="btn btn-small" onClick={() => setStructureEdit({ kind: "project", projectKind: "dev" })}>
              Dev-Projekt anlegen
            </button>
          </EmptyState>
        }>
        <Show when={projects().length > 1}>
          <div class="project-chips filter-chips" role="group" aria-label="Projekte filtern" ref={(el) => onMount(() => revealPressed(el))}>
            <button class="chip chip-button chip-filter" aria-pressed={selected().size === 0} onClick={() => setDevProjectFilter([])}>
              Alle
            </button>
            <For each={projects()}>
              {(p) => (
                <button class="chip chip-button chip-filter" aria-pressed={selected().has(p.id)} data-project-id={p.id} onClick={() => toggle(p.id)}>
                  {p.name}
                  <span class="chip-count muted">{counts().get(p.id) ?? 0}</span>
                </button>
              )}
            </For>
          </div>
        </Show>
        <TaskFilterBar state={filter} types shown={tasks().length} total={inProjects().length} label="Dev-Board" />
        <Board
          tasks={tasks()}
          askingRoots={filter.apply(askingRoots(selected().size === 0 ? undefined : selected()))}
          dev
          devDetails
          label="Dev-Board"
          filtered={filter.active()}
          archive={() => filter.apply(devArchive(selected().size === 0 ? undefined : selected()))}
        />
      </Show>
    </div>
  );
}

function FlameButton(props: { task: Task }) {
  const running = () => isFlameRunning(props.task);
  return (
    <button
      class="btn btn-small flame-button"
      classList={{ "btn-soft": !running(), burning: running() }}
      data-flame-for={props.task.id}
      onClick={() => void flame(props.task.id, running() ? "stop" : "start")}
    >
      <Icon name={running() ? "stop" : "flame"} size={14} />
      {running() ? "Flamme beenden" : "Flamme starten"}
    </button>
  );
}

/** The days of a fire ("2026-W46") in words: "9.–15. November". */
function fireRange(fire: string): string {
  const [year, week] = fire.split("-W").map(Number) as [number, number];
  // ISO 8601: January 4th always lies in week 1.
  const jan4 = new Date(year, 0, 4);
  const monday = new Date(year, 0, 4 - ((jan4.getDay() + 6) % 7) + (week - 1) * 7);
  const sunday = new Date(monday.getFullYear(), monday.getMonth(), monday.getDate() + 6);
  const month = (d: Date) => d.toLocaleDateString("de-DE", { month: "long" });
  const from = monday.getMonth() === sunday.getMonth() ? `${monday.getDate()}.` : `${monday.getDate()}. ${month(monday)}`;
  return `${from} – ${sunday.getDate()}. ${month(sunday)}`;
}

export function PhoenixView() {
  const fire = () => {
    const r = route();
    return r.view === "phoenix" && r.fire && isValidFire(r.fire) ? r.fire : fireOf(new Date(now()));
  };
  const groups = createMemo(() => phoenixTasks(fire()));
  const current = () => fireOf(new Date(now()));
  onMount(() => registerList(() => [...groups().steps, ...groups().flames]));
  const go = (weeks: number) => navigate({ view: "phoenix", fire: shiftFire(fire(), weeks) });

  return (
    <div class="view">
      <header class="view-head">
        <h1>Phönix</h1>
        <div class="fire-nav">
          <button class="btn btn-ghost btn-icon" aria-label="Vorige Woche" onClick={() => go(-1)}>
            <Icon name="left" />
          </button>
          <span class="fire-label" data-fire={fire()}>
            Feuer {fire()}
          </span>
          <button class="btn btn-ghost btn-icon" aria-label="Nächste Woche" onClick={() => go(1)}>
            <Icon name="right" />
          </button>
        </div>
        <span class="muted fire-range">{fireRange(fire())}</span>
        <Show when={fire() !== current()}>
          <button class="btn btn-small" onClick={() => navigate({ view: "phoenix" })}>
            Aktuelles Feuer
          </button>
        </Show>
      </header>
      <section class="group">
        <h2>Feuer-Schritte</h2>
        <TaskList tasks={groups().steps} showLocation label="Feuer-Schritte" empty={<EmptyState compact icon="target" title="Keine Feuer-Schritte in dieser Woche." />} />
      </section>
      <section class="group">
        <h2>Flammen</h2>
        <Show when={groups().flames.length > 0} fallback={<EmptyState compact icon="flame" title="Keine Flammen in dieser Woche." />}>
          <ul class="flame-list">
            <For each={groups().flames}>
              {(task) => (
                <li class="flame-item" classList={{ burning: isFlameRunning(task) }}>
                  <TaskList tasks={[task]} showLocation />
                  <FlameButton task={task} />
                </li>
              )}
            </For>
          </ul>
        </Show>
      </section>
    </div>
  );
}

export function TokensView() {
  return isTauri() ? <TokensInApp /> : <TokenManager />;
}

/** Tauri app: token management needs a browser session on the server. */
function TokensInApp() {
  return (
    <div class="view view-settings">
      <header class="view-head">
        <h1>API-Tokens</h1>
      </header>
      <p class="view-lead">API-Tokens verwaltest du in der Web-Oberfläche deines Zunder-Servers; dafür ist die Anmeldung im Browser nötig. Die App selbst nutzt den Token aus der Verbindung.</p>
      <a class="btn" href="#/verbindung">
        Zur Verbindung
      </a>
    </div>
  );
}

function TokenManager() {
  const [tokens, { refetch }] = createResource(async (): Promise<ApiToken[] | null> => {
    try {
      return await api().listTokens();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Tokens konnten nicht geladen werden.", "error");
      return null;
    }
  });
  const [name, setName] = createSignal("");
  const [created, setCreated] = createSignal<CreatedToken | null>(null);

  async function create(e: Event) {
    e.preventDefault();
    if (!name().trim()) return;
    try {
      setCreated(await api().createToken(name().trim()));
      setName("");
      void refetch();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Token konnte nicht erstellt werden.", "error");
    }
  }

  async function revoke(token: ApiToken) {
    if (!confirm(`Token „${token.name}“ widerrufen? Agenten mit diesem Token verlieren sofort den Zugriff.`)) return;
    try {
      await api().revokeToken(token.id);
      toast(`Token „${token.name}“ widerrufen.`);
      void refetch();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Widerrufen fehlgeschlagen.", "error");
    }
  }

  const [clients, { refetch: refetchClients }] = createResource(async (): Promise<OAuthClient[] | null> => {
    try {
      return await api().listOAuthClients();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Verbundene Apps konnten nicht geladen werden.", "error");
      return null;
    }
  });

  async function disconnect(client: OAuthClient) {
    if (!confirm(`Verbindung „${client.name}“ trennen? Die App verliert sofort den Zugriff.`)) return;
    try {
      await api().revokeOAuthClient(client.id);
      toast(`Verbindung „${client.name}“ getrennt.`);
      void refetchClients();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Trennen fehlgeschlagen.", "error");
    }
  }

  const [devices, { refetch: refetchDevices }] = createResource(async (): Promise<Device[] | null> => {
    try {
      return await api().listDevices();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Geräte konnten nicht geladen werden.", "error");
      return null;
    }
  });

  async function revokeDevice(device: Device) {
    if (!confirm(`Gerät „${device.name}“ abmelden? Die App dort gleicht sofort nicht mehr ab.`)) return;
    try {
      await api().revokeDevice(device.id);
      toast(`Gerät „${device.name}“ abgemeldet.`);
      void refetchDevices();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Abmelden fehlgeschlagen.", "error");
    }
  }

  return (
    <div class="view view-settings">
      <header class="view-head">
        <h1>API-Tokens</h1>
      </header>
      <section class="group" aria-labelledby="tokens-heading">
      <h2 id="tokens-heading">Agenten und MCP</h2>
      <p class="muted">Tokens für Agenten und den MCP-Zugang. Jeder Token ist einzeln widerrufbar.</p>
      <form class="inline-form" onSubmit={create}>
        <input class="field" {...PLAIN_INPUT} placeholder="Name, z. B. claude-code" aria-label="Token-Name" value={name()} onInput={(e) => setName(e.currentTarget.value)} />
        <button class="btn btn-primary" type="submit" disabled={!name().trim()}>
          <Icon name="key" size={14} /> Token erstellen
        </button>
      </form>
      <Show when={created()}>
        {(c) => (
          <div class="notice notice-success new-token">
            <p>
              Neuer Token <strong>{c().name}</strong>. Er wird nur jetzt angezeigt:
            </p>
            <code class="token-value" data-testid="new-token">
              {c().token}
            </code>
            <div class="inline-group">
              <button
                class="btn btn-small"
                onClick={() => copyText(c().token, "Token kopiert.")}
              >
                Kopieren
              </button>
              <button class="btn btn-ghost btn-small" onClick={() => setCreated(null)}>
                Ausblenden
              </button>
            </div>
          </div>
        )}
      </Show>
      <Show when={tokens() !== null} fallback={<p class="muted">Tokens nicht verfügbar.</p>}>
        <table class="table">
          <thead>
            <tr>
              <th>Name</th>
              <th>Erstellt</th>
              <th>Zuletzt benutzt</th>
              <th />
            </tr>
          </thead>
          <tbody>
            <For each={tokens() ?? []} fallback={<tr><td colSpan={4} class="muted">{tokens.loading ? "Lädt …" : "Noch keine Tokens."}</td></tr>}>
              {(token) => (
                <tr data-token-id={token.id}>
                  <td>{token.name}</td>
                  <td>{token.created_at ? formatInstant(token.created_at, new Date(now())) : "—"}</td>
                  <td>{token.last_used_at ? formatInstant(token.last_used_at, new Date(now())) : "nie"}</td>
                  <td class="right">
                    <button class="btn btn-danger btn-small" onClick={() => void revoke(token)}>
                      Widerrufen
                    </button>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>
      </section>
      <IntakeChannels />
      <section class="group">
        <h2>Geräte</h2>
        <p class="muted">Geräte, auf denen du dich in der Zunder-App angemeldet hast. Abmelden widerruft den Zugang sofort; die App fragt dann nach einer neuen Anmeldung.</p>
        <Show when={devices() !== null} fallback={<p class="muted">Geräte nicht verfügbar.</p>}>
          <table class="table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Angemeldet seit</th>
                <th>Zuletzt abgeglichen</th>
                <th />
              </tr>
            </thead>
            <tbody>
              <For each={devices() ?? []} fallback={<tr><td colSpan={4} class="muted">{devices.loading ? "Lädt …" : "Keine Geräte angemeldet."}</td></tr>}>
                {(device) => (
                  <tr data-device-id={device.id}>
                    <td>{device.name}</td>
                    <td>{device.created_at ? formatInstant(device.created_at, new Date(now())) : "—"}</td>
                    <td>{device.last_used_at ? formatInstant(device.last_used_at, new Date(now())) : "nie"}</td>
                    <td class="right">
                      <button class="btn btn-danger btn-small" onClick={() => void revokeDevice(device)}>
                        Abmelden
                      </button>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
      </section>
      <section class="group">
        <h2>Verbundene Apps</h2>
        <p class="muted">
          Apps, die sich per OAuth mit Zunder verbunden haben, z. B. claude.ai als Connector. Trennen widerruft den Zugriff sofort; beim nächsten
          Verbinden fragt Zunder wieder nach der Freigabe.
        </p>
        <Show when={clients() !== null} fallback={<p class="muted">Verbundene Apps nicht verfügbar.</p>}>
          <table class="table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Weiterleitung</th>
                <th>Verbunden seit</th>
                <th>Zuletzt benutzt</th>
                <th />
              </tr>
            </thead>
            <tbody>
              <For
                each={clients() ?? []}
                fallback={<tr><td colSpan={5} class="muted">{clients.loading ? "Lädt …" : "Keine verbundenen Apps."}</td></tr>}
              >
                {(client) => (
                  <tr data-oauth-client-id={client.id}>
                    <td>{client.name}</td>
                    <td>{redirectHosts(client.redirect_uris)}</td>
                    <td>{client.created_at ? formatInstant(client.created_at, new Date(now())) : "—"}</td>
                    <td>{client.last_used_at ? formatInstant(client.last_used_at, new Date(now())) : "nie"}</td>
                    <td class="right">
                      <button class="btn btn-danger btn-small" onClick={() => void disconnect(client)}>
                        Trennen
                      </button>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
      </section>
    </div>
  );
}

/**
 * Intake channels: another server (e.g. the iuk-suite) creates tasks in exactly one
 * project with a `zi_…` token and can do nothing else.
 */
function IntakeChannels() {
  const [channels, { refetch }] = createResource(async (): Promise<IntakeChannel[] | null> => {
    try {
      return await api().listIntakeChannels();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Eingänge konnten nicht geladen werden.", "error");
      return null;
    }
  });
  const [name, setName] = createSignal("");
  const [projectId, setProjectId] = createSignal("");
  const [created, setCreated] = createSignal<CreatedIntakeChannel | null>(null);
  // Targets: open projects, grouped by area.
  const targets = createMemo(() =>
    areaList()
      .map((area) => ({ area, projects: projectList().filter((p) => p.area_id === area.id && p.status !== "completed") }))
      .filter((group) => group.projects.length > 0),
  );
  const endpoint = () => `${location.origin}/intake/v1/tasks`;

  async function create(e: Event) {
    e.preventDefault();
    if (!name().trim() || !projectId()) return;
    try {
      setCreated(await api().createIntakeChannel(name().trim(), projectId()));
      setName("");
      setProjectId("");
      void refetch();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Eingang konnte nicht angelegt werden.", "error");
    }
  }

  async function revoke(channel: IntakeChannel) {
    if (!confirm(`Eingang „${channel.name}“ widerrufen? Der Einwerfer kann danach keine Aufgaben mehr anlegen.`)) return;
    try {
      await api().revokeIntakeChannel(channel.id);
      toast(`Eingang „${channel.name}“ widerrufen.`);
      if (created()?.id === channel.id) setCreated(null);
      void refetch();
    } catch (err) {
      toast(err instanceof Error ? err.message : "Widerrufen fehlgeschlagen.", "error");
    }
  }

  /** The target as the local data knows it: name plus a hint when it no longer takes tasks. */
  function target(channel: IntakeChannel): string {
    const project = data.projects[channel.project_id];
    const label = project?.name ?? channel.project_name ?? "unbekanntes Projekt";
    if (!project || project.deleted) return `${label} (gelöscht)`;
    if (project.status === "completed") return `${label} (abgeschlossen)`;
    return label;
  }

  return (
    <section class="group" aria-labelledby="intake-heading">
      <h2 id="intake-heading">Eingänge</h2>
      <p class="muted">
        Ein Eingang lässt einen anderen Server Aufgaben in genau ein Projekt einwerfen, z. B. Rückmeldungen aus der iuk-suite. Sein Token kann
        nur anlegen: nichts lesen, nichts ändern, keine anderen Bereiche. API-Tokens funktionieren dort nicht und Eingangs-Tokens nicht in der API.
      </p>
      <form class="inline-form" onSubmit={create}>
        <input class="field" {...PLAIN_INPUT} placeholder="Name, z. B. iuk-suite" aria-label="Name des Eingangs" value={name()} onInput={(e) => setName(e.currentTarget.value)} />
        <select class="field" aria-label="Zielprojekt" value={projectId()} onChange={(e) => setProjectId(e.currentTarget.value)}>
          <option value="" disabled>
            Zielprojekt wählen …
          </option>
          <For each={targets()}>
            {(group) => (
              <optgroup label={group.area.name}>
                <For each={group.projects}>{(p) => <option value={p.id}>{p.name}</option>}</For>
              </optgroup>
            )}
          </For>
        </select>
        <button class="btn btn-primary" type="submit" disabled={!name().trim() || !projectId()}>
          <Icon name="key" size={14} /> Eingang anlegen
        </button>
      </form>
      <Show when={created()}>
        {(c) => (
          <div class="notice notice-success new-token">
            <p>
              Neuer Eingang <strong>{c().name}</strong> nach <strong>{c().project_name ?? "?"}</strong>. Der Token wird nur jetzt angezeigt:
            </p>
            <code class="token-value" data-testid="new-intake-token">
              {c().token}
            </code>
            <p class="muted">
              Einwerfen mit <code>POST {endpoint()}</code> und <code>Authorization: Bearer …</code>
            </p>
            <div class="inline-group">
              <button class="btn btn-small" onClick={() => copyText(c().token, "Token kopiert.")}>
                Kopieren
              </button>
              <button class="btn btn-ghost btn-small" onClick={() => setCreated(null)}>
                Ausblenden
              </button>
            </div>
          </div>
        )}
      </Show>
      <Show when={channels() !== null} fallback={<p class="muted">Eingänge nicht verfügbar.</p>}>
        <table class="table">
          <thead>
            <tr>
              <th>Name</th>
              <th>Zielprojekt</th>
              <th>Erstellt</th>
              <th>Zuletzt benutzt</th>
              <th />
            </tr>
          </thead>
          <tbody>
            <For each={channels() ?? []} fallback={<tr><td colSpan={5} class="muted">{channels.loading ? "Lädt …" : "Noch keine Eingänge."}</td></tr>}>
              {(channel) => (
                <tr data-intake-id={channel.id}>
                  <td>{channel.name}</td>
                  <td>{target(channel)}</td>
                  <td>{channel.created_at ? formatInstant(channel.created_at, new Date(now())) : "—"}</td>
                  <td>{channel.last_used_at ? formatInstant(channel.last_used_at, new Date(now())) : "nie"}</td>
                  <td class="right">
                    <button class="btn btn-danger btn-small" onClick={() => void revoke(channel)}>
                      Widerrufen
                    </button>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>
    </section>
  );
}

/** Hosts of the redirect URIs of an OAuth client, e.g. `claude.ai`. */
function redirectHosts(uris: string[]): string {
  const hosts = new Set<string>();
  for (const uri of uris) {
    try {
      hosts.add(new URL(uri).hostname);
    } catch {
      hosts.add(uri);
    }
  }
  return [...hosts].join(", ") || "—";
}

export function LoginView() {
  return (
    <main class="login">
      <div class="login-card">
        <Logo size={64} />
        <h1>Zunder</h1>
        <p class="muted">Bitte anmelden, um fortzufahren.</p>
        <a class="btn btn-primary btn-large" href="/auth/login">
          Anmelden
        </a>
      </div>
    </main>
  );
}
