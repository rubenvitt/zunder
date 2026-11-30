// Pasted screenshots (Cmd/Ctrl+V): uploaded to /api/files, written as Markdown
// `![Screenshot](/api/files/<sha256>)` and shown as images. Runs against the mock
// and the real server.

import { expect, test, type Locator, type Page } from "@playwright/test";
import { entityFields, openApp, prepare, row, Seeder, suffix } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await prepare(page);
});

/** A 1×1 PNG, base64. */
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
const IMAGE_MD = /^!\[Screenshot\]\(\/api\/files\/[0-9a-f]{64}\)$/;

/** Pastes a screenshot into the element like Cmd/Ctrl+V with an image on the clipboard. */
async function pasteScreenshot(target: Locator, text?: string) {
  await target.evaluate(
    (el, { png, text }) => {
      const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0));
      const data = new DataTransfer();
      data.items.add(new File([bytes], "image.png", { type: "image/png" }));
      if (text) data.setData("text/plain", text);
      el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    },
    { png: PNG, text },
  );
}

const detail = (page: Page) => page.getByRole("complementary", { name: "Aufgabendetail" });

/** An image that the browser actually loaded. */
async function expectLoaded(image: Locator) {
  await expect(image).toBeVisible();
  await expect.poll(() => image.evaluate((img: HTMLImageElement) => img.complete && img.naturalWidth)).toBe(1);
}

test("Schnellerfassung: Screenshot per Strg+V wird Teil der Beschreibung", async ({ page }) => {
  const s = suffix();
  await openApp(page);
  await page.keyboard.press("n");
  const input = page.getByLabel("Titel der neuen Aufgabe");
  await input.fill(`Fehlermeldung ${s}`);
  await pasteScreenshot(input);
  await expect(page.locator(".capture-images li")).toHaveCount(1);
  await expect(page.locator(".capture-images li.uploading")).toHaveCount(0);
  // The title stays as typed.
  await expect(input).toHaveValue(`Fehlermeldung ${s}`);
  await page.keyboard.press("Enter");
  await expect(page.locator(".toast", { hasText: "Erfasst in Inbox" })).toBeVisible();

  await page.keyboard.press("g");
  await page.keyboard.press("i");
  const taskRow = row(page, `Fehlermeldung ${s}`);
  const id = await taskRow.getAttribute("data-task-id");
  await expect.poll(async () => String((await entityFields(page, "task", id!)).description ?? "")).toMatch(IMAGE_MD);

  await taskRow.locator(".task-main").click();
  await expectLoaded(detail(page).locator("img.md-image"));
});

test("Schnellerfassung: nur ein Screenshot reicht, × entfernt ihn wieder", async ({ page }) => {
  await openApp(page);
  await page.keyboard.press("n");
  const input = page.getByLabel("Titel der neuen Aufgabe");
  const submit = page.getByRole("button", { name: /Erfassen/ });
  await expect(submit).toBeDisabled();

  await pasteScreenshot(input);
  await expect(page.locator(".capture-images li:not(.uploading)")).toHaveCount(1);
  await expect(submit).toBeEnabled();
  await page.getByRole("button", { name: "Bild entfernen" }).click();
  await expect(page.locator(".capture-images li")).toHaveCount(0);
  await expect(submit).toBeDisabled();

  // Text on the clipboard wins (e.g. spreadsheet cells that come with a picture).
  await pasteScreenshot(input, "A1");
  await expect(page.locator(".capture-images li")).toHaveCount(0);

  await pasteScreenshot(input);
  await expect(page.locator(".capture-images li:not(.uploading)")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(page.locator(".toast", { hasText: "Erfasst in Inbox" })).toBeVisible();
});

test("Beschreibung und Kommentar: Screenshot einfügen", async ({ page }) => {
  const s = suffix();
  const seeder = new Seeder();
  const id = seeder.task(`Bildfehler ${s}`, { location: { kind: "loose" } });
  await seeder.push(page);
  await openApp(page, "#/lose");
  await row(page, `Bildfehler ${s}`).locator(".task-main").click();
  await expect(detail(page)).toBeVisible();

  const description = detail(page).getByRole("textbox", { name: "Beschreibung (Markdown)" });
  await description.click();
  await page.keyboard.type("Siehe Bild:");
  await pasteScreenshot(description);
  await expectLoaded(description.locator("img.md-image"));
  await detail(page).locator("h3", { hasText: "Links" }).click();
  await expect
    .poll(async () => String((await entityFields(page, "task", id)).description ?? ""))
    .toMatch(/^Siehe Bild:!\[Screenshot\]\(\/api\/files\/[0-9a-f]{64}\)$/);

  const comment = detail(page).getByLabel("Neuer Kommentar");
  await comment.fill("Vorher: ");
  await pasteScreenshot(comment);
  await expect(comment).toHaveValue(/^Vorher: !\[Screenshot\]\(\/api\/files\/[0-9a-f]{64}\)$/);
  await page.getByRole("button", { name: "Kommentieren" }).click();
  await expectLoaded(detail(page).locator(".comment-body img.md-image"));
});
