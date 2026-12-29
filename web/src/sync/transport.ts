// Pluggable transport. HttpTransport talks to the server (browser); the Tauri
// app provides the same interfaces backed by its commands (platform/tauri.ts).

import type {
  AgentLogPage,
  ApiToken,
  CalendarSettings,
  CreatedCalendarFeed,
  CreatedIntakeChannel,
  CreatedToken,
  Device,
  FocusSettings,
  FocusSettingsUpdate,
  FlameResult,
  HistoryEntry,
  IntakeChannel,
  DayProposals,
  JevEval,
  KiSettings,
  KiSettingsUpdate,
  TaskProposals,
  JevSettings,
  JevStatus,
  JevSettingsUpdate,
  Me,
  OAuthClient,
  DayHours,
  GoalHours,
  PrStatuses,
  PullResponse,
  PushRequest,
  PushResponse,
  Snapshot,
  Suggestion,
  GithubCheck,
  GithubSettings,
  TimingCheck,
  TimingProject,
  TimingSettings,
  TimingSettingsUpdate,
  UploadedFile,
  WeekFocus,
} from "./types";

/** The server answered with an error status. */
export class HttpError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = "HttpError";
  }
}

/** No answer at all (offline, DNS, connection reset). */
export class NetworkError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "NetworkError";
  }
}

export function isUnauthorized(err: unknown): boolean {
  return err instanceof HttpError && err.status === 401;
}

/** Errors worth retrying later: network failures, timeouts and server-side errors. */
export function isTransient(err: unknown): boolean {
  if (err instanceof NetworkError) return true;
  return err instanceof HttpError && (err.status >= 500 || err.status === 408 || err.status === 429);
}

export interface SubscriptionHandlers {
  onCursor(cursor: number): void;
  onConnection(connected: boolean): void;
  /**
   * The source state changed in a way a pull cannot express (Tauri app: its
   * own background sync pulled or rolled back operations). The engine then
   * reloads the whole snapshot.
   */
  onReset?(): void;
}

/** What the sync engine needs from the outside world. */
export interface SyncTransport {
  snapshot(): Promise<Snapshot>;
  push(request: PushRequest): Promise<PushResponse>;
  pull(since: number, limit?: number): Promise<PullResponse>;
  /** Live change notifications; returns an unsubscribe function. */
  subscribe(handlers: SubscriptionHandlers): () => void;
}

