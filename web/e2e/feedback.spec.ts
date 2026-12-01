// Rückfrage (status feedback, dev projects): the bar "Wartet auf dich" shows what asks, the detail
// answers and hands back in one go, Dev counts the open questions; parents follow their subtasks.

import { expect, test } from "@playwright/test";
import { card, entityFields, newId, openApp, prepare, Seeder, suffix } from "./fixtures";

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
  await expect(panel.getByRole("link", { name: "Im Chat antworten ↗" })).toHaveAttribute("href", rootChat);

  // Answering from the detail writes the comment and hands the task back: it leaves the bar.
  const send = panel.getByRole("button", { name: "Antworten und zurückgeben" });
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
