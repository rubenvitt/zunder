import { render } from "solid-js/web";
import { App } from "./App";
// Bundled, so the app looks the same offline and in the Tauri shell (SIL OFL 1.1).
import "@fontsource-variable/geist/wght.css";
import "@fontsource-variable/geist-mono/wght.css";
import "./styles.css";
import "./mono.css";

render(() => <App />, document.getElementById("root")!);
