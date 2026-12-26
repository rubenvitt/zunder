// Fokus der Woche in Heute (VCP-166): one plain, read-only line from Laterne. Edited only there;
// without a focus or without a connection the line is simply not there.

import { onCleanup, onMount, Show } from "solid-js";
import { isTauri, openExternal, openLaterne } from "../platform/runtime";
import { weekFocus } from "../state/week-focus";

export function WeekFocusLine() {
  const tracker = weekFocus();
  onMount(() => onCleanup(tracker.watch()));
  return (
    <Show when={tracker.focus()}>
      {(focus) => (
        <p class="week-focus">
          <span class="week-focus-label">Fokus der Woche:</span> <span class="week-focus-text">{focus().text}</span>
          <Show when={focus().url}>
            {(url) => (
              <>
                {" "}
                <a
                  class="week-focus-link"
                  href={url()}
                  target="_blank"
                  rel="noopener noreferrer"
                  title="Die Woche in Laterne öffnen (dort wird der Fokus gepflegt)"
                  onClick={(e) => {
                    // The app's webview opens nothing itself: on the iPhone the Laterne app does,
                    // otherwise (or without Laterne) the system browser.
                    if (!isTauri()) return;
                    e.preventDefault();
                    void openLaterne().then((opened) => opened || openExternal(url()));
                  }}
                >
                  in Laterne
                </a>
              </>
            )}
          </Show>
        </p>
      )}
    </Show>
  );
}
