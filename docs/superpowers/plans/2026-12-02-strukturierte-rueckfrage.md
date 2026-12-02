# Strukturierte Rückfrage Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rückfragen kommen strukturiert (Fragen mit Optionen, Freigaben mit Entwurf und Einzel-Entscheidungen) und werden im Detail per Formular mit einem Hauptknopf beantwortet.

**Architecture:** Zwei neue optionale Kommentar-Felder `ask` und `answers` (JSON) laufen feldweise durch Kern und Web-Sync, validiert in `zunder_core::ask` bzw. `web/src/sync/ask.ts`. Der MCP-Server nimmt `questions`/`approval`/`context` beim Eintritt in `feedback` an und schreibt den Frage-Kommentar atomar mit lesbarem Markdown. Das Web baut aus `ask` ein Formular, schreibt `answers` plus lesbaren Text als Kommentar und gibt die Aufgabe zurück; der Warte-Endpunkt liefert `answers` mit.

**Tech Stack:** Rust (zunder-core, zunder-server/axum), SolidJS/TS, vitest, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-01-strukturierte-rueckfrage-design.md`

## Global Constraints

- Conventional Commits, Beschreibung Deutsch; Bereiche `core`, `server`, `web`.
- UI-/Fehlertexte Deutsch, typografische Anführungszeichen „…“.
- `ask`: `kind` `"questions"` (Standard) | `"approval"`; 1–4 `questions` (Pflicht bei `questions`, optional bei `approval`), je `question` ≤ 300, `header` ≤ 24 (optional), 2–6 `options` mit `label` ≤ 60 (je Frage eindeutig) und `description` ≤ 200 (optional), `recommended` gültiger Index (optional), `multi` bool (Standard false).
- `approval`: `document` Pflicht mit `title` (≤ 120) und `markdown` (≤ 200 000) und/oder `url` (http(s)); `decisions` 0–12 je `text` ≤ 300; `notes` 0–6 je ≤ 300. `context` (Markdown) ≤ 20 000, optional, in `ask.context`.
- `answers`: `ask_comment_id`; `answers[]` je Frage in Reihenfolge mit `selected` (Labels, bei `multi: false` höchstens eins) und/oder `other` (≤ 2000), mindestens eins davon; bei Freigaben `verdict` `"approved" | "changes"`, `decisions[]` je `{ ok, note? }` (note ≤ 2000, Pflicht bei `ok: false`), optional `note` ≤ 2000; `approved` verlangt alle `ok: true`.
- Empfohlene Option ist im Formular vorausgewählt; Entscheidungen starten auf „passt“.
- Rückfragen ohne `ask` bleiben beantwortbar (Text + ein Knopf „Antworten“).
- Qualitätsschranken aus `docs/entwicklung.md`.

## Review Focus

- Antwort-Kommentar mit `answers` zu einer Frage, deren Labels Sonderzeichen/Markdown enthalten (`*`, `|`, Zeilenumbruch in `other`): lesbarer Text bleibt korrekt formatiert. → Test in Task 3.
- Agent schickt `questions` und zusätzlich `ask_summary`: die Kurzfassung des Agenten gewinnt; ohne Kurzfassung die erste Frage (gekürzt auf 120) bzw. „Entwurf freigeben: <title>“. → Test in Task 2.
- Freigabe mit 0 Entscheidungen: „Freigeben“ sofort aktiv, „Änderungen anfordern“ verlangt Anmerkung. → Test in Task 3.
- Eine zweite Rückfrage auf derselben Aufgabe: das Panel nimmt den jüngsten Frage-Kommentar, nicht den älteren (bereits beantworteten). → Test in Task 4.
- Sehr langer Entwurf (≈ 200 000 Zeichen): MCP-Aufruf unter 1 MiB, Lese-Ansicht scrollt, Panel bleibt kompakt. → Test in Task 2 (Grenze) und Task 4 (Ansicht).

---

### Task 1: Kommentar-Felder `ask` und `answers` im Sync-Vertrag

**Files:**
- Create: `crates/zunder-core/src/ask.rs`, `web/src/sync/ask.ts`
- Modify: `crates/zunder-core/src/model.rs` (`fields::comment` ~Z. 166, Shapes ~Z. 1179, `Comment` ~Z. 1006), `crates/zunder-core/src/state.rs` (`to_comment`), `crates/zunder-core/src/lib.rs`, `web/src/sync/types.ts` (`Comment` ~Z. 261), `web/src/sync/model.ts` (`toComment` ~Z. 219), `web/src/sync/validate.ts`, `crates/zunder-core/tests/vectors/` (neuer Vektor `NN-kommentar-ask.json` nach Muster von `24-validierung-werte.json`), `web/e2e/mock-server.ts` (Feldliste)
- Test: Testmodul in `ask.rs`, `web/test/ask.test.ts`

**Interfaces:**
- Produces (Rust): `fields::comment::ASK = "ask"`, `fields::comment::ANSWERS = "answers"`; `Comment { ask: Option<Value>, answers: Option<Value> }`; in `ask.rs`: `pub fn validate_ask(v: &Value) -> Result<(), String>`, `pub fn validate_answers(v: &Value) -> Result<(), String>`, serde-Typen `Ask`, `AskQuestion`, `AskOption`, `AskDocument`, `AskDecision`, `AskKind` (`Questions`/`Approval`), Konstanten der Grenzen aus Global Constraints; `Shape::Ask`, `Shape::Answers`.
- Produces (TS): `Comment.ask: Ask | null`, `Comment.answers: Answers | null`; in `ask.ts`: Typen `Ask`, `AskQuestion`, `AskOption`, `AskDocument`, `Answers`, `QuestionAnswer`, `DecisionAnswer`; `parseAsk(v: JsonValue | undefined): Ask | null`, `parseAnswers(...): Answers | null`, `validateAsk(v: JsonValue): string | null`, `validateAnswers(v: JsonValue): string | null` (deutsche Meldung oder null); Shape-Codes `"ask"`, `"answers"`.

- [ ] **Step 1: Failing Tests.** Rust (`ask.rs`) und TS (`ask.test.ts`) mit denselben Fällen: gültige Frage (2 Optionen, recommended 0); gültige Freigabe (document.markdown, 4 decisions, 1 note, ohne questions); ungültig: 0 Fragen bei `questions`, 5 Fragen, 1 Option, 7 Optionen, doppeltes Label, `recommended: 2` bei 2 Optionen, label 61 Zeichen, Freigabe ohne document, document ohne markdown und url, url `ftp://…`, 13 decisions, `kind: "x"`. Answers gültig: selected ein Label; other allein; Freigabe `approved` mit allen ok; ungültig: weder selected noch other, `approved` mit einem `ok: false`, `ok: false` ohne note, `verdict: "x"`. Dieselben Fälle als Vektor-Datei (gültige/abgelehnte Ops).
- [ ] **Step 2: Fehlschlag sehen.** `cargo test -p zunder-core ask` → FAIL; `cd web && npx vitest run test/ask.test.ts` → FAIL.
- [ ] **Step 3: Umsetzen.** Validierung in Rust via serde mit `deny_unknown_fields` + Grenzprüfungen; Meldungen deutsch („„ask“: höchstens 4 Fragen.“ usw.). TS spiegelbildlich, Längen in Code-Points wie `title`. Felder in Feldliste, Shapes, `to_comment`/`toComment`, Validate-Tabellen inkl. Feldnamen („Strukturierte Rückfrage“, „Strukturierte Antwort“).
- [ ] **Step 4: Grün.** `cargo test -p zunder-core`, `cd web && npm run typecheck && npm test`; `cargo build -p zunder-server --tests` kompiliert.
- [ ] **Step 5: Commit.** `feat(core): strukturierte Rückfragen und Antworten an Kommentaren`

