import { render } from "solid-js/web";

import { App } from "./App";
import { listenForStaleBuild } from "./lib/stale-build";
import { applyTheme, theme } from "./lib/theme";
import "./app.css";

const root = document.getElementById("root");
if (root === null) {
  throw new Error("the #root element is missing from index.html");
}

// The operator's theme, before the first paint rather than in an effect after it. `App` sets
// `<html lang>` in a `createEffect` and that is fine — a late `lang` is invisible — but a late
// `data-theme` is a flash of the palette the operator did not choose, on every load.
applyTheme(theme(), document.documentElement);

// A tab older than the server's build fails to load a screen's chunk; say "reload" instead of
// leaving a broken screen (`lib/stale-build.ts`).
listenForStaleBuild();

render(() => <App />, root);
