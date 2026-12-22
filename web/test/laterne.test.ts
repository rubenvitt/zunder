import { afterEach, expect, it, vi } from "vitest";
import { openLaterne } from "../src/platform/runtime";

function phone(installed: boolean, userAgent = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X)") {
  const doc = Object.assign(new EventTarget(), { hidden: false });
  const invoke = vi.fn(async () => {
    if (!installed) return;
    doc.hidden = true;
    doc.dispatchEvent(new Event("visibilitychange"));
  });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("navigator", { userAgent });
  vi.stubGlobal("window", { __TAURI_INTERNALS__: { invoke } });
  return invoke;
}

afterEach(() => vi.unstubAllGlobals());

it("opens the day in Laterne on the iPhone", async () => {
  const invoke = phone(true);
  expect(await openLaterne(20)).toBe(true);
  expect(invoke).toHaveBeenCalledWith("plugin:opener|open_url", { url: "dev.rubeen.cockpit://heute" });
});

it("stays in Zunder without Laterne and on other devices", async () => {
  phone(false);
  expect(await openLaterne(20)).toBe(false);
  const invoke = phone(true, "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)");
  expect(await openLaterne(20)).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});