/** Further server calls used by the UI. */
export interface ApiClient {
  me(): Promise<Me>;
  history(taskId: string): Promise<HistoryEntry[]>;
  /** What agents changed via MCP, newest first; `before` from the previous page. */
  agentLog(before?: number): Promise<AgentLogPage>;
  /** Resolves with the server's answer (null when it has none). */
  flame(taskId: string, action: "start" | "stop"): Promise<FlameResult | null>;
  listTokens(): Promise<ApiToken[]>;
  createToken(name: string): Promise<CreatedToken>;
  revokeToken(id: string): Promise<void>;
  listOAuthClients(): Promise<OAuthClient[]>;
  revokeOAuthClient(id: string): Promise<void>;
  timingSettings(): Promise<TimingSettings>;
  updateTimingSettings(update: TimingSettingsUpdate): Promise<TimingSettings>;
  /** Removes the stored settings; the environment variables apply again. */
  resetTimingSettings(): Promise<TimingSettings>;
  checkTiming(): Promise<TimingCheck>;
  timingProjects(): Promise<TimingProject[]>;
  /** GitHub token for PR status (browser session only). */
  githubSettings(): Promise<GithubSettings>;
  updateGithubSettings(token: string): Promise<GithubSettings>;
  /** Removes the stored token; `ZUNDER_GITHUB_TOKEN` applies again. */
  resetGithubSettings(): Promise<GithubSettings>;
  checkGithub(): Promise<GithubCheck>;
  /** "Erst für dich": day clicked away and the task picked for a day. */
  focusSettings(): Promise<FocusSettings>;
  updateFocusSettings(update: FocusSettingsUpdate): Promise<FocusSettings>;
  /** Whether Jev is set up (browser and app). */
  jevStatus(): Promise<JevStatus>;
  /** Jev, the decision model for proposals. */
  jevSettings(): Promise<JevSettings>;
  updateJevSettings(update: JevSettingsUpdate): Promise<JevSettings>;
  /** Removes key, version and private areas; stored proposals stay. */
  resetJevSettings(): Promise<JevSettings>;
  /** Eval run: asks Jev about up to `limit` already sorted tasks, stores nothing. */
  evalJev(limit: number): Promise<JevEval>;
  /** The stored proposal for a task (null: none yet). */
  taskSuggestion(taskId: string): Promise<Suggestion | null>;
  /** Asks Jev for an open root task and stores the answer; 409 for tasks Jev may not see. */
  suggestTask(taskId: string): Promise<Suggestion>;
  /** Claude's proposals (ZUN-74): thresholds and follow rate (browser session only). */
  kiSettings(): Promise<KiSettings>;
  updateKiSettings(update: KiSettingsUpdate): Promise<KiSettings>;
  /** Claude's last goal proposal for a task (browser and app). */
  taskProposals(taskId: string): Promise<TaskProposals>;
  /** The entries of Claude's last plan for a day (browser and app). */
  dayProposals(date: string): Promise<DayProposals>;
  /** Status of linked GitHub PRs (browser and app). */
  prStatus(urls: string[]): Promise<PrStatuses>;
  /** Timing hours per goal for an ISO week (default: this week on the server; browser and app). */
  goalHours(week?: string): Promise<GoalHours>;
  /** r-worktime minutes per day from `from` to `to` (at most 62 days; browser and app). */
  dayHours(from: string, to: string): Promise<DayHours>;
  /** Fokus der Woche from Laterne, null unless it is the current week's (browser and app). */
  weekFocus(): Promise<WeekFocus | null>;
  calendarSettings(): Promise<CalendarSettings>;
  /** Creates the feed token; an existing one stops working. */
  createCalendarFeed(): Promise<CreatedCalendarFeed>;
  disableCalendarFeed(): Promise<CalendarSettings>;
  listDevices(): Promise<Device[]>;
  revokeDevice(id: string): Promise<void>;
  listIntakeChannels(): Promise<IntakeChannel[]>;
  createIntakeChannel(name: string, projectId: string): Promise<CreatedIntakeChannel>;
  revokeIntakeChannel(id: string): Promise<void>;
  /** Stores a pasted image on the server (`POST /api/files`); offline a NetworkError. */
  uploadFile(data: Blob): Promise<UploadedFile>;
  /**
   * A URL the page can show for a stored image (`/api/files/<id>`): the browser loads it
   * itself, the app fetches the bytes through IPC and hands out a blob URL.
   */
  fileSrc(url: string): Promise<string>;
  /**
   * An attachment of a question (screenshot or mockup) with its media type; 404 once the
   * question was answered (the server deletes it then), offline a NetworkError.
   */
  askAttachment(id: string): Promise<Blob>;
  logout(): Promise<void>;
}

/** Defensive read of a flame answer: anything unexpected counts as "no answer". */
export function asFlameResult(body: unknown): FlameResult | null {
  return body && typeof body === "object" && !Array.isArray(body) ? (body as FlameResult) : null;
}

/** CSRF header required by the server for cookie-authenticated, state-changing requests. */
export const CLIENT_HEADER = "X-Zunder-Client";

type FetchFn = typeof fetch;

export class HttpTransport implements SyncTransport, ApiClient {
  constructor(
    private readonly baseUrl = "",
    private readonly fetchFn: FetchFn = (...args) => fetch(...args),
  ) {}

  private request<T>(method: string, path: string, body?: unknown): Promise<T> {
    return body === undefined ? this.send(method, path) : this.send(method, path, { type: "application/json", body: JSON.stringify(body) });
  }

  private async send<T>(method: string, path: string, content?: { type: string; body: BodyInit }, blob = false): Promise<T> {
    let response: Response;
    try {
      response = await this.fetchFn(this.baseUrl + path, {
        method,
        credentials: "same-origin",
        // Contract 3.1 (CSRF): every API request of the web UI carries X-Zunder-Client: web.
        headers: content
          ? { Accept: "application/json", "Content-Type": content.type, [CLIENT_HEADER]: "web" }
          : { Accept: "application/json", [CLIENT_HEADER]: "web" },
        body: content?.body,
      });
    } catch (err) {
      throw new NetworkError(err instanceof Error ? err.message : String(err));
    }
    if (!response.ok) {
      let code = `http_${response.status}`;
      let message = `Serverfehler (${response.status}).`;
      try {
        const data = (await response.json()) as { error?: { code?: string; message?: string } };
        if (data.error?.code) code = data.error.code;
        if (data.error?.message) message = data.error.message;
      } catch {
        // Non-JSON error body: keep the generic message.
      }
      throw new HttpError(response.status, code, message);
    }
    if (blob) return (await response.blob()) as T;
    if (response.status === 204) return undefined as T;
    const text = await response.text();
    return (text ? JSON.parse(text) : undefined) as T;
  }

