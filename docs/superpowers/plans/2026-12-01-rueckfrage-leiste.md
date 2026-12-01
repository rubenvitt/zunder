# Rückfrage-Leiste „Wartet auf dich“ Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Die Board-Spalte „Rückfrage“ weicht einer Leiste „Wartet auf dich“ über dem Board; Agenten liefern beim Wechsel auf `feedback` eine Kurzfassung und optional ihren Chat-Link, und warten per eng zugeschnittenem Warte-Token ohne Modell-Tokens auf die Antwort.

**Architecture:** Zwei neue Task-Felder (`session_url`, `ask_summary`) laufen feldweise durch Kern und Web-Sync wie `pr_url`. Der Server erzwingt die Kurzfassung beim Eintritt in `feedback` (MCP) und stellt dann einen Warte-Token aus (eigene Tabelle, Muster der Intake-Kanäle), mit dem ein `curl` im Hintergrund per Long-Poll auf `/ask/v1/answer` wartet. Die Web-UI zeigt `feedback`-Karten in „In Arbeit“ und listet alle offenen Rückfragen in einer Leiste im `Board`.

**Tech Stack:** Rust (zunder-core, zunder-server mit axum, rusqlite), SolidJS/TypeScript (web), vitest, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-01-rueckfrage-leiste-design.md`

## Global Constraints

- Commits als Conventional Commits, Beschreibung auf Deutsch (`CLAUDE.md`); Bereiche `core`, `server`, `web`.
- Nutzertexte (Fehlermeldungen, UI) auf Deutsch, typografische Anführungszeichen „…“.
- `ask_summary`: eine Zeile, nicht leer, höchstens 120 Zeichen.
- `session_url`: http(s)-URL (Shape wie `pr_url`).
- Warte-Token: gleitend 3 Std. ab letzter Verwendung, harte Obergrenze 7 Tage ab Ausstellung; nur Hash gespeichert; taucht nicht in `/api/tokens` auf; wird von `/api` und `/mcp` nie akzeptiert.
- Long-Poll: `wait` höchstens 300 s (Standard 300), endet beim Shutdown wie `/api/sync/events`.
- Die vollständige Frage bleibt der Kommentar; nichts ersetzt oder kürzt ihn.
- Qualitätsschranken aus `docs/entwicklung.md`: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, in `web/`: `npm run typecheck`, `npm test`, `npm run build`.

## Abweichung vom Spec (Umsetzer-Entscheidung, im Spec nachziehen)

Der Endpunkt liegt nicht unter `/api/tasks/{id}/answer`, sondern unter `GET /ask/v1/answer?wait=<s>` außerhalb von `/api`: `/api` akzeptiert nur Sitzungen und API-Tokens, und eng zugeschnittene Tokens bekommen wie beim Intake (`/intake/v1/…`) eine eigene Route. Die Aufgabe ergibt sich aus dem Token, nicht aus dem Pfad. Task 3 passt den Spec-Abschnitt an.

## Review Focus

- Ziehen einer Rückfrage-Karte innerhalb „In Arbeit“ (Umsortieren) darf den Status `feedback` nicht ändern; Ziehen in eine andere Spalte schon. → Test in Task 4.
- Ein Agent ruft `update_task` mit `status: feedback` auf eine Aufgabe, die schon `feedback` ist (z. B. nur um `ask_summary` zu ändern): keine Pflicht-Ablehnung, kein zweiter Token nötig, aber erlaubt. → Test in Task 2.
- Die Antwort kommt, während eine Long-Poll-Anfrage wartet (nicht erst bei der nächsten): Antwort sofort `200`. → Test in Task 3.
- Aufgabe wird während des Wartens gelöscht oder geschlossen: gelöscht → `410`, geschlossen (`done`/`dropped`) → `200` mit dem Status. → Tests in Task 3.
- Rückfrage in einer Unteraufgabe ohne eigene `session_url`: Leiste nimmt die URL der nächsten Vorfahrin. → Test in Task 5.

---

### Task 1: Felder `session_url` und `ask_summary` im Sync-Vertrag (Kern + Web)

**Files:**
- Modify: `crates/zunder-core/src/model.rs` (Feldkonstanten ~Z. 60–100, Feldliste ~Z. 125–160, `Task` ~Z. 940, Shapes ~Z. 1075 und ~Z. 1140–1240, Tests ~Z. 2060)
- Modify: `crates/zunder-core/src/state.rs:295` (Task-Ansicht), `crates/zunder-core/src/builder.rs:104,251`
- Modify: `crates/zunder-core/tests/vectors/24-validierung-werte.json`
- Modify: `web/src/sync/types.ts` (Feldliste ~Z. 118, `Task` ~Z. 215), `web/src/sync/model.ts:159`, `web/src/sync/validate.ts` (~Z. 206, ~Z. 261, Shape-Prüfung ~Z. 281)
- Test: `crates/zunder-core/src/model.rs` (bestehendes Testmodul), `web/test/validate.test.ts`

**Interfaces:**
- Produces: Rust `fields::task::SESSION_URL = "session_url"`, `fields::task::ASK_SUMMARY = "ask_summary"`; `Task { session_url: Option<String>, ask_summary: Option<String> }`; `pub const MAX_ASK_SUMMARY_CHARS: usize = 120`; neue `Shape::Summary`. TS `Task.session_url: string | null`, `Task.ask_summary: string | null`; Shape-Code `"summary"`.

- [ ] **Step 1: Failing Tests schreiben.** Im Testmodul von `model.rs` (bei `repo_and_urls`) ergänzen:
  ```rust
  #[test]
  fn session_url_and_ask_summary() {
      ok(EntityKind::Task, "session_url", json!("https://claude.ai/code/session_01abc"));
      bad(EntityKind::Task, "session_url", json!("claude.ai/code/session_01abc"));
      ok(EntityKind::Task, "ask_summary", json!("Postgres oder SQLite für den Cache?"));
      ok(EntityKind::Task, "ask_summary", json!("a".repeat(MAX_ASK_SUMMARY_CHARS)));
      bad(EntityKind::Task, "ask_summary", json!("a".repeat(MAX_ASK_SUMMARY_CHARS + 1)));
      bad(EntityKind::Task, "ask_summary", json!("   "));
      bad(EntityKind::Task, "ask_summary", json!("Zeile eins\nZeile zwei"));
  }
  ```
  In `24-validierung-werte.json` dieselben Fälle als Vektoren ergänzen (gültig/ungültig, Format der vorhandenen Einträge übernehmen), damit Rust und Web sie beide prüfen.
- [ ] **Step 2: Laufen lassen, Fehlschlag sehen.** `cargo test -p zunder-core session_url_and_ask_summary` → FAIL (unbekanntes Feld). `cd web && npm test` → Vektor-Test FAIL.
- [ ] **Step 3: Kern umsetzen.** Konstanten, Feldliste, `Task`-Felder, `state.rs` (`self.string(f::SESSION_URL)` usw.), Builder-Feld und -Eintrag wie `pr_url`. Shapes: `t::SESSION_URL => Shape::HttpUrl`, `t::ASK_SUMMARY => Shape::Summary`. `Shape::Summary`: Text, nach Trim nicht leer, kein `\n`/`\r`, höchstens `MAX_ASK_SUMMARY_CHARS` Zeichen; Meldungen nach dem Muster von `Shape::Title` („„{field}“ darf höchstens 120 Zeichen lang sein.“, „„{field}“ muss eine Zeile sein.“).
- [ ] **Step 4: Web umsetzen.** Feldliste, `Task`-Typ, `model.ts` mit `str(value(e, …))`, `validate.ts`: `session_url: "http_url"`, `ask_summary: "summary"`, Shape `"summary"` mit denselben Regeln und Meldungen; Feldnamen `session_url: "Chat-Link (http(s)-URL)"`, `ask_summary: "Kurzfassung der Rückfrage (eine Zeile, höchstens 120 Zeichen)"`. Alle Stellen, die ein `Task`-Literal bauen (Tests, `e2e/mock-server.ts`), um die zwei Felder ergänzen, bis `npm run typecheck` grün ist.
- [ ] **Step 5: Tests grün.** `cargo test -p zunder-core` → PASS; `cd web && npm run typecheck && npm test` → PASS.
- [ ] **Step 6: Commit.** `feat(core): Felder session_url und ask_summary an Aufgaben`

### Task 2: MCP – Kurzfassung erzwingen, `session_url` annehmen

**Files:**
- Modify: `crates/zunder-server/src/mcp/tools.rs` (`TASK_FIELDS` Z. 42, `create_task` Z. 871, `update_task` Z. 1017, `claim_task` Z. 1363)
- Modify: `crates/zunder-server/src/mcp/schema.rs` (`task_fields` ~Z. 330–365, `claim_task` ~Z. 796)
- Modify: `crates/zunder-server/src/mcp/mod.rs` (Anleitung ~Z. 75–80)
- Modify: `crates/zunder-server/src/views.rs` (`TaskView` ~Z. 120, ~Z. 315)
- Modify: `crates/zunder-server/tests/snapshots/mcp_tools.json`
- Test: `crates/zunder-server/tests/mcp.rs` (`feedback_is_a_dev_status` Z. 561, Epic-Test ~Z. 2010)

**Interfaces:**
- Consumes: `ft::SESSION_URL`, `ft::ASK_SUMMARY` aus Task 1.
- Produces: `fn refuse_feedback_without_summary(task: Option<&zunder_core::Task>, fields: &[(&'static str, Value)]) -> AppResult<()>` mit Fehlercode `"ask_summary_missing"`; `fn enters_feedback(task: Option<&zunder_core::Task>, fields: &[(&'static str, Value)]) -> bool` (Status `feedback` gesetzt und vorher nicht `feedback`; `None` = neue Aufgabe). `TaskView` mit `session_url`, `ask_summary`.

- [ ] **Step 1: Failing Tests.** In `mcp.rs`:
  - `feedback_needs_a_summary`: `update_task {status: feedback}` ohne `ask_summary` → `mcp_err` Code `ask_summary_missing`, Meldung enthält „ask_summary“; Aufgabe bleibt `open`. Mit `ask_summary: "Postgres oder SQLite?"` → ok, `task.ask_summary` gesetzt. Danach erneut `update_task {status: feedback}` ohne `ask_summary` auf die schon wartende Aufgabe → ok (Review Focus). `create_task` mit `status: feedback` ohne Kurzfassung im Dev-Projekt → `ask_summary_missing`.
  - `session_url_on_claim_and_update`: `claim_task {agent, session_url: "https://claude.ai/code/session_x"}` → `task.session_url` gesetzt; `update_task {session_url: null}` leert; `claim_task` mit `session_url: "kein-link"` → Fehler (Shape).
  - Bestehende Tests, die `feedback` ohne Kurzfassung setzen (Z. 576, ~Z. 2016), um `ask_summary` ergänzen.
- [ ] **Step 2: Fehlschlag sehen.** `cargo test -p zunder-server --test mcp feedback_needs_a_summary session_url_on_claim_and_update` → FAIL.
- [ ] **Step 3: Umsetzen.** `ft::SESSION_URL`, `ft::ASK_SUMMARY` in `TASK_FIELDS`. In `update_task` innerhalb des `commit_atomic`-Closures nach `refuse_close_with_open_subtasks` `refuse_feedback_without_summary(Some(&task), &fields)?`; in `create_task` entsprechend mit `None`. Meldung: „Rückfrage braucht eine Kurzfassung (ask_summary, eine Zeile, höchstens 120 Zeichen). Die vollständige Frage vorher als Kommentar stellen (add_comment). Es wurde nichts geändert.“ `claim_task`: optionaler Parameter `session_url`, bei Angabe `batch.set_task(id, ft::SESSION_URL, …)` im selben Batch. Schema: `session_url` („Link zum laufenden Chat des Agenten (http/https), z. B. https://claude.ai/code/session_…. Setzen, wenn der Agent eine teilbare Chat-URL hat.“), `ask_summary` („Kurzfassung der offenen Rückfrage, eine Zeile, höchstens 120 Zeichen. Pflicht, wenn status auf feedback wechselt; ersetzt nie die Frage im Kommentar.“). Anleitung in `mod.rs`: Ablauf Frage als Kommentar → `update_task` mit `status: feedback` und `ask_summary`; `session_url` bei `claim_task`. `TaskView` um beide Felder erweitern.
- [ ] **Step 4: Snapshot und Tests.** Snapshot nach dem im Testfile beschriebenen Weg aktualisieren, Diff sichten (nur die neuen Felder/Texte). `cargo test -p zunder-server` → PASS.
- [ ] **Step 5: Commit.** `feat(server): Rückfrage verlangt Kurzfassung, Chat-Link per MCP`

### Task 3: Warte-Token und Long-Poll `/ask/v1/answer`

**Files:**
- Create: `crates/zunder-server/migrations/0012_answer_tokens.sql`
- Create: `crates/zunder-server/src/answer.rs` (Token ausstellen/prüfen/entwerten, Antwort bestimmen)
- Create: `crates/zunder-server/src/http/ask.rs` (Route, Long-Poll)
- Modify: `crates/zunder-server/src/db.rs` (Migration registrieren Z. 20–31; Zeilen-Funktionen nach Muster `insert_intake_channel`/`find_intake_channel_by_hash`)
- Modify: `crates/zunder-server/src/http/mod.rs` (Router: `.merge(ask::routes(app.clone()))` wie Intake), `crates/zunder-server/src/lib.rs`, `crates/zunder-server/src/auth/mod.rs` (`new_answer_token()` mit Präfix `za_`)
- Modify: `crates/zunder-server/src/error.rs` (`AppError::Gone(String)` → 410, Code `gone`)
- Modify: `crates/zunder-server/src/mcp/tools.rs` (`call`/`dispatch` mit `user_id`, `update_task`/`create_task` hängen `answer_wait` an), `crates/zunder-server/src/mcp/mod.rs` (Anleitung: `command` im Hintergrund starten, Zug beenden)
- Modify: `docs/superpowers/specs/2026-12-01-rueckfrage-leiste-design.md` (Pfad des Endpunkts)
- Test: `crates/zunder-server/tests/answer.rs`

**Interfaces:**
- Consumes: `enters_feedback` aus Task 2; `App::subscribe()`, `App::shutdown_token()`, `auth::sha256_hex`, `State::comments_of`.
- Produces:
  - Tabelle `answer_tokens(id TEXT PK, user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE, task_id TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, last_used_at INTEGER, revoked_at INTEGER)`, Index auf `task_id`; `IF NOT EXISTS` wie 0007.
  - `pub const ANSWER_IDLE_MS: i64 = 3 * 60 * 60 * 1000; pub const ANSWER_MAX_MS: i64 = 7 * 24 * 60 * 60 * 1000; pub const MAX_WAIT_SECS: u64 = 300;`
  - `App::issue_answer_token(&self, user_id: Uuid, task_id: Id) -> AppResult<AnswerWait>` – entwertet frühere aktive Tokens derselben Aufgabe, stellt neuen aus.
  - `#[derive(Serialize)] pub struct AnswerWait { url: String, token: String, expires_at: String, command: String }` – `url` = `ZUNDER_PUBLIC_URL` + `/ask/v1/answer`.
  - `App::authenticate_answer(&self, raw: &str) -> AppResult<Option<AnswerGrant>>` (`AnswerGrant { id: Uuid, task_id: Id }`): gültig, wenn nicht entwertet, `now < expires_at` und `now < created_at + ANSWER_MAX_MS`; verlängert `expires_at = min(now + ANSWER_IDLE_MS, created_at + ANSWER_MAX_MS)` und setzt `last_used_at`.
  - `pub fn answer_of(state: &State, task_id: Id) -> Option<AnswerState>`; `AnswerState::Waiting` | `AnswerState::Done { status: TaskStatus, answer: Vec<CommentView> }` | `None` bei gelöschter Aufgabe. `answer` = Kommentare ohne `author` nach dem letzten Kommentar mit `author` (wie `pendingQuestion` in `web/src/sync/feedback.ts`).

