// Two to four modes of one field, exactly one of them on (`docs/ui-ux.md` §2, migration plan step
// 3.2): a discount by amount or by percentage. The chosen mode is filled in the selected tint and
// carries a check beside its label, so the choice is never colour alone.
//
// A radio group to a screen reader and to a keyboard: Tab reaches the chosen mode only, and the
// arrow keys move the choice, wrapping at the ends (roving focus, `docs/ui-ux.md` §2). A tap
// chooses. Choosing the mode already on calls nothing. Drawn with `For`, not `Index`, which Solid 2
// drops.
//
// Pure, as the kit's rule asks: it holds no words. The caller passes the group's name and each
// mode's label, and takes each change back. A mode that is a declared tap (`scripts/step-tasks.mjs`)
// names its `step`, which its button carries as `data-step`; the step gate counts it where the
// caller's `onChange` calls that action (`scripts/step-scan.mjs`).

import { For, Show, type JSX } from "solid-js";

/** One mode: what it is, and what it is called in the operator's language. */
export interface Segment<T extends string> {
  readonly value: T;
  readonly label: string;
  /** The `data-step` of this mode's button, where choosing it is a declared tap (ADR-0109). */
  readonly step?: string;
}

export function SegmentedControl<T extends string>(props: {
  /** What the modes choose between, for a screen reader. */
  readonly label: string;
  /** Two to four modes, in the order drawn. */
  readonly segments: readonly Segment<T>[];
  readonly value: T;
  readonly onChange: (next: T) => void;
  /** Placement only (`docs/ui-ux.md` §2). */
  readonly class?: string;
  readonly "data-step"?: string;
}): JSX.Element {
  let group: HTMLDivElement | undefined;
  const choose = (next: T) => {
    if (next !== props.value) {
      props.onChange(next);
    }
  };
  // The arrows move the choice and the focus with it; the group wraps at both ends.
  const step = (event: KeyboardEvent, index: number) => {
    const by = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 0;
    const count = props.segments.length;
    const next = props.segments[(index + by + count) % count];
    if (by === 0 || next === undefined) {
      return;
    }
    event.preventDefault();
    choose(next.value);
    group?.querySelectorAll<HTMLElement>("[role=radio]")[(index + by + count) % count]?.focus();
  };
  return (
    <div
      ref={(element) => (group = element)}
      role="radiogroup"
      aria-label={props.label}
      class={`grid auto-cols-fr grid-flow-col gap-2 ${props.class ?? ""}`}
      data-segmented=""
      data-step={props["data-step"]}
    >
      <For each={props.segments}>
        {(segment, index) => (
          <SegmentButton label={segment.label} step={segment.step} on={segment.value === props.value} onClick={() => choose(segment.value)} onKeyDown={(event) => step(event, index())} />
        )}
      </For>
    </div>
  );
}

/** One mode: a radio, reached by Tab only while it is the one on. */
function SegmentButton(props: { label: string; step: string | undefined; on: boolean; onClick: () => void; onKeyDown: (event: KeyboardEvent) => void }): JSX.Element {
  return (
    <button
      type="button"
      role="radio"
      aria-checked={props.on}
      tabindex={props.on ? 0 : -1}
      class={`inline-flex min-h-touch items-center justify-center gap-2 rounded-token border px-3 ${
        props.on ? "border-selected-ink bg-selected font-semibold text-selected-ink" : "border-line bg-surface"
      }`}
      data-selected={props.on ? "" : undefined}
      data-step={props.step}
      onClick={() => props.onClick()}
      onKeyDown={(event) => props.onKeyDown(event)}
    >
      <Show when={props.on}>
        <Check />
      </Show>
      {props.label}
    </button>
  );
}

/** The mark on the chosen mode, beside its label. */
function Check(): JSX.Element {
  return (
    <svg class="size-4 shrink-0" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M3 8.5l3 3 7-7" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  );
}
