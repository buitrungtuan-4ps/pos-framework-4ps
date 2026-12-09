// One line saying what an act just did, where the act leaves nothing else on screen to say it: a
// removed dish leaves the order rather than staying struck through (ADR-0263, UX Phase 4), so the
// till says "Removed Iced tea" for a few seconds instead. Polite, so a screen reader reads it after
// whatever it is reading; one at a time, the newest replacing the last.

import { createSignal, Show } from "solid-js";

/** How long a notice stays, in milliseconds. */
const SHOWN_MS = 4000;

const [notice, setNotice] = createSignal<{ text: string; outcome: string } | null>(null);
let clearing: ReturnType<typeof setTimeout> | undefined;

/** Shows `text` for a few seconds, marked `outcome` for the replays. */
export function announce(text: string, outcome: string): void {
  clearTimeout(clearing);
  setNotice({ text, outcome });
  clearing = setTimeout(() => setNotice(null), SHOWN_MS);
}

/** The notice line, drawn once by the shell. */
export function ActNotice() {
  return (
    <p role="status" aria-live="polite" class="px-4 text-sm text-ink-muted empty:hidden">
      <Show when={notice()}>{(shown) => <span data-outcome={shown().outcome}>{shown().text}</span>}</Show>
    </p>
  );
}