### Task 2: MCP – `questions`, `approval`, `context`

**Files:**
- Create: `crates/zunder-server/src/ask_text.rs` (lesbarer Markdown-Text)
- Modify: `crates/zunder-server/src/mcp/tools.rs` (`create_task` ~Z. 881, `update_task` ~Z. 1060, `require_ask_summary` ~Z. 1325, `add_comment`/`default_author` ~Z. 1580–1620), `crates/zunder-server/src/mcp/schema.rs` (`task_fields`), `crates/zunder-server/src/mcp/mod.rs` (Anleitung), `crates/zunder-server/src/views.rs` (`CommentView` ~Z. 184), `crates/zunder-server/src/lib.rs`, `crates/zunder-server/tests/snapshots/mcp_tools.json`
- Test: `crates/zunder-server/tests/mcp.rs`, `crates/zunder-server/tests/answer.rs`, Unit-Tests in `ask_text.rs`

**Interfaces:**
- Consumes: `zunder_core::ask::{validate_ask, Ask, ...}`, `fields::comment::{ASK, ANSWERS}` (Task 1).
- Produces: `pub fn ask_markdown(ask: &Ask) -> String` (Kontext, dann je Frage „**1. Frage**“ mit Optionen als Liste, Empfehlung mit „(empfohlen)“; bei Freigabe „**Entwurf zur Freigabe:** <title>“, Entscheidungen als Liste, Hinweise, Link falls `url`; der Entwurfstext selbst nicht im Body); `pub fn default_summary(ask: &Ask) -> String` (erste Frage gekürzt auf 120 Zeichen mit „…“; Freigabe: „Entwurf freigeben: <title>“ gekürzt). `CommentView` mit `ask: Option<Value>`, `answers: Option<Value>` (nur gesetzt, wenn vorhanden; `skip_serializing_if`).

