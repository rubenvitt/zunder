// Rückfrage (status feedback, dev projects): the bar "Wartet auf dich" shows what asks, the detail
// answers and hands back in one go, Dev counts the open questions; parents follow their subtasks.

import { expect, test, type Page } from "@playwright/test";
import { card, entityFields, newId, openApp, prepare, reloadApp, Seeder, suffix } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await prepare(page);
});

test("Rückfrage: Leiste zeigt, was wartet, Antworten gibt die Aufgabe zurück", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Frage ${s}`, area, { kind: "dev", repo: "example/app" });
  const loc = { kind: "project", id: project };
  const rootChat = "https://claude.ai/code/session_e2e_root";
  const epicChat = "https://claude.ai/code/session_e2e_epic";
  const asking = seeder.task(`Sortierung ${s}`, { location: loc, status: "feedback", ask_summary: "Nach Datum oder nach Rang sortieren?", session_url: rootChat });
  seeder.raw("comment", newId(), { task_id: asking, body: "Soll die Liste **nach Datum** oder nach Rang sortieren?", author: "claude-code" });
  const epic = seeder.task(`Epic ${s}`, { location: loc, status: "in_progress", session_url: epicChat });
  const sub = seeder.task(`Teil mit Frage ${s}`, { parent_id: epic, status: "feedback" });
  seeder.raw("comment", newId(), { task_id: sub, body: "## Welche Farbe?\n\nRot oder Blau für den Knopf?", author: "claude-code" });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);

  // The bar above the board lists both questions, the agent's summary first in line.
  const bar = page.locator(".ask-bar");
  await expect(bar.getByRole("heading")).toHaveText("Wartet auf dich · 2");
  const entry = bar.locator(`.ask-entry[data-task-id="${asking}"]`);
  await expect(entry.locator(".ask-entry-text")).toHaveText("Nach Datum oder nach Rang sortieren?");
  // Each chat link names its task, so a screen reader can tell them apart.
  await expect(entry.getByRole("link", { name: `Chat zu „Sortierung ${s}“ öffnen` })).toHaveAttribute("href", rootChat);
  await expect(entry.getByRole("link", { name: `Chat zu „Sortierung ${s}“ öffnen` })).toHaveAttribute("target", "_blank");
  // A subtask without its own link reaches the chat of its parent; without a summary, the question's first line.
  const subEntry = bar.locator(`.ask-entry[data-task-id="${sub}"]`);
  await expect(subEntry.locator(".ask-entry-text")).toHaveText("Welche Farbe?");
  await expect(subEntry.getByRole("link", { name: `Chat zu „Teil mit Frage ${s}“ öffnen` })).toHaveAttribute("href", epicChat);

  // The card lies in "In Arbeit" with a marker.
  const column = page.locator('.board-column[data-status="in_progress"]');
  const askingCard = column.locator(".card", { hasText: `Sortierung ${s}` });
  await expect(askingCard.locator(".card-asking")).toHaveText("Rückfrage");
  // Said once: the marker replaces the status chip on the card.
  await expect(askingCard.locator(".chip-status-feedback")).toHaveCount(0);

  // A subtask that asks shows on its root card and opens the subtask.
  const below = card(page, `Epic ${s}`).locator(".ask-below");
  await expect(below).toContainText("Rückfrage in");
  await below.click();
  await expect(page.locator(".detail-title")).toHaveValue(`Teil mit Frage ${s}`);

  // Dev in the sidebar counts both questions.
  await expect(page.locator('.nav-item[href="#/dev"] .nav-count')).toHaveText("2");

  // A click on the entry opens the detail, headed by the summary, with the chat one click away.
  await entry.locator(".ask-entry-open").click();
  await expect(page.locator(".detail-title")).toHaveValue(`Sortierung ${s}`);
  const panel = page.locator(".ask-panel");
  await expect(panel.getByRole("heading", { name: "Nach Datum oder nach Rang sortieren?" })).toBeVisible();
  await expect(panel).toContainText("Wartet auf deine Antwort");
  await expect(panel.locator(".ask-question")).toContainText("nach Datum");
  await expect(panel.getByRole("link", { name: "Chat ↗" })).toHaveAttribute("href", rootChat);

  // Answering from the detail writes the comment and hands the task back: it leaves the bar.
  const send = panel.getByRole("button", { name: "Antworten", exact: true });
  await expect(send).toBeDisabled();
  await panel.getByLabel("Antwort auf die Rückfrage").fill("Nach Datum, neueste zuerst.");
  await send.click();

  await expect(page.locator('.board-column[data-status="in_progress"] .card', { hasText: `Sortierung ${s}` })).toBeVisible();
  await expect(panel).toHaveCount(0);
  await expect(page.locator(".comment", { hasText: "Nach Datum, neueste zuerst." })).toBeVisible();
  await expect.poll(async () => (await entityFields(page, "task", asking)).status).toBe("in_progress");
  await expect(page.locator('.nav-item[href="#/dev"] .nav-count')).toHaveText("1");
  await expect(entry).toHaveCount(0);
  await expect(bar.getByRole("heading")).toHaveText("Wartet auf dich · 1");

  // The Dev view shows the bar as well, with the project's name.
  await openApp(page, "#/dev");
  await expect(subEntry.locator(".ask-entry-project")).toHaveText(`Frage ${s}`);

  // Once nothing waits, the bar is gone.
  await subEntry.locator(".ask-entry-open").click();
  await page.locator(".ask-panel").getByRole("button", { name: "Ohne Antwort zurückgeben" }).click();
  await expect.poll(async () => (await entityFields(page, "task", sub)).status).toBe("in_progress");
  await expect(page.locator(".ask-bar")).toHaveCount(0);
});

test("Leiste „Wartet auf dich“ klappt ab vier Rückfragen zusammen", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Viele ${s}`, area, { kind: "dev", repo: "example/app" });
  for (const n of [1, 2, 3, 4, 5]) seeder.task(`Frage ${n} ${s}`, { location: { kind: "project", id: project }, status: "feedback", ask_summary: `Kurzfassung ${n}` });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);

  const bar = page.locator(".ask-bar");
  await expect(bar.getByRole("heading")).toHaveText("Wartet auf dich · 5");
  // Oldest first: the first three, then the rest behind one button.
  await expect(bar.locator(".ask-entry-text")).toHaveText(["Kurzfassung 1", "Kurzfassung 2", "Kurzfassung 3"]);
  const more = bar.getByRole("button", { name: "2 weitere" });
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await more.click();
  await expect(bar.locator(".ask-entry")).toHaveCount(5);
  await bar.getByRole("button", { name: "Weniger" }).click();
  await expect(bar.locator(".ask-entry")).toHaveCount(3);
});

