import { onCleanup, onMount } from "solid-js";

import { kitchenShown } from "./theme";

// The kitchen and expo displays run dark by default (docs/roadmap.md P6): legible at two metres, on
// a dedicated panel. Rather than a second theme system, such a screen takes over the root theme
// while it is mounted, in dark or in what was chosen on such a screen, and gives the device's own
// back on the way out, so a POS terminal that happens to open the KDS route does not keep it.
export function useDarkTakeover(): void {
  onMount(() => kitchenShown(1));
  onCleanup(() => kitchenShown(-1));
}