- [ ] **Step 1: Failing Tests** in `tests/answer.rs` (Helfer aus `tests/common`):
  - `feedback_returns_answer_wait`: `update_task` auf `feedback` mit Kurzfassung → Ergebnis hat `answer_wait.url` endend auf `/ask/v1/answer`, `token` beginnt mit `za_`, `command` enthält die URL. Ein zweiter Eintritt (zurück auf `in_progress`, erneut `feedback`) liefert einen neuen Token; der alte gibt `410`.
  - `answer_wait_times_out_with_204`: `GET /ask/v1/answer?wait=1` mit Token → `204`.
  - `answer_arrives_while_waiting`: Anfrage mit `wait=30` starten (spawn), danach per Sync-Push Kommentar ohne Autor plus `status: in_progress` → Anfrage endet mit `200`, `{"status":"in_progress","answer":[{"body": …}]}` innerhalb von 5 s. Danach gleicher Token → `410`.
  - `answer_after_close_or_delete`: Aufgabe `done` → `200` mit `status: "done"`; gelöschte Aufgabe → `410`.
  - `answer_token_is_scoped`: Warte-Token an `/api/me` und `/mcp` → `401`; API-Token an `/ask/v1/answer` → `401`; ohne Header → `401`; `wait=9999` wird auf 300 begrenzt (Prüfung über Antwortheader oder Unit-Test der Begrenzung).
  - `answer_token_slides_and_caps`: Unit-Tests in `answer.rs` für die Ablaufberechnung mit fester Uhr: Nutzung nach 2 Std. verlängert auf +3 Std.; Nutzung nach 3 Std. 1 Min. ohne Zwischennutzung → ungültig; nie über `created_at + 7 Tage`.