- [ ] **Step 1: Failing Tests** in `mcp.rs`:
  - `structured_feedback_writes_the_question_comment`: `update_task {status: feedback, questions: [...] , context: "Hintergrund"}` ohne `ask_summary` → ok; genau ein neuer Kommentar mit `ask.questions` wie gesendet, `ask.context == "Hintergrund"`, Autor wie `add_comment` ohne author, Body enthält „(empfohlen)“; `task.ask_summary` = erste Frage; `answer_wait` vorhanden.
  - `approval_feedback`: `approval: {document: {title, markdown}, decisions: [...], notes: [...]}` → Kommentar mit `ask.kind == "approval"`, Body enthält Titel und jede Entscheidung, nicht den Markdown-Entwurf; `ask_summary == "Entwurf freigeben: <title>"`.
  - `explicit_summary_wins`: mit `ask_summary` gesetzt bleibt sie.
  - `invalid_questions_change_nothing`: 5 Fragen → Fehler mit Meldung aus `validate_ask`, Status unverändert, kein Kommentar.
  - `questions_only_when_entering_feedback`: `questions` ohne `status: feedback` → Ablehnung („nur zusammen mit status: feedback“).
  - `large_document_fits`: Entwurf mit 200 000 Zeichen wird angenommen.
  - in `answer.rs`: `answers_come_back_structured`: Antwort-Kommentar mit `answers` per Sync-Push → `/ask/v1/answer` 200 enthält `answer[0].answers`.
- [ ] **Step 2: Fehlschlag sehen.** `cargo test -p zunder-server --test mcp structured_feedback` usw. → FAIL.
- [ ] **Step 3: Umsetzen.** `questions`, `approval`, `context` als Tool-Parameter von `update_task` und `create_task` (nicht in `TASK_FIELDS`, eigene Auswertung). Daraus `ask`-Objekt bauen (`kind`), mit `validate_ask` prüfen, im selben `commit_atomic` den Kommentar anlegen (`set_comment` TASK_ID, BODY = `ask_markdown`, AUTHOR wie `add_comment`, ASK). `require_ask_summary` gilt nur ohne Struktur; sonst `default_summary`, wenn `ask_summary` fehlt. Schema-Texte deutsch; Anleitung in `mod.rs` nach Spec („strukturierte Rückfrage bevorzugen …; Entwürfe zur Freigabe immer mit approval und dem Entwurf als document.markdown, nie nur ein lokaler Pfad; eigene Entscheidungen einzeln als decisions, reine Hinweise als notes“). `CommentView` erweitern (betrifft `get_task`, `add_comment`, `/ask/v1/answer`). Snapshot mit `UPDATE_SNAPSHOTS=1` neu erzeugen, Diff sichten.
- [ ] **Step 4: Grün.** `cargo test -p zunder-server`, fmt, clippy.
- [ ] **Step 5: Commit.** `feat(server): strukturierte Rückfragen und Freigaben per MCP`

### Task 3: Antwort-Logik im Web (rein, testbar)

**Files:**
- Create: `web/src/sync/ask-form.ts`
- Modify: `web/src/state/actions.ts` (neben `answerFeedback` ~Z. 401), `web/src/sync/feedback.ts` (`pendingQuestion`, `askHeadline`)
- Test: `web/test/ask-form.test.ts`, `web/test/feedback.test.ts`

