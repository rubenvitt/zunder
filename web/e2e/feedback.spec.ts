// Rückfrage (status feedback, dev projects): the board shows who asks what, the detail answers
// and hands back in one go, Dev counts the open questions; parents follow their subtasks.

import { expect, test } from "@playwright/test";
import { card, entityFields, newId, openApp, prepare, Seeder, suffix } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await prepare(page);
});

test("Rückfrage: Karte zeigt die Frage, Antworten gibt die Aufgabe zurück", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const area = seeder.area(`Arbeit ${s}`);
  const project = seeder.project(`Frage ${s}`, area, { kind: "dev", repo: "example/app" });
  const loc = { kind: "project", id: project };
  const asking = seeder.task(`Sortierung ${s}`, { location: loc, status: "feedback" });
  seeder.raw("comment", newId(), { task_id: asking, body: "Soll die Liste **nach Datum** oder nach Rang sortieren?", author: "claude-code" });
  const epic = seeder.task(`Epic ${s}`, { location: loc, status: "in_progress" });
  seeder.task(`Teil mit Frage ${s}`, { parent_id: epic, status: "feedback" });
  await seeder.push(page);
  await openApp(page, `#/bereiche/project/${project}`);

  // The card lies in "In Arbeit" with a marker.
  const column = page.locator('.board-column[data-status="in_progress"]');
  const c = card(page, `Sortierung ${s}`);
  await expect(column.locator(".card", { hasText: `Sortierung ${s}` }).locator(".card-asking")).toHaveText("Rückfrage");

  // A subtask that asks shows on its root card and opens the subtask.
  const below = card(page, `Epic ${s}`).locator(".ask-below");
  await expect(below).toContainText("Rückfrage in");
  await below.click();
  await expect(page.locator(".detail-title")).toHaveValue(`Teil mit Frage ${s}`);

  // Dev in the sidebar counts both questions.
  await expect(page.locator('.nav-item[href="#/dev"] .nav-count')).toHaveText("2");

  // Answering from the detail writes the comment and hands the task back.
  await c.click();
  const panel = page.locator(".ask-panel");
  await expect(panel.getByRole("heading", { name: "Wartet auf deine Antwort" })).toBeVisible();
  await expect(panel.locator(".ask-question")).toContainText("nach Datum");
  const send = panel.getByRole("button", { name: "Antworten und zurückgeben" });
  await expect(send).toBeDisabled();
  await panel.getByLabel("Antwort auf die Rückfrage").fill("Nach Datum, neueste zuerst.");
  await send.click();

  await expect(page.locator('.board-column[data-status="in_progress"] .card', { hasText: `Sortierung ${s}` })).toBeVisible();
  await expect(panel).toHaveCount(0);
  await expect(page.locator(".comment", { hasText: "Nach Datum, neueste zuerst." })).toBeVisible();
  await expect.poll(async () => (await entityFields(page, "task", asking)).status).toBe("in_progress");
  await expect(page.locator('.nav-item[href="#/dev"] .nav-count')).toHaveText("1");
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