- [ ] **Step 2: Fehlschlag sehen.** `cargo test -p zunder-server --test answer` → FAIL.
- [ ] **Step 3: Umsetzen.** Migration, DB-Funktionen, `answer.rs`, `AppError::Gone`. Route `GET /ask/v1/answer` mit eigener Middleware nach `http/intake.rs::require_channel` (nur `za_`-Tokens, nie loggen). Handler: `wait` parsen und auf `1..=MAX_WAIT_SECS` begrenzen; zuerst `subscribe()`, dann `answer_of` prüfen; bei `Waiting` auf Broadcast-Nachrichten, `tokio::time::sleep(wait)` und `shutdown_token().cancelled()` warten (`tokio::select!`) und nach jeder Nachricht erneut prüfen. `Done` → Token entwerten, `200`. Gelöscht → `410`. Zeitablauf → `204`. In `update_task`/`create_task`: wenn `enters_feedback` vor dem Commit galt, nach dem Commit `issue_answer_token(source-Nutzer, id)` und `result["answer_wait"]` setzen (sonst Feld weglassen). Die `user_id`: `tools::call` bekommt heute nur `Source`; einen Parameter `user_id: Uuid` ergänzen, in `mcp/mod.rs` (~Z. 248, dort ist `principal` vorhanden) `principal.user_id` übergeben und über `dispatch` an `create_task`/`update_task` durchreichen. `command`:
  ```sh
  f=$(mktemp); while :; do code=$(curl -sS -o "$f" -w '%{http_code}' -H 'Authorization: Bearer <token>' '<url>?wait=300'); case "$code" in 200|410) cat "$f"; echo; rm -f "$f"; exit 0;; 204) ;; *) sleep 15;; esac; done
  ```
  Anleitung in `mod.rs`: „Nach update_task auf feedback answer_wait.command im Hintergrund starten (Claude Code: Bash mit run_in_background) und den Zug beenden; endet der Befehl, steht die Antwort in seiner Ausgabe. Nach 2 Std. Abbruch einfach neu starten.“ Spec-Abschnitt „Warten auf die Antwort“ auf `/ask/v1/answer` umstellen.
