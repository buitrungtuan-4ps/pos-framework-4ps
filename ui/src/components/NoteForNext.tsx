// The note for the next dish added (ADR-0157), as a button that opens its field (step 0.6). The
// order screen's.
//
// Drawn open, the field and its hint cost every order screen about 170 px above the menu, for a
// note most dishes never get. Closed, it is one row: the button says what the next dish will carry,
// or that it can carry a note. Opening it puts the cursor in the field. The note rides with the next
// dish and then clears, and the field closes with it unless the cursor is still in it.

import { Show, createEffect, createSignal, on } from "solid-js";

import { t } from "../i18n";

export function NoteForNext(props: {
  /** The note as typed so far; empty for none. */
  readonly note: string;
  readonly onNote: (note: string) => void;
  /** No dish can be added now: a bill is open, sold-out marking is on, or this person may not add. */
  readonly disabled: boolean;
}) {
  const [open, setOpen] = createSignal(false);
  let field: HTMLInputElement | undefined;
  const openNote = () => setOpen((shown) => !shown);
  createEffect(
    on(
      () => props.note,
      (now, before) => {
        if (before !== undefined && before !== "" && now === "" && document.activeElement !== field) {
          setOpen(false);
        }
      },
    ),
  );
  return (
    <div class="mb-3">
      <button
        type="button"
        class="min-h-touch w-full truncate rounded-token border border-line bg-surface px-3 text-start text-sm text-ink-muted disabled:opacity-50"
        aria-expanded={open()}
        aria-controls="line-note"
        disabled={props.disabled}
        data-step="openNote"
        onClick={() => openNote()}
      >
        {props.note.trim() === "" ? t("order.note_for_next") : t("order.note", { note: props.note.trim() })}
      </button>
      {/* 200 characters is the edge's limit; the field stops there rather than letting the edge
          refuse the add. */}
      <Show when={open()}>
        <label class="mt-2 block">
          <span class="sr-only">{t("order.note_for_next")}</span>
          <input
            ref={(element) => {
              field = element;
              queueMicrotask(() => element.focus());
            }}
            id="line-note"
            type="text"
            maxLength={200}
            class="min-h-touch w-full rounded-token border border-line bg-surface px-3 text-ink"
            aria-describedby="line-note-hint"
            value={props.note}
            disabled={props.disabled}
            onInput={(event) => props.onNote(event.currentTarget.value)}
          />
          <span id="line-note-hint" class="text-xs text-ink-muted">
            {t("order.note_hint")}
          </span>
        </label>
      </Show>
    </div>
  );
}