**Interfaces:**
- Consumes: Typen aus `web/src/sync/ask.ts` (Task 1).
- Produces:
  - `export interface AskDraft { questions: { selected: string[]; other: string | null }[]; decisions: { ok: boolean; note: string }[]; note: string }`
  - `export function initialDraft(ask: Ask): AskDraft` (Empfehlung vorausgewählt, Entscheidungen `ok: true`, `other: null`)
  - `export function questionsComplete(ask: Ask, d: AskDraft): boolean` (jede Frage: Auswahl oder nicht-leeres `other`)
  - `export function canApprove(ask: Ask, d: AskDraft): boolean` (Fragen vollständig, alle `ok`, keine leere Pflicht-Note)
  - `export function canRequestChanges(ask: Ask, d: AskDraft): boolean` (Fragen vollständig; mindestens eine Entscheidung `ok: false` mit Note oder nicht-leere Gesamtnote; jede `ok: false` hat Note)
  - `export function buildAnswers(askCommentId: string, ask: Ask, d: AskDraft, verdict?: "approved" | "changes"): Answers`
  - `export function answerMarkdown(ask: Ask, a: Answers): string` (Fragen: „**<header oder Frage>:** <Labels mit „, “> — <other>“ je Zeile; Freigabe: „**Freigegeben**“ bzw. „**Änderungen angefordert**“, dann geänderte Entscheidungen „- <text> → <note>“, dann Gesamtnote; Markdown-Sonderzeichen in Labels/Noten escapen, Zeilenumbrüche in `other`/Noten als eingerückte Fortsetzung)
  - `export function submitAnswers(taskId: string, askCommentId: string, answers: Answers, body: string): boolean` in `actions.ts` (Kommentar mit `body` + `answers` und `status: in_progress` in einem `apply`, wie `answerFeedback`)
  - `pendingQuestion` liefert zusätzlich `ask: Ask | null` des Frage-Kommentars; ein Kommentar mit `answers` zählt als Antwort (auch mit Autor).
  - `askHeadline`: `ask_summary` → erste strukturierte Frage → `document.title` → erste Zeile → „Wartet auf dich“.

- [ ] **Step 1: Failing Tests** für jede Funktion: Vorauswahl der Empfehlung; `multi` erlaubt mehrere; `questionsComplete` false bei leerem `other`; Freigabe mit 0 Entscheidungen: `canApprove` true, `canRequestChanges` false bis Gesamtnote; `ok: false` ohne Note blockiert beide; `answerMarkdown` mit Label `a*b|c` und mehrzeiligem `other` (Review Focus) ergibt escapten, korrekt eingerückten Text; `buildAnswers` validiert mit `validateAnswers` (null); `pendingQuestion` nimmt bei zwei Frage-Kommentaren den jüngeren und erkennt die Antwort am `answers`-Feld.
- [ ] **Step 2: Fehlschlag sehen.** `npx vitest run test/ask-form.test.ts test/feedback.test.ts` → FAIL.
- [ ] **Step 3: Umsetzen**, Tests grün; `npm run typecheck && npm test`.
- [ ] **Step 4: Commit.** `feat(web): Antworten auf strukturierte Rückfragen aufbauen`

### Task 4: Panels im Detail – Fragen, Freigabe, Entwurf lesen

**Files:**
- Create: `web/src/components/AskForm.tsx` (Fragen), `web/src/components/ApprovalForm.tsx` (Freigabe), `web/src/components/DocumentReader.tsx` (Lese-Ansicht)
- Modify: `web/src/components/Feedback.tsx` (`FeedbackPanel` als Hülle: Kopf mit Kurzfassung, Autor/Zeit, „Chat ↗“-Link; Inhalt je nach `ask`; Alt-Fall), `web/src/components/MarkdownField.tsx` (Prop `readonly?: boolean`: Editor nicht editierbar, keine Toolbar/Quelle), `web/src/styles.css`
- Test: `web/e2e/feedback.spec.ts` (neue Tests), ggf. `web/e2e/mock-server.ts`

**Interfaces:**
- Consumes: Task 3 (`initialDraft`, `questionsComplete`, `canApprove`, `canRequestChanges`, `buildAnswers`, `answerMarkdown`, `submitAnswers`, `pendingQuestion`), `chatHref` (bestehend in `Feedback.tsx`), `Modal` (bestehend).
- Produces: `AskForm(props: { task: Task; commentId: string; ask: Ask })`, `ApprovalForm(props: { task: Task; commentId: string; ask: Ask })`, `DocumentReader(props: { document: AskDocument; onClose: () => void })`.