- [ ] **Step 4: Tests grün.** `cargo test -p zunder-server` (inkl. Snapshot, falls die Anleitung im Snapshot steht) → PASS; `cargo clippy --workspace --all-targets -- -D warnings` → sauber.
- [ ] **Step 5: Commit.** `feat(server): Warte-Token und Long-Poll für Antworten auf Rückfragen`

### Task 4: Board mit 5 Spalten, Rückfrage in „In Arbeit“

**Files:**
- Modify: `web/src/labels.ts:250-252` (`boardStatuses`)
- Modify: `web/src/components/Board.tsx` (Spaltenzuordnung Z. 38–49, `boardColumns` Z. 54–57, `move` Z. 83–91, Spaltenkopf/`waiting` Z. 136–162, Karte Z. 260–290)
- Modify: `web/src/styles.css` (Spalten-`waiting`-Stile entfernen, Karten-Marker)
- Create: `web/src/components/board-columns.ts` (reine Funktionen, testbar)
- Test: `web/test/board-columns.test.ts`, `web/e2e/board.spec.ts`

**Interfaces:**
- Produces: `export function columnOf(status: TaskStatus): TaskStatus` (`feedback` → `in_progress`, sonst unverändert); `export function statusAfterMove(current: TaskStatus, column: TaskStatus): TaskStatus` (Rückfrage bleibt `feedback`, wenn `column === "in_progress"`, sonst `column`).

