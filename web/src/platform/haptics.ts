// Haptic feedback in the app (tauri-plugin-haptics: iOS and Android; a no-op on desktop).
// Outside the app nothing happens: the browser has no reliable haptics, and a phone that
// buzzes on a web page feels wrong. Like openExternal, this goes straight through
// __TAURI_INTERNALS__, so the browser bundle carries no Tauri code.
//
// Few, distinct kinds, each tied to a meaning, never to decoration:
//   select  a choice moved (tab, slide over the tab bar)
//   tick    a threshold was crossed (swipe far enough, drag picked up or dropped)
//   impact  something heavier happened (long press opens a menu, swipe committed)
//   success a task is done or captured
//   warning a task was dropped or deleted

export type Haptic = "select" | "tick" | "impact" | "success" | "warning";

type Invoke = (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;

function invoker(): Invoke | null {
  if (typeof window === "undefined") return null;
  const internals = (window as { __TAURI_INTERNALS__?: { invoke: Invoke } }).__TAURI_INTERNALS__;
  return internals ? internals.invoke.bind(internals) : null;
}

const COMMANDS: Record<Haptic, [string, Record<string, unknown>?]> = {
  select: ["plugin:haptics|selection_feedback"],
  tick: ["plugin:haptics|impact_feedback", { style: "light" }],
  impact: ["plugin:haptics|impact_feedback", { style: "medium" }],
  success: ["plugin:haptics|notification_feedback", { type: "success" }],
  warning: ["plugin:haptics|notification_feedback", { type: "warning" }],
};

/** Plays a haptic in the app; fire and forget, never throws. */
export function haptic(kind: Haptic): void {
  const invoke = invoker();
  if (!invoke) return;
  const [cmd, args] = COMMANDS[kind];
  void invoke(cmd, args).catch(() => undefined);
}