  snapshot(): Promise<Snapshot> {
    return this.request("GET", "/api/snapshot");
  }

  push(request: PushRequest): Promise<PushResponse> {
    return this.request("POST", "/api/sync/push", request);
  }

  pull(since: number, limit = 1000): Promise<PullResponse> {
    return this.request("GET", `/api/sync/pull?since=${since}&limit=${limit}`);
  }

  subscribe(handlers: SubscriptionHandlers): () => void {
    if (typeof EventSource === "undefined") {
      handlers.onConnection(false);
      return () => {};
    }
    const source = new EventSource(`${this.baseUrl}/api/sync/events`, { withCredentials: true });
    source.addEventListener("open", () => handlers.onConnection(true));
    source.addEventListener("error", () => handlers.onConnection(false));
    source.addEventListener("cursor", (event) => {
      const cursor = Number((event as MessageEvent<string>).data);
      if (Number.isFinite(cursor)) handlers.onCursor(cursor);
    });
    return () => source.close();
  }

  me(): Promise<Me> {
    return this.request("GET", "/api/me");
  }

  history(taskId: string): Promise<HistoryEntry[]> {
    return this.request<HistoryEntry[] | { entries: HistoryEntry[] }>("GET", `/api/tasks/${encodeURIComponent(taskId)}/history`).then(
      (data) => (Array.isArray(data) ? data : (data?.entries ?? [])),
    );
  }

  agentLog(before?: number): Promise<AgentLogPage> {
    return this.request<AgentLogPage>("GET", before === undefined ? "/api/agent-log" : `/api/agent-log?before=${before}`).then((data) => ({
      actions: Array.isArray(data?.actions) ? data.actions : [],
      next_before: typeof data?.next_before === "number" ? data.next_before : null,
    }));
  }

  async flame(taskId: string, action: "start" | "stop"): Promise<FlameResult | null> {
    return asFlameResult(await this.request<unknown>("POST", `/api/tasks/${encodeURIComponent(taskId)}/flame/${action}`));
  }

  listTokens(): Promise<ApiToken[]> {
    return this.request<ApiToken[] | { tokens: ApiToken[] }>("GET", "/api/tokens").then((data) =>
      Array.isArray(data) ? data : (data?.tokens ?? []),
    );
  }

  createToken(name: string): Promise<CreatedToken> {
    return this.request("POST", "/api/tokens", { name });
  }

  async revokeToken(id: string): Promise<void> {
    await this.request("DELETE", `/api/tokens/${encodeURIComponent(id)}`);
  }

  listOAuthClients(): Promise<OAuthClient[]> {
    return this.request<OAuthClient[] | { clients: OAuthClient[] }>("GET", "/api/oauth/clients").then((data) =>
      Array.isArray(data) ? data : (data?.clients ?? []),
    );
  }

  async revokeOAuthClient(id: string): Promise<void> {
    await this.request("DELETE", `/api/oauth/clients/${encodeURIComponent(id)}`);
  }

  timingSettings(): Promise<TimingSettings> {
    return this.request("GET", "/api/settings/timing");
  }

  updateTimingSettings(update: TimingSettingsUpdate): Promise<TimingSettings> {
    return this.request("PUT", "/api/settings/timing", update);
  }

  resetTimingSettings(): Promise<TimingSettings> {
    return this.request("DELETE", "/api/settings/timing");
  }

  checkTiming(): Promise<TimingCheck> {
    return this.request("POST", "/api/settings/timing/check");
  }

  timingProjects(): Promise<TimingProject[]> {
    return this.request("GET", "/api/settings/timing/projects");
  }

  githubSettings(): Promise<GithubSettings> {
    return this.request("GET", "/api/settings/github");
  }

  updateGithubSettings(token: string): Promise<GithubSettings> {
    return this.request("PUT", "/api/settings/github", { token });
  }

  resetGithubSettings(): Promise<GithubSettings> {
    return this.request("DELETE", "/api/settings/github");
  }

  checkGithub(): Promise<GithubCheck> {
    return this.request("POST", "/api/settings/github/check");
  }