- [ ] **Step 1: E2E zuerst (failing)** in `feedback.spec.ts` (Seeder-Kommentar mit `ask`):
  - „Strukturierte Rückfrage: Empfehlung vorausgewählt, ein Klick antwortet“: Panel zeigt „1/2“ + Fragetext, Option „SQLite“ mit „(empfohlen)“ ist `checked`; „Antworten“ aktiv erst wenn Frage 2 gewählt; Klick → Aufgabe `in_progress`, Kommentar mit `answers.answers[0].selected == ["SQLite"]` und lesbarem Text „SQLite“.
  - „Eigene Antwort“ blendet Textfeld ein; `multi`-Frage hat Checkboxen.
  - „Freigabe: Entwurf lesen und freigeben“: „Entwurf lesen“ öffnet Dialog mit gerendertem Markdown-Titel des Entwurfs; Schließen; alle „passt“ → „Freigeben“ → `answers.verdict == "approved"`.
  - „Freigabe: Änderung anfordern“: eine Entscheidung auf „ändern“ → „Freigeben“ deaktiviert, Anmerkungsfeld Pflicht, „Änderungen anfordern“ → `verdict == "changes"`, `decisions[i].note` gesetzt.
  - „Zweite Rückfrage nimmt die jüngste Frage“ (Review Focus).
  - „Alt-Rückfrage“: ohne `ask` genau ein Hauptknopf „Antworten“ plus Textlink „Ohne Antwort zurückgeben“; kein „Nur kommentieren“.
  - Mobil: Optionen untereinander, Lese-Ansicht füllt den Schirm.
- [ ] **Step 2: Fehlschlag sehen** (Playwright; falls der Browser fehlt, lokal mit `executablePath: "/opt/pw-browsers/chromium"` – nicht committen; `--trace off`).
- [ ] **Step 3: Umsetzen.** Optionen als echte `<input type="radio|checkbox">` mit Label (ganze Zeile klickbar, Tippfläche ≥ 44 px mobil), Beschreibung gedämpft daneben/darunter. Kontext in `<details>` „Begründung des Agenten“ (gerendert via `MarkdownField readonly`). Entscheidungszeilen mit zwei Radios „passt“/„ändern“, Anmerkungsfeld bei „ändern“. Hinweise klein mit Info-Icon. Freigabe-Knöpfe „Freigeben“ (primär) und „Änderungen anfordern“; bei Bedarf Feld „Anmerkung …“. „Entwurf lesen“ öffnet `DocumentReader` im `Modal` (mobil Vollbild), `url` als „öffnen ↗“. ⌘/Strg+Enter löst den primären Knopf aus, wenn aktiv. „Ohne Antwort zurückgeben“ als Textlink unten („Schon im Chat beantwortet?“). Toasts wie bisher. Optik im bestehenden Stil, hell/dunkel.
- [ ] **Step 4: Grün.** `npm run typecheck && npm test && npm run build`; `npx playwright test e2e/feedback.spec.ts e2e/board.spec.ts --trace off`. Screenshots (Desktop/Mobil, hell) der drei Panels zur eigenen Prüfung im Scratch-Ordner, nicht im Repo.
- [ ] **Step 5: Commit.** `feat(web): Rückfragen als Formular, Freigaben mit Entwurf und Einzel-Entscheidungen`

### Task 5: Doku und Gesamtprüfung

**Files:**
- Modify: `docs/umstieg.md` (Rückfrage-Ablauf für Agenten), `docs/superpowers/specs/2026-10-11-zunder-design.md` (Kommentar-Felder), `docs/superpowers/plans/2026-10-11-zunder-implementation.md` (Vertrags-Feldliste Kommentar)

- [ ] **Step 1: Doku.** Ablauf mit Beispielen: Frage mit Optionen (`questions`), Freigabe (`approval` mit `document.markdown`, `decisions`, `notes`), Antwortformat (`answers` in `/ask/v1/answer`), Alt-Weg bleibt.
- [ ] **Step 2: Gesamtprüfung.** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; `cd web && npm run typecheck && npm test && npm run build && npm run e2e` (Browser-Hinweis wie Task 4). Fehlschläge genau berichten.
- [ ] **Step 3: Commit.** `docs: strukturierte Rückfragen und Freigaben beschrieben`
