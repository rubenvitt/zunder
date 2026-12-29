// Claude's proposals (ZUN-74): a quiet line under the goal in the detail, taken over with a tap
// while the field is empty; the folded block "Vorschläge" under Heute, a tap appends the task to
// the day; thresholds and follow rate in the settings. The proposals themselves come from MCP, so
// their answers are stubbed in the browser (mock and real backend behave the same; the server side
// is covered by crates/zunder-server/tests/proposals.rs).

import { expect, test, type Page } from "@playwright/test";
import { localDate } from "../src/sync/dates";
import { entityFields, newId, openApp, prepare, reloadApp, row, Seeder, suffix } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await prepare(page);
});

const loose = { kind: "loose" };
const detail = (page: Page) => page.getByRole("complementary", { name: "Aufgabendetail" });

function proposal(taskId: string, extra: Record<string, unknown>) {
  return { task_id: taskId, value: null, confidence: 0.6, reason: "Titel nennt Laufen.", agent: "claude-code@test", auto: false, created_at: Date.now(), ...extra };
}

async function remove(page: Page, tasks: string[], goals: string[] = []): Promise<void> {
  const seeder = new Seeder();
  for (const id of tasks) seeder.raw("task", id, { deleted: true });
  for (const id of goals) seeder.raw("goal", id, { deleted: true });
  await seeder.push(page);
}

test("Ziel-Vorschlag steht leise unter dem Ziel und gilt mit einem Tipp", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const sport = seeder.raw("goal", newId(), { name: `Sport ${s}`, emoji: "🏃", state: "active" });
  const open = seeder.task(`Laufen ${s}`, { location: loose });
  const auto = seeder.task(`Dehnen ${s}`, { location: loose, goal_id: sport });
  await seeder.push(page);
  await page.route("**/api/tasks/*/proposals", (route) => {
    const id = decodeURIComponent(new URL(route.request().url()).pathname.split("/")[3] ?? "");
    if (id === open) return route.fulfill({ json: { goal: proposal(open, { value: sport, confidence: 0.6 }) } });
    if (id === auto) return route.fulfill({ json: { goal: proposal(auto, { value: sport, confidence: 0.95, auto: true, reason: "Dehnen gehört zum Sport." }) } });
    return route.fulfill({ json: { goal: null } });
  });
  try {
    await openApp(page, "#/lose");
    await row(page, `Dehnen ${s}`).locator(".task-main").click();
    const autoHint = detail(page).getByTestId("goal-proposal");
    await expect(autoHint).toHaveText(`Claude: 🏃 Sport ${s}. Dehnen gehört zum Sport. (sicher 0,95, automatisch gesetzt)`);
    await expect(detail(page).getByRole("button", { name: /Claude:/ })).toHaveCount(0);

    await row(page, `Laufen ${s}`).locator(".task-main").click();
    const hint = detail(page).getByRole("button", { name: `Claude: 🏃 Sport ${s}. Titel nennt Laufen. (sicher 0,6)` });
    await expect(hint).toBeVisible();
    await hint.click();
    await expect(detail(page).getByLabel("Ziel", { exact: true })).toHaveValue(sport);
    await expect.poll(async () => (await entityFields(page, "task", open)).goal_id).toBe(sport);
    // Set now: the hint stays, but takes nothing over any more.
    await expect(detail(page).getByTestId("goal-proposal")).toBeVisible();
    await expect(detail(page).getByRole("button", { name: /Claude:/ })).toHaveCount(0);
  } finally {
    await remove(page, [open, auto], [sport]);
  }
});

test("Vorschläge unter Heute sind eingeklappt, ein Tipp hängt sie an", async ({ page }) => {
  const s = suffix();
  const today = localDate(new Date());
  const seeder = new Seeder();
  const planned = seeder.task(`Geplant ${s}`, { location: loose, planned_on: today, day_rank: "00005" });
  const unsure = seeder.task(`Vielleicht ${s}`, { location: loose });
  await seeder.push(page);
  await page.route("**/api/today/proposals*", (route) =>
    route.fulfill({
      json: {
        date: today,
        min_confidence: 0.9,
        entries: [
          proposal(planned, { day: today, value: "0", confidence: 0.95, auto: true, reason: "Steht seit Tagen an." }),
          proposal(unsure, { day: today, value: "1", confidence: 0.5, reason: "Könnte heute passen." }),
        ],
      },
    }),
  );
  try {
    await openApp(page, "#/heute");
    // The real backend's login already loaded Heute, before the stub: load it again.
    await reloadApp(page);
    const block = page.getByTestId("today-proposals");
    await expect(block).toBeVisible();
    await expect(block).not.toHaveAttribute("open", "");
    // No count, no badge: only the word.
    await expect(block.locator("summary")).toHaveText("Vorschläge");
    await block.locator("summary").click();
    const entry = block.getByRole("button", { name: /Vielleicht/ });
    await expect(entry).toContainText("Könnte heute passen. (sicher 0,5)");
    await expect(block).not.toContainText(`Geplant ${s}`);
    await entry.click();
    await expect(row(page, `Vielleicht ${s}`)).toBeVisible();
    await expect.poll(async () => (await entityFields(page, "task", unsure)).planned_on).toBe(today);
    await expect(page.getByTestId("today-proposals")).toHaveCount(0);

    // The reason for a planned task shows only in its detail.
    await expect(page.locator(".task-list").getByText("Steht seit Tagen an.")).toHaveCount(0);
    await page.getByText(`Geplant ${s}`).first().click();
    await expect(detail(page).getByTestId("day-reason")).toHaveText("Claude: Steht seit Tagen an. (sicher 0,95)");
  } finally {
    await remove(page, [planned, unsure]);
  }
});

test("Einstellungen zeigen Schwellen und Folgequote für Ziel und Heute", async ({ page }) => {
  await openApp(page, "#/einstellungen");
  const section = page.getByRole("region", { name: "Vorschläge" });
  await expect(section.getByRole("heading", { name: "Claude: Ziel und Heute" })).toBeVisible();
  await expect(section.getByTestId("claude-stats")).toContainText("Ziel:");
  await expect(section.getByTestId("claude-stats")).toContainText("Heute:");
  // Jev stays in the same section.
  await expect(section.getByRole("region", { name: "Jev" })).toBeVisible();

  const goal = section.getByLabel("Schwelle Ziel");
  await expect(goal).toHaveValue("0,9");
  await goal.fill("0,75");
  await section.getByRole("button", { name: "Schwellen speichern" }).click();
  await expect(page.getByText("Schwellen gespeichert.")).toBeVisible();
  const saved = await page.request.get("/api/settings/ki");
  expect((await saved.json()).goal_min_confidence).toBe(0.75);
  await page.request.put("/api/settings/ki", { data: { goal_min_confidence: null }, headers: { "X-Zunder-Client": "web" } });
});
