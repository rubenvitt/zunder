// Runtime detection without any Tauri code: the browser bundle only carries
// this check, the Tauri bridge (platform/tauri.ts) is loaded on demand.

/** True inside the Tauri app's webview (Tauri 2 injects __TAURI_INTERNALS__). */
export function isTauri(): boolean {
  return typeof window !== "undefined" && !!(window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
}

/**
 * Opens an external link in a new tab, or in the app in the system browser
 * (via tauri-plugin-opener; window.open does nothing in the webview).
 */
export function openExternal(url: string): void {
  const internals = (window as { __TAURI_INTERNALS__?: { invoke(cmd: string, args: Record<string, unknown>): Promise<unknown> } }).__TAURI_INTERNALS__;
  if (internals) void internals.invoke("plugin:opener|open_url", { url }).catch(() => undefined);
  else window.open(url, "_blank", "noopener,noreferrer");
}

const LATERNE = "dev.rubeen.cockpit://heute";

/**
 * On the iPhone the day lives in the Laterne app: opens it there and resolves
 * to true. Resolves to false elsewhere, or when Laterne is not installed.
 */
export async function openLaterne(waitMs = 700): Promise<boolean> {
  if (!isTauri() || !/iPhone/.test(navigator.userAgent)) return false;
  // iOS does not report a missing app; if it opened, Zunder is in the background.
  const left = new Promise<boolean>((resolve) => {
    const onChange = () => document.hidden && done(true);
    const timer = setTimeout(() => done(false), waitMs);
    const done = (opened: boolean) => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onChange);
      resolve(opened);
    };
    document.addEventListener("visibilitychange", onChange);
  });
  openExternal(LATERNE);
  return left;
}