test("Leiste bleibt bei schmalem Board lesbar", async ({ page }) => {
  const { seeder, task } = await seedAsk(page, CACHE_ASK, { ask_summary: "Welches Backend für den Cache?" });
  // Answered: the entry carries "beantwortet" and the age next to the chat link.
  seeder.raw("comment", newId(), { task_id: task, body: "SQLite." });
  await seeder.push(page);
  const entry = page.locator(`.ask-bar .ask-entry[data-task-id="${task}"]`);
  const text = entry.locator(".ask-entry-text");
  await expect(entry.locator(".ask-entry-state")).toHaveText("beantwortet");
  // The detail panel narrows the board: the headline keeps its room, the meta wraps below it.
  await expect(page.locator(".ask-panel")).toBeVisible();
  await expect(text).toBeVisible();
  expect((await text.boundingBox())!.width).toBeGreaterThanOrEqual(100);

  // Wide board: headline and meta on one line, as before.
  await page.keyboard.press("Escape");
  await expect(page.locator(".ask-panel")).toHaveCount(0);
  const [line, meta] = [(await text.boundingBox())!, (await entry.locator(".ask-entry-meta").boundingBox())!];
  expect(Math.abs(meta.y + meta.height / 2 - (line.y + line.height / 2))).toBeLessThan(4);
  expect(meta.x).toBeGreaterThan(line.x + line.width - 1);
});