- [ ] **Step 1: Failing Tests.** `board-columns.test.ts`: `columnOf("feedback") === "in_progress"`, `columnOf("review") === "review"`; `statusAfterMove("feedback", "in_progress") === "feedback"`, `statusAfterMove("feedback", "review") === "review"`, `statusAfterMove("open", "in_progress") === "in_progress"`; `boardStatuses(true)` gleich `["open","in_progress","review","blocked","done"]`. E2E in `board.spec.ts`: Dev-Board hat 5 Spaltenköpfe ohne „Rückfrage“; eine `feedback`-Karte liegt in `[data-status="in_progress"]` mit Klasse `asking` und Etikett „Rückfrage“; Umsortieren per Tastatur (Shift+J) lässt den Status `feedback` (Review Focus); Shift+L verschiebt nach Review.
- [ ] **Step 2: Fehlschlag sehen.** `cd web && npx vitest run test/board-columns.test.ts` → FAIL.
- [ ] **Step 3: Umsetzen.** `boardStatuses(true)` ohne `feedback`. `columns`-Memo nutzt `columnOf(t.status)`. `move` übergibt `statusAfterMove(task.status, status)` an `placeTask`. `boardColumns` und `waiting`-Klasse/Titel der Spalte entfernen; Board bekommt wieder eine einheitliche Spaltenbreite. Karte: `FeedbackQuote` entfällt; statt dessen kleines Etikett „Rückfrage“ (Icon `comment`) in `card-top`, Klasse `asking` bleibt für den Akzent. „Rückfrage in …“ auf Elternkarten bleibt.
- [ ] **Step 4: Tests grün.** `npm run typecheck && npm test` → PASS; betroffene E2E (`npx playwright test e2e/board.spec.ts` gegen Mock) → PASS.
- [ ] **Step 5: Commit.** `feat(web): Rückfrage-Karten in „In Arbeit“ statt eigener Spalte`

