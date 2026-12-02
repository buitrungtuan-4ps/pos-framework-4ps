// What a store's software is too old for, said once (UX Phase 1, ux-hq #4 and #20, ux-global #12).
//
// Shared settings drew one sentence per setting a store's release could not read — 21 to 29
// stacked "Hidden … runs version 0.0.0" lines above a screen with one setting on it — and Devices
// drew up to four. One line now says how many are hidden and why, and the sentences are one click
// away. A single notice is still shown as itself: a summary of one says less than the one.

import { For, Show } from "solid-js";

import { t } from "../i18n";

/** The notices `lines`, folded under one summary line when there is more than one. */
export function HiddenNotices(props: { lines: readonly string[]; store: string; class?: string }) {
  const box = () =>
    `rounded-token border border-line bg-surface-raised px-3 py-2 text-sm text-ink ${props.class ?? ""}`;
  return (
    <Show when={props.lines.length > 0}>
      <Show when={props.lines.length > 1} fallback={<p role="status" class={box()}>{props.lines[0]}</p>}>
        <details role="status" class={box()} data-testid="hidden-notices">
          <summary class="cursor-pointer select-none">
            {t("notices.hiddenSummary", { count: props.lines.length, store: props.store })}
          </summary>
          <ul class="mt-2 flex list-disc flex-col gap-1 pl-5 text-ink-muted">
            <For each={props.lines}>{(line) => <li>{line}</li>}</For>
          </ul>
        </details>
      </Show>
    </Show>
  );
}