test("Leiste mobil: Einträge untereinander, Chat als Symbolknopf @mobile", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Mobil ${s}`, area, { kind: "dev", repo: "example/app" });
  const loc = { kind: "project", id: project };
  seeder.task(`Erste ${s}`, { location: loc, status: "feedback", ask_summary: "Erste Frage", session_url: "https://claude.ai/code/session_e2e_one" });
  seeder.task(`Zweite ${s}`, { location: loc, status: "feedback", ask_summary: "Zweite Frage" });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);

  const entries = page.locator(".ask-bar .ask-entry");
  await expect(entries).toHaveCount(2);
  const [first, second] = [await entries.nth(0).boundingBox(), await entries.nth(1).boundingBox()];
  expect(second!.y).toBeGreaterThan(first!.y + first!.height - 1);
  const chat = entries.nth(0).getByRole("link", { name: `Chat zu „Erste ${s}“ öffnen` });
  await expect(chat.locator(".ask-chat-icon")).toBeVisible();
  await expect(chat.locator(".ask-chat-text")).toBeHidden();
  await expect(entries.nth(1).getByRole("link", { name: /^Chat zu/ })).toHaveCount(0);
});

test("Rückfrage aus der Oberfläche zeigt die Frage, nicht die alte Kurzfassung", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Wieder ${s}`, area, { kind: "dev", repo: "example/app" });
  // An earlier question left its summary behind.
  const task = seeder.task(`Zweite Runde ${s}`, { location: { kind: "project", id: project }, status: "in_progress", ask_summary: "Alte Kurzfassung" });
  seeder.raw("comment", newId(), { task_id: task, body: "Lieber Variante B?", author: "claude-code" });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);

  await card(page, `Zweite Runde ${s}`).click();
  await page.getByLabel("Status").selectOption("feedback");
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("feedback");
  await expect.poll(async () => (await entityFields(page, "task", task)).ask_summary ?? null).toBeNull();
  const entry = page.locator(`.ask-bar .ask-entry[data-task-id="${task}"]`);
  await expect(entry.locator(".ask-entry-text")).toHaveText("Lieber Variante B?");
});

test("Rückfrage gibt es nur in Dev-Projekten", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Privat ${s}`);
  const project = seeder.project(`Haushalt ${s}`, area);
  seeder.task(`Keller ${s}`, { location: { kind: "project", id: project }, status: "feedback" });
  const verdict = await seeder.send(page);
  expect(verdict.rejected.map((r) => r.code)).toContain("dev_only");
});

test("Elternaufgabe folgt ihren Unteraufgaben", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Eltern ${s}`, area, { kind: "dev", repo: "example/app" });
  const epic = seeder.task(`Oberaufgabe ${s}`, { location: { kind: "project", id: project } });
  const first = seeder.task(`Erster Schritt ${s}`, { parent_id: epic });
  seeder.task(`Zweiter Schritt ${s}`, { parent_id: epic, status: "done" });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);

  const column = (status: string) => page.locator(`.board-column[data-status="${status}"]`);
  await expect(column("open").locator(".card", { hasText: `Oberaufgabe ${s}` })).toBeVisible();

  // Starting a subtask starts the parent (the server's own push).
  const c = card(page, `Oberaufgabe ${s}`);
  await c.locator(".subtask-chip").click();
  await c.locator(".subtask-title", { hasText: `Erster Schritt ${s}` }).click();
  await page.getByLabel("Status").selectOption("in_progress");
  await expect.poll(async () => (await entityFields(page, "task", epic)).status).toBe("in_progress");
  await expect(column("in_progress").locator(".card", { hasText: `Oberaufgabe ${s}` })).toBeVisible();

  // Finishing the last open one completes it.
  await page.getByLabel("Status").selectOption("done");
  await expect.poll(async () => (await entityFields(page, "task", first)).status).toBe("done");
  await expect.poll(async () => (await entityFields(page, "task", epic)).status).toBe("done");
  await expect(column("done").locator(".card", { hasText: `Oberaufgabe ${s}` })).toBeVisible();
});

// ---- Structured questions and approvals ------------------------------------------------

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

const CACHE_ASK: Json = {
  context: "## Warum\n\nDer Cache ist **klein** und liegt neben der Datenbank.",
  questions: [
    {
      header: "Backend",
      question: "Welches Backend für den Cache?",
      options: [
        { label: "SQLite", description: "liegt schon im Projekt" },
        { label: "Postgres", description: "skaliert, braucht einen Container" },
      ],
      recommended: 0,
    },
    { header: "Migration", question: "Alte Einträge migrieren?", options: [{ label: "Ja" }, { label: "Nein" }] },
  ],
};

const DRAFT_ASK: Json = {
  kind: "approval",
  document: { title: "ADR-0129: Freigaben je Server", markdown: "# Freigaben je Server\n\nJeder Server fragt **einzeln** nach.\n\n- Ablehnung wird gemerkt\n- Update fragt je Server", url: "https://example.com/adr-0129" },
  decisions: [{ text: "Ablehnung wird gemerkt" }, { text: "Update mit mehreren Servern: je Server fragen" }],
  notes: ["HUEL-02 läuft unabhängig davon schon."],
};