### Task 5: Leiste „Wartet auf dich“ und Detail

**Files:**
- Create: `web/src/components/AskBar.tsx`
- Modify: `web/src/sync/feedback.ts` (reine Auswahlfunktionen), `web/src/components/Board.tsx` (Leiste oberhalb der Spalten rendern), `web/src/components/Feedback.tsx` (`FeedbackPanel`; `FeedbackQuote` löschen, falls nach Task 4 unbenutzt), `web/src/components/TaskDetail.tsx` (~Z. 281, ~Z. 650–676: Feld „Chat-Link“), `web/src/styles.css`
- Test: `web/test/feedback.test.ts`, `web/e2e/feedback.spec.ts`

**Interfaces:**
- Consumes: `Task.session_url`, `Task.ask_summary` (Task 1); `pendingQuestion`, `cardExcerpt` (bestehend); `taskIndex().descendantsOf`, `compareHlc`.
- Produces:
  - `export function askEntries(roots: readonly Task[], descendantsOf: (id: string) => Task[]): Task[]` – alle nicht gelöschten Aufgaben mit `status === "feedback"` unter und einschließlich `roots`, älteste Statusänderung zuerst (`status_hlc`, dann `compareTasks`), ohne Duplikate.
  - `export function sessionUrlOf(task: Task, parentOf: (t: Task) => Task | undefined): string | null` – eigene `session_url`, sonst die der nächsten Vorfahrin, sonst `null`.
  - `export function askHeadline(task: Task, comments: readonly Comment[]): string` – `ask_summary`, sonst einzeiliger `cardExcerpt` der Frage (erste Zeile), sonst „Wartet auf dich“.
  - `export const ASK_BAR_FOLD = 3;` (ab 4 Einträgen 3 + „n weitere“).