  focusSettings(): Promise<FocusSettings> {
    return this.request("GET", "/api/settings/focus");
  }

  updateFocusSettings(update: FocusSettingsUpdate): Promise<FocusSettings> {
    return this.request("PUT", "/api/settings/focus", update);
  }

  jevStatus(): Promise<JevStatus> {
    return this.request("GET", "/api/jev");
  }

  jevSettings(): Promise<JevSettings> {
    return this.request("GET", "/api/settings/jev");
  }

  updateJevSettings(update: JevSettingsUpdate): Promise<JevSettings> {
    return this.request("PUT", "/api/settings/jev", update);
  }

  resetJevSettings(): Promise<JevSettings> {
    return this.request("DELETE", "/api/settings/jev");
  }

  evalJev(limit: number): Promise<JevEval> {
    return this.request("POST", "/api/settings/jev/eval", { limit });
  }

  taskSuggestion(taskId: string): Promise<Suggestion | null> {
    return this.request<Suggestion | null>("GET", `/api/tasks/${encodeURIComponent(taskId)}/suggestion`).then((s) => s ?? null);
  }

  suggestTask(taskId: string): Promise<Suggestion> {
    return this.request("POST", `/api/tasks/${encodeURIComponent(taskId)}/suggestion`);
  }

  kiSettings(): Promise<KiSettings> {
    return this.request("GET", "/api/settings/ki");
  }

  updateKiSettings(update: KiSettingsUpdate): Promise<KiSettings> {
    return this.request("PUT", "/api/settings/ki", update);
  }

  taskProposals(taskId: string): Promise<TaskProposals> {
    return this.request("GET", `/api/tasks/${encodeURIComponent(taskId)}/proposals`);
  }

  dayProposals(date: string): Promise<DayProposals> {
    return this.request("GET", `/api/today/proposals?date=${encodeURIComponent(date)}`);
  }

  prStatus(urls: string[]): Promise<PrStatuses> {
    return this.request("POST", "/api/pr-status", { urls });
  }

  goalHours(week?: string): Promise<GoalHours> {
    return this.request("GET", week ? `/api/goal-hours?week=${encodeURIComponent(week)}` : "/api/goal-hours");
  }

  dayHours(from: string, to: string): Promise<DayHours> {
    return this.request("GET", `/api/day-hours?from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}`);
  }

  weekFocus(): Promise<WeekFocus | null> {
    return this.request<WeekFocus | null>("GET", "/api/week-focus").then((f) => f ?? null);
  }

  calendarSettings(): Promise<CalendarSettings> {
    return this.request("GET", "/api/settings/calendar");
  }

  createCalendarFeed(): Promise<CreatedCalendarFeed> {
    return this.request("POST", "/api/settings/calendar");
  }

  disableCalendarFeed(): Promise<CalendarSettings> {
    return this.request("DELETE", "/api/settings/calendar");
  }

  listDevices(): Promise<Device[]> {
    return this.request<Device[]>("GET", "/api/devices").then((data) => (Array.isArray(data) ? data : []));
  }

  async revokeDevice(id: string): Promise<void> {
    await this.request("DELETE", `/api/devices/${encodeURIComponent(id)}`);
  }

  listIntakeChannels(): Promise<IntakeChannel[]> {
    return this.request<IntakeChannel[]>("GET", "/api/intake/channels").then((data) => (Array.isArray(data) ? data : []));
  }

  createIntakeChannel(name: string, projectId: string): Promise<CreatedIntakeChannel> {
    return this.request("POST", "/api/intake/channels", { name, project_id: projectId });
  }

  async revokeIntakeChannel(id: string): Promise<void> {
    await this.request("DELETE", `/api/intake/channels/${encodeURIComponent(id)}`);
  }

  uploadFile(data: Blob): Promise<UploadedFile> {
    // The server tells the type from the bytes; the header only describes the body.
    return this.send("POST", "/api/files", { type: data.type || "application/octet-stream", body: data });
  }

  askAttachment(id: string): Promise<Blob> {
    return this.send("GET", `/api/ask-attachments/${encodeURIComponent(id)}`, undefined, true);
  }

  fileSrc(url: string): Promise<string> {
    // Same origin: the browser loads (and caches) it with the session cookie.
    return Promise.resolve(this.baseUrl + url);
  }

  async logout(): Promise<void> {
    await this.request("POST", "/auth/logout");
  }
}
