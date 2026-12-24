// Fokus der Woche in Heute (VCP-166): Laterne sets it over MCP, Heute shows one read-only line.
// The answer of `GET /api/week-focus` is stubbed in the browser, so mock and real backend behave
// the same (the server side is covered by crates/zunder-server/tests/week_focus.rs).

import { expect, test } from "@playwright/test";
import { openApp, prepare } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await prepare(page);
});

/** This ISO week; browser and test process both run in TZ=Europe/Berlin (playwright.config). */
function thisWeek(): string {
  const d = new Date();
  const date = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
  const day = date.getUTCDay() || 7;
  date.setUTCDate(date.getUTCDate() + 4 - day);
  const week = Math.ceil(((date.getTime() - Date.UTC(date.getUTCFullYear(), 0, 1)) / 86_400_000 + 1) / 7);
  return `${date.getUTCFullYear()}-W${String(week).padStart(2, "0")}`;
}

test("Heute zeigt den Fokus der Woche mit Link zu Laterne", async ({ page }) => {
  const week = thisWeek();
  await page.route("**/api/week-focus", (route) =>
    route.fulfill({
      json: { week, text: "Workshop am Mittwoch halten", url: `https://laterne.test/?woche=${week}`, updated_at: "2026-12-23T08:00:00Z" },
    }),
  );
  await openApp(page, "#/heute");
  const line = page.locator(".week-focus");
  await expect(line).toHaveText("Fokus der Woche: Workshop am Mittwoch halten in Laterne");
  const link = line.getByRole("link", { name: "in Laterne" });
  await expect(link).toHaveAttribute("href", `https://laterne.test/?woche=${week}`);
  await expect(link).toHaveAttribute("target", "_blank");
});

test("ohne Fokus oder ohne Verbindung bleibt die Zeile weg", async ({ page }) => {
  await page.route("**/api/week-focus", (route) => route.fulfill({ json: null }));
  await openApp(page, "#/heute");
  await expect(page.getByRole("heading", { name: "Heute" })).toBeVisible();
  await expect(page.locator(".week-focus")).toHaveCount(0);

  await page.unroute("**/api/week-focus");
  await page.route("**/api/week-focus", (route) => route.abort("internetdisconnected"));
  await page.reload();
  await expect(page.getByRole("heading", { name: "Heute" })).toBeVisible();
  await expect(page.locator(".week-focus")).toHaveCount(0);
  await expect(page.getByText("Fokus der Woche")).toHaveCount(0);
});