/** A dev project with one task in feedback whose latest comment asks `ask`; returns the ids. */
async function seedAsk(page: Page, ask: Json, extra: Record<string, Json> = {}) {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Fragen ${s}`, area, { kind: "dev", repo: "example/app" });
  const task = seeder.task(`Cache ${s}`, { location: { kind: "project", id: project }, status: "feedback", session_url: "https://claude.ai/code/session_e2e_ask", ...extra });
  const comment = seeder.raw("comment", newId(), { task_id: task, body: "Zwei Fragen zum Cache, siehe Formular.", author: "claude-code", ask });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);
  await page.locator(`.ask-bar .ask-entry[data-task-id="${task}"] .ask-entry-open`).click();
  await expect(page.locator(".ask-panel")).toBeVisible();
  return { s, seeder, project, task, comment };
}

/** The owner's structured answer to the task (body and `answers`), once it is stored. */
async function storedAnswer(page: Page, taskId: string): Promise<{ body: string; answers: { [key: string]: Json } } | null> {
  const res = await page.request.get("/api/snapshot");
  const snapshot = (await res.json()) as { entities: { entity: string; fields: Record<string, { value: Json }> }[] };
  for (const e of snapshot.entities) {
    const f = Object.fromEntries(Object.entries(e.fields).map(([k, v]) => [k, v.value]));
    if (e.entity === "comment" && f.task_id === taskId && f.answers) return { body: String(f.body), answers: f.answers as { [key: string]: Json } };
  }
  return null;
}

test("Strukturierte Rückfrage: Empfehlung vorausgewählt, ein Klick antwortet", async ({ page }) => {
  const { s, task, comment } = await seedAsk(page, CACHE_ASK);
  const panel = page.locator(".ask-panel");
  await expect(panel.getByRole("link", { name: "Chat ↗" })).toHaveAttribute("href", "https://claude.ai/code/session_e2e_ask");
  const first = panel.getByRole("group", { name: /Welches Backend für den Cache\?/ });
  await expect(first).toContainText("1/2");
  const sqlite = first.getByRole("radio", { name: "SQLite" });
  await expect(sqlite).toBeChecked();
  const recommended = first.locator(".ask-option", { has: page.getByRole("radio", { name: "SQLite" }) });
  await expect(recommended).toContainText("empfohlen");
  await expect(recommended).toContainText("liegt schon im Projekt");
  await expect(first.getByRole("radio", { name: "Postgres" })).not.toBeChecked();

  // The agent's reasoning waits folded, rendered like a description.
  const reasoning = panel.locator("details.ask-context");
  await expect(reasoning.locator("summary")).toHaveText("Begründung des Agenten");
  await reasoning.locator("summary").click();
  await expect(reasoning.locator(".md-content strong")).toHaveText("klein");

  // One primary action, active once every question has an answer.
  const send = panel.getByRole("button", { name: "Antworten", exact: true });
  await expect(send).toBeDisabled();
  await expect(panel.getByRole("button", { name: "Nur kommentieren" })).toHaveCount(0);
  await panel.getByRole("group", { name: /Alte Einträge migrieren\?/ }).getByText("Nein", { exact: true }).click();
  await expect(send).toBeEnabled();
  await send.click();

  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.ask_comment_id).toBe(comment);
  expect(answer.answers.answers).toEqual([
    { selected: ["SQLite"], other: null },
    { selected: ["Nein"], other: null },
  ]);
  expect(answer.body).toContain("**Backend:** SQLite");
  await expect(page.locator(".ask-panel")).toHaveCount(0);
  await expect(page.locator(".comment", { hasText: "Backend: SQLite" })).toBeVisible();
  await expect(page.locator(".toast", { hasText: `„Cache ${s}“` })).toBeVisible();
});

test("Strukturierte Rückfrage: Enter auf einer Option sendet nicht", async ({ page }) => {
  const ask: Json = { questions: [{ question: "Welcher Port?", options: [{ label: "5432" }, { label: "6543" }, { label: "7000" }], recommended: 1 }] };
  const { task } = await seedAsk(page, ask);
  const panel = page.locator(".ask-panel");
  const port = panel.getByRole("group", { name: /Welcher Port\?/ });
  const first = port.getByRole("radio", { name: "5432" });
  await expect(port.getByRole("radio", { name: "6543" })).toBeChecked();
  await first.focus();
  // With the recommendation preselected, Enter would answer with one keypress: it does nothing.
  await first.press("Enter");
  await expect(first).not.toBeChecked();
  // Space and the arrows pick as usual.
  await first.press("Space");
  await expect(first).toBeChecked();
  await first.press("ArrowDown");
  await expect(port.getByRole("radio", { name: "6543" })).toBeChecked();
  await port.getByRole("radio", { name: "6543" }).press("ArrowDown");
  await expect(port.getByRole("radio", { name: "7000" })).toBeChecked();
  await port.getByRole("radio", { name: "7000" }).press("Enter");
  expect((await entityFields(page, "task", task)).status).toBe("feedback");
  expect(await storedAnswer(page, task)).toBeNull();

  // ⌘/Strg+Enter still answers, with what the keyboard picked.
  await port.getByRole("radio", { name: "7000" }).press("Control+Enter");
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  expect((await storedAnswer(page, task))!.answers.answers).toEqual([{ selected: ["7000"], other: null }]);
});

test("Freigabe: Enter auf einer Entscheidung sendet nicht", async ({ page }) => {
  const { task } = await seedAsk(page, DRAFT_ASK);
  const panel = page.locator(".ask-panel");
  const ok = panel.getByRole("group", { name: /Ablehnung wird gemerkt/ }).getByRole("radio", { name: "passt" });
  await ok.focus();
  await ok.press("Enter");
  await panel.getByRole("button", { name: /Entwurf lesen/ }).focus();
  await expect(panel.getByRole("button", { name: "Freigeben" })).toBeEnabled();
  expect((await entityFields(page, "task", task)).status).toBe("feedback");
  expect(await storedAnswer(page, task)).toBeNull();
});

test("Strukturierte Rückfrage: eigene Antwort und Mehrfachauswahl", async ({ page }) => {
  const ask: Json = {
    questions: [
      { question: "Welche Ziele bauen?", options: [{ label: "Linux" }, { label: "macOS" }, { label: "Windows" }], multi: true },
      { question: "Wie heißt der Kanal?", options: [{ label: "stable" }, { label: "beta" }] },
    ],
  };
  const { task } = await seedAsk(page, ask);
  const panel = page.locator(".ask-panel");
  const targets = panel.getByRole("group", { name: /Welche Ziele bauen\?/ });
  await expect(targets.getByRole("checkbox")).toHaveCount(4);
  await targets.getByRole("checkbox", { name: "Linux" }).check();
  await targets.getByRole("checkbox", { name: "Windows" }).check();

  // "Eigene Antwort" shows a text field; for a single choice it replaces the options.
  const channel = panel.getByRole("group", { name: /Wie heißt der Kanal\?/ });
  const own = channel.getByLabel("Eigene Antwort zu Frage 2");
  await expect(own).toHaveCount(0);
  await channel.getByRole("radio", { name: "Eigene Antwort …" }).check();
  await expect(own).toBeVisible();
  await expect(own).toBeFocused();
  const send = panel.getByRole("button", { name: "Antworten", exact: true });
  await expect(send).toBeDisabled();
  await own.fill("nightly");
  await expect(send).toBeEnabled();
  // ⌘/Strg+Enter answers.
  await own.press("Control+Enter");

  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.answers).toEqual([
    { selected: ["Linux", "Windows"], other: null },
    { selected: [], other: "nightly" },
  ]);
});

test("Freigabe: Entwurf lesen und freigeben", async ({ page }) => {
  const { task, comment } = await seedAsk(page, DRAFT_ASK, { ask_summary: "Freigaben je Server (HUEL-03)" });
  const panel = page.locator(".ask-panel");
  await expect(panel.getByRole("heading", { name: "Freigaben je Server (HUEL-03)" })).toBeVisible();
  await expect(panel.locator(".ask-note")).toHaveText("HUEL-02 läuft unabhängig davon schon.");

  // The draft opens inside Zunder, rendered; its link is one click away.
  await panel.getByRole("button", { name: /Entwurf lesen/ }).click();
  const reader = page.getByRole("dialog", { name: "ADR-0129: Freigaben je Server" });
  await expect(reader.locator(".md-content h1")).toHaveText("Freigaben je Server");
  await expect(reader.locator(".md-content strong")).toHaveText("einzeln");
  await expect(reader.locator('[contenteditable="true"]')).toHaveCount(0);
  await expect(reader.getByRole("textbox")).toHaveCount(0);
  await expect(reader.getByRole("link", { name: "öffnen ↗" })).toHaveAttribute("href", "https://example.com/adr-0129");
  await reader.getByRole("button", { name: "Schließen" }).click();
  await expect(reader).toHaveCount(0);

  // Every decision starts on "passt": approving needs one click.
  const decisions = panel.getByRole("group", { name: /Ablehnung wird gemerkt|je Server fragen/ });
  await expect(decisions).toHaveCount(2);
  for (const d of await decisions.all()) await expect(d.getByRole("radio", { name: "passt" })).toBeChecked();
  await panel.getByRole("button", { name: "Freigeben" }).click();
  // Done with it: the detail closes and the list is back.
  await expect(page.locator(".detail")).toHaveCount(0);

  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.ask_comment_id).toBe(comment);
  expect(answer.answers.verdict).toBe("approved");
  expect(answer.answers.decisions).toEqual([
    { ok: true, note: null },
    { ok: true, note: null },
  ]);
  expect(answer.body).toContain("**Freigegeben**");
});

test("Freigabe: Änderung anfordern", async ({ page }) => {
  const { task } = await seedAsk(page, DRAFT_ASK);
  const panel = page.locator(".ask-panel");
  // Without a summary, the draft's title heads the panel.
  await expect(panel.getByRole("heading", { name: "ADR-0129: Freigaben je Server" })).toBeVisible();
  const approve = panel.getByRole("button", { name: "Freigeben" });
  const changes = panel.getByRole("button", { name: "Änderungen anfordern" });
  await expect(approve).toBeEnabled();

  const second = panel.getByRole("group", { name: /je Server fragen/ });
  await second.getByText("ändern", { exact: true }).click();
  await expect(approve).toBeDisabled();
  // The note is required for a decision to change.
  const note = second.getByLabel("Was soll anders sein?");
  await expect(note).toBeFocused();
  await expect(changes).toBeDisabled();
  await note.fill("Nur einmal fragen, dann merken.");
  await expect(changes).toBeEnabled();
  await changes.click();
  await expect(page.locator(".detail")).toHaveCount(0);

  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.verdict).toBe("changes");
  expect(answer.answers.decisions).toEqual([
    { ok: true, note: null },
    { ok: false, note: "Nur einmal fragen, dann merken." },
  ]);
  expect(answer.body).toContain("**Änderungen angefordert**");
});

test("Freigabe: Änderungen anfordern ohne Einzel-Entscheidung braucht eine Anmerkung", async ({ page }) => {
  const { task } = await seedAsk(page, { kind: "approval", document: { title: "Entwurf Release", url: "https://example.com/release" } });
  const panel = page.locator(".ask-panel");
  // Only a link: the reader has nothing to show.
  await expect(panel.getByRole("button", { name: /Entwurf lesen/ })).toHaveCount(0);
  await expect(panel.getByRole("link", { name: /öffnen ↗/ })).toHaveAttribute("href", "https://example.com/release");
  const changes = panel.getByRole("button", { name: "Änderungen anfordern" });
  await changes.click();
  const note = panel.getByLabel("Anmerkung");
  await expect(note).toBeFocused();
  await expect(changes).toBeDisabled();
  await note.fill("Bitte noch die Changelog-Zeile.");
  await changes.click();
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.verdict).toBe("changes");
  expect(answer.answers.note).toBe("Bitte noch die Changelog-Zeile.");
});

test("Zweite Rückfrage nimmt die jüngste Frage", async ({ page }) => {
  const { seeder, task } = await seedAsk(page, CACHE_ASK);
  const panel = page.locator(".ask-panel");
  await panel.getByRole("radio", { name: "Postgres" }).check();
  // The agent asks again while the panel is open: the form follows the newest question, fresh.
  const second = seeder.raw("comment", newId(), {
    task_id: task,
    body: "Noch eine Frage.",
    author: "claude-code",
    ask: { questions: [{ question: "Welcher Port?", options: [{ label: "5432" }, { label: "6543" }], recommended: 1 }] },
  });
  await seeder.push(page);
  await expect(panel.getByRole("group", { name: /Welcher Port\?/ })).toBeVisible();
  await expect(panel.getByRole("group", { name: /Welches Backend/ })).toHaveCount(0);
  // A single question needs no counter.
  await expect(panel).not.toContainText("1/1");
  await panel.getByRole("button", { name: "Antworten", exact: true }).click();
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.ask_comment_id).toBe(second);
  expect(answer.answers.answers).toEqual([{ selected: ["6543"], other: null }]);
});

test("Beantwortet, noch nicht zurückgegeben: Antwort lesen, zurückgeben", async ({ page }) => {
  const { s, seeder, task } = await seedAsk(page, CACHE_ASK);
  // The owner answered under Kommentare and did not hand back.
  seeder.raw("comment", newId(), { task_id: task, body: "Nimm **SQLite**,\nmigrieren ist nicht nötig." });
  await seeder.push(page);
  const panel = page.locator(".ask-panel");
  await expect(panel).toContainText("Beantwortet, noch nicht zurückgegeben");
  // The answer in short, no form with a preselected recommendation.
  await expect(panel.locator(".ask-answered")).toContainText("Deine Antwort");
  await expect(panel.locator(".ask-answer")).toHaveText("Nimm SQLite,\nmigrieren ist nicht nötig.");
  await expect(panel.getByRole("radio")).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "Antworten", exact: true })).toHaveCount(0);
  // Handing back is the one primary action, answering again the quiet one.
  const back = panel.getByRole("button", { name: "Zurückgeben", exact: true });
  await expect(back).toHaveClass(/btn-primary/);
  await expect(panel.getByRole("button", { name: "Erneut antworten" })).not.toHaveClass(/btn-primary/);
  await back.click();
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  expect(await storedAnswer(page, task)).toBeNull();
  await expect(page.locator(".ask-panel")).toHaveCount(0);
  await expect(page.locator(".toast", { hasText: `„Cache ${s}“` })).toBeVisible();
});

test("Beantwortet, noch nicht zurückgegeben: erneut antworten zeigt das Formular", async ({ page }) => {
  const { seeder, task, comment } = await seedAsk(page, CACHE_ASK);
  seeder.raw("comment", newId(), { task_id: task, body: "Eher Postgres?" });
  await seeder.push(page);
  const panel = page.locator(".ask-panel");
  await expect(panel.locator(".ask-answer")).toHaveText("Eher Postgres?");
  await panel.getByRole("button", { name: "Erneut antworten" }).click();
  // The form as before: the recommendation preselected, the focus on the first option.
  const first = panel.getByRole("group", { name: /Welches Backend für den Cache\?/ });
  await expect(first.getByRole("radio", { name: "SQLite" })).toBeChecked();
  await expect(first.getByRole("radio", { name: "SQLite" })).toBeFocused();
  await expect(panel.locator(".ask-answered")).toHaveCount(0);
  await first.getByRole("radio", { name: "Postgres" }).check();
  await panel.getByRole("group", { name: /Alte Einträge migrieren\?/ }).getByText("Ja", { exact: true }).click();
  await panel.getByRole("button", { name: "Antworten", exact: true }).click();
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
  const answer = (await storedAnswer(page, task))!;
  expect(answer.answers.ask_comment_id).toBe(comment);
  expect(answer.answers.answers).toEqual([
    { selected: ["Postgres"], other: null },
    { selected: ["Ja"], other: null },
  ]);
});

test("Alt-Rückfrage: ein Knopf „Antworten“, Zurückgeben als Textlink", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Alt ${s}`, area, { kind: "dev", repo: "example/app" });
  const task = seeder.task(`Alt ${s}`, { location: { kind: "project", id: project }, status: "feedback" });
  seeder.raw("comment", newId(), { task_id: task, body: "Rot oder Blau?", author: "claude-code" });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);
  await page.locator(`.ask-bar .ask-entry[data-task-id="${task}"] .ask-entry-open`).click();

  const panel = page.locator(".ask-panel");
  await expect(panel.locator(".ask-question")).toHaveText("Rot oder Blau?");
  await expect(panel.getByRole("button")).toHaveText(["Ganze Frage in den Kommentaren", "Antworten", "Ohne Antwort zurückgeben"]);
  await expect(panel.locator(".ask-foot")).toContainText("Schon im Chat beantwortet?");
  // Without a chat link, the head has none.
  await expect(panel.getByRole("link", { name: "Chat ↗" })).toHaveCount(0);
  await panel.getByRole("button", { name: "Ohne Antwort zurückgeben" }).click();
  await expect.poll(async () => (await entityFields(page, "task", task)).status).toBe("in_progress");
});

