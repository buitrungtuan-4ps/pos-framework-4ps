import { onCleanup, onMount } from "solid-js";

import { applyTheme } from "./theme";

// The kitchen and expo displays run dark by default (docs/roadmap.md P6): legible at two metres, on
// a dedicated panel. Rather than a second theme system, such a screen takes over the root theme
// while it is mounted and gives the device's own back on the way out, so a POS terminal that happens
// to open the KDS route does not keep the dark theme afterward.
export function useDarkTakeover(): void {
  onMount(() => {
    document.documentElement.dataset["theme"] = "dark";
  });
  onCleanup(applyTheme);
}