- [ ] **Step 1: Failing Unit-Tests** in `feedback.test.ts`: `askEntries` findet Wurzel- und Unteraufgaben in `feedback`, ignoriert gelöschte und andere Status, sortiert nach `status_hlc`; `sessionUrlOf` nimmt eigene URL, sonst Elternkette, sonst `null` (Review Focus); `askHeadline` bevorzugt `ask_summary`, fällt auf die erste Zeile der Frage zurück, dann auf „Wartet auf dich“.
- [ ] **Step 2: Fehlschlag sehen.** `npx vitest run test/feedback.test.ts` → FAIL.
- [ ] **Step 3: Funktionen umsetzen**, Tests grün.
- [ ] **Step 4: Leiste und Detail bauen.** `AskBar` (`props: { tasks: Task[]; showProject?: boolean }`) rendert nichts bei leerer Liste; sonst `<section class="ask-bar" aria-label="Wartet auf dich">` mit Kopf „Wartet auf dich · n“ und je Eintrag: Kennung (`RefButton`), `askHeadline`, Projektname bei `showProject`, Alter („seit 2 Std.“ aus `status_hlc`), Knopf „Chat ↗“ (`<a target="_blank" rel="noopener">`, nur mit `sessionUrlOf` und `safeHref`), beantwortete (`pendingQuestion(...).answered`) mit Klasse `answered`. Klick auf den Eintrag: `setSelectedId` + `setDetailId`. Faltung nach `ASK_BAR_FOLD` mit „n weitere“/„Weniger“. Mobil (bestehender Breakpoint in `styles.css`): Einträge untereinander, „Chat ↗“ als Symbolknopf mit `aria-label="Chat öffnen"`. `Board` rendert `<AskBar tasks={askEntries(props.tasks, …)} showProject={props.devDetails} />` über dem Spalten-Grid (Wrapper so, dass `--board-cols` am Grid bleibt). `FeedbackPanel`: Überschrift = `ask_summary`, falls gesetzt (sonst wie bisher); Knopf „Im Chat antworten ↗“ bei vorhandener `sessionUrlOf`. Detail: Feld „Chat-Link“ im Dev-Block neben PR-Link (`TextField type="url"`, `set({ session_url: v.trim() || null })`, Link-Knopf bei `safeHref`), `showDev` berücksichtigt `session_url`.
- [ ] **Step 5: E2E anpassen** (`feedback.spec.ts`): Seeder-Aufgabe mit `ask_summary` und `session_url`; Leiste sichtbar mit Kurzfassung, „Chat ↗“ hat `href` der URL; Unteraufgabe ohne URL zeigt die der Elternaufgabe; Klick öffnet Detail mit Antwortfeld; nach „Antworten und zurückgeben“ verschwindet der Eintrag, und ohne Rückfragen ist `.ask-bar` nicht im DOM. Bisherige Prüfungen auf die Spalte entfernen.
- [ ] **Step 6: Alles grün.** `npm run typecheck && npm test && npm run build`; `npx playwright test e2e/feedback.spec.ts e2e/board.spec.ts` → PASS.
- [ ] **Step 7: Commit.** `feat(web): Leiste „Wartet auf dich“ mit Kurzfassung und Chat-Link`

### Task 6: Doku und Gesamtprüfung

**Files:**
- Modify: `docs/umstieg.md` (~Z. 185–200), `docs/superpowers/specs/2026-10-11-zunder-design.md` (Status-/Feldabschnitt), ggf. `README.md` (falls Board-Spalten beschrieben)

- [ ] **Step 1: Doku nachziehen.** Rückfrage-Ablauf für Agenten: Frage als Kommentar → `update_task` mit `status: feedback`, `ask_summary` → `answer_wait.command` im Hintergrund; `session_url` bei `claim_task`; Cloud-Umgebung braucht den Zunder-Host in den erlaubten Hosts. Board: 5 Spalten plus Leiste.
- [ ] **Step 2: Gesamtprüfung.** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; in `web/`: `npm run typecheck && npm test && npm run build && npm run e2e` → alles PASS.
- [ ] **Step 3: Commit.** `docs: Rückfrage-Leiste und Warte-Token beschrieben`