test("Rückfrage mobil: Optionen untereinander, Lese-Ansicht füllt den Schirm @mobile", async ({ page }) => {
  const { seeder, task } = await seedAsk(page, CACHE_ASK);
  const panel = page.locator(".ask-panel");
  const options = panel.getByRole("group", { name: /Alte Einträge migrieren\?/ }).locator(".ask-option");
  await expect(options).toHaveCount(3);
  const boxes = await Promise.all((await options.all()).map((o) => o.boundingBox()));
  for (let i = 1; i < boxes.length; i++) expect(boxes[i]!.y).toBeGreaterThanOrEqual(boxes[i - 1]!.y + boxes[i - 1]!.height - 1);
  // Tap targets of 44 px (layout rounds to a fraction below).
  for (const b of boxes) expect(b!.height).toBeGreaterThanOrEqual(43.9);

  // The draft reader takes the whole screen.
  seeder.raw("comment", newId(), { task_id: task, body: "Freigabe bitte.", author: "claude-code", ask: DRAFT_ASK });
  await seeder.push(page);
  await panel.getByRole("button", { name: /Entwurf lesen/ }).click();
  const reader = page.getByRole("dialog", { name: "ADR-0129: Freigaben je Server" });
  await expect(reader.locator(".md-content h1")).toBeVisible();
  const viewport = page.viewportSize()!;
  const box = (await reader.boundingBox())!;
  expect(box.width).toBeGreaterThanOrEqual(viewport.width - 1);
  expect(box.height).toBeGreaterThanOrEqual(viewport.height - 1);
  await expect(reader.getByRole("button", { name: "Schließen" })).toBeInViewport();
});

test("Rückfrage unter einer längst erledigten Aufgabe bleibt in Leiste und Board", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Alt ${s}`, area, { kind: "dev" });
  const other = seeder.project(`Neben ${s}`, area, { kind: "dev" });
  const loc = { kind: "project", id: project };
  const epic = seeder.task(`Epic zu ${s}`, { location: loc, status: "done" });
  const asking = seeder.task(`Frage offen ${s}`, { parent_id: epic, status: "feedback", ask_summary: "Rot oder Blau?" });
  seeder.task(`PR offen ${s}`, { parent_id: epic, status: "review" });
  const dropped = seeder.task(`Weg ${s}`, { location: loc, status: "dropped" });
  const below = seeder.task(`Frage darunter ${s}`, { parent_id: dropped, status: "feedback", ask_summary: "Trotzdem machen?" });
  const finished = seeder.task(`Ganz fertig ${s}`, { location: loc, status: "done" });
  seeder.task(`Auch fertig ${s}`, { parent_id: finished, status: "done" });
  // Newer done tasks would push the epic out of the folded column.
  for (let i = 1; i <= 6; i++) seeder.task(`Fertig ${i} ${s}`, { location: loc, status: "done" });
  await seeder.push(page);

  await openApp(page, `#/bereiche/project/${project}`);
  const done = page.locator('.board-column[data-status="done"]');
  await expect(done.locator(".card")).toHaveCount(6);
  await expect(done.locator(".card", { hasText: `Epic zu ${s}` })).toBeVisible();
  await expect(done.getByRole("button", { name: "2 weitere zeigen" })).toBeVisible();

  await page.clock.install({ time: Date.now() + 4 * 24 * 60 * 60 * 1000 });
  await reloadApp(page);
  // Only the epic with open work stays; the rest waits in the archive, which leaves the epic out.
  await expect(done.locator(".card .task-title")).toHaveText([`Epic zu ${s}`]);
  const bar = page.locator(".ask-bar");
  await expect(bar.locator(".ask-entry-text")).toHaveText(["Rot oder Blau?", "Trotzdem machen?"]);
  await done.getByRole("button", { name: "Ältere erledigte" }).click();
  const archive = page.getByRole("dialog", { name: "Ältere erledigte" });
  await expect(archive.locator(".task-row", { hasText: `Ganz fertig ${s}` })).toBeVisible();
  await expect(archive.locator(".task-row", { hasText: `Epic zu ${s}` })).toHaveCount(0);
  await archive.getByRole("button", { name: "Schließen" }).click();

  // The Dev board lists exactly what its badge counts (other tests may leave questions behind) …
  await openApp(page, "#/dev");
  const count = await page.locator('.nav-item[href="#/dev"] .nav-count').textContent();
  await expect(bar.getByRole("heading")).toHaveText(`Wartet auf dich · ${count}`);
  // … and still follows the project filter.
  const chip = (id: string) => page.locator(`[data-project-id="${id}"][aria-pressed]`);
  await chip(other).click();
  await expect(bar).toHaveCount(0);
  await chip(other).click();
  await chip(project).click();
  await expect(bar.locator(".ask-entry")).toHaveCount(2);
  await bar.locator(`.ask-entry[data-task-id="${below}"] .ask-entry-open`).click();
  await expect(page.locator(".detail-title")).toHaveValue(`Frage darunter ${s}`);
  await expect(bar.locator(`.ask-entry[data-task-id="${asking}"]`)).toBeVisible();
});
