// The till's money pad (`docs/ui-ux.md` §2, "On-screen keyboard"; migration plan step 3.2): digits
// in calculator order, 56 px keys, clear and backspace, a `000` key where the caller asks for one,
// and a row of note keys where the caller passes them. `../components/Keypad.tsx` decides those from
// the store; this draws them and holds no words of its own.
//
// **It types into one field, and says which** (`target`). One pad serves a panel or a sheet, and
// the field it fills is the one the screen binds it to: the field last focused where there are
// several, the only one where there is one. The pad names it with `aria-controls` and
// `data-bound-to`, and the field carries the mark (`data-bound`, the focus colour on its border,
// as `PinField` does), so the person sees where the next key lands even after the caret has gone.
//
// Pressing a key never takes the caret out of that field: `pointerdown` is where a button steals
// focus, so that is where it is refused, and `click` still types. The keys are drawn with `For`, not
// `Index`, which Solid 2 drops.

import { For, Show, type JSX } from "solid-js";

/** The keys, in calculator order: 7-8-9 on top, zero on the bottom row. */
const DIGITS = ["7", "8", "9", "4", "5", "6", "1", "2", "3"] as const;

/** A key that adds one note to what is typed, in the whole units the field holds. */
export interface NoteKey {
  readonly label: string;
  readonly units: number;
}

/** What the pad's keys are called, in the operator's language. */
export interface KeypadWords {
  /** The group's name for a screen reader. */
  readonly label: string;
  /** Clear's name for a screen reader, and what its key shows. */
  readonly clear: string;
  readonly clearShort: string;
  readonly backspace: string;
}

/** The next value after pressing `digits` on `value`: a leading zero is dropped, `000` on nothing is `0`. */
export function pressDigits(value: string, digits: string): string {
  const next = (value === "0" ? "" : value) + digits;
  return /^0+$/.test(next) ? "0" : next;
}

/** The note keys above the digits, where there are any. */
function NoteRow(props: { notes: readonly NoteKey[]; hold: (event: PointerEvent) => void; onNote: (units: number) => void }): JSX.Element {
  return (
    <Show when={props.notes.length > 0}>
      <div class="mt-2 grid grid-cols-4 gap-2" data-outcome="keypad-notes">
        <For each={props.notes}>
          {(note) => (
            <button type="button" class="min-h-touch rounded-token border border-line bg-surface text-sm tabular-nums" onPointerDown={(event) => props.hold(event)} onClick={() => props.onNote(note.units)}>
              {note.label}
            </button>
          )}
        </For>
      </div>
    </Show>
  );
}

const KEY =
  "min-h-keypad-key rounded-token border border-line bg-surface-raised text-xl font-semibold text-ink active:bg-surface focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus";

export interface KeypadProps {
  /** The digits entered so far. */
  readonly value: string;
  /** Called with the next value; the caller owns the state, as it owns the field. */
  readonly onChange: (next: string) => void;
  readonly words: KeypadWords;
  /** Offer `000`, for a currency with no minor unit; never for a percentage. */
  readonly thousands?: boolean;
  /** Note keys above the digits, each adding one note. */
  readonly notes?: readonly NoteKey[];
  /** The id of the field this pad types into. */
  readonly target?: string | undefined;
  readonly "data-step"?: string | undefined;
}

export function Keypad(props: KeypadProps): JSX.Element {
  const press = (digits: string) => props.onChange(pressDigits(props.value, digits));
  const addNote = (units: number) => {
    const typed = /^\d+$/.test(props.value) ? Number(props.value) : 0;
    props.onChange(String(typed + units));
  };
  const hold = (event: PointerEvent) => event.preventDefault();
  const thousands = () => props.thousands === true;
  return (
    <div role="group" aria-label={props.words.label} aria-controls={props.target} data-bound-to={props.target} data-step={props["data-step"]}>
      <NoteRow notes={props.notes ?? []} hold={hold} onNote={addNote} />
      <div class={`mt-2 grid gap-2 ${thousands() ? "grid-cols-4" : "grid-cols-3"}`}>
        <For each={DIGITS}>
          {(digit) => (
            <button type="button" class={KEY} onPointerDown={hold} onClick={() => press(digit)}>
              {digit}
            </button>
          )}
        </For>
        <button type="button" class={`${KEY} ${thousands() ? "col-start-4 row-start-2" : ""}`} onPointerDown={hold} aria-label={props.words.clear} onClick={() => props.onChange("")}>
          {props.words.clearShort}
        </button>
        <button type="button" class={`${KEY} ${thousands() ? "col-span-3" : ""}`} onPointerDown={hold} onClick={() => press("0")}>
          0
        </button>
        <button
          type="button"
          class={`${KEY} ${thousands() ? "col-start-4 row-start-1" : ""}`}
          onPointerDown={hold}
          aria-label={props.words.backspace}
          onClick={() => props.onChange(props.value.slice(0, -1))}
        >
          ⌫
        </button>
        <Show when={thousands()}>
          <button type="button" class={`${KEY} col-start-4 row-start-3 row-span-2`} onPointerDown={hold} onClick={() => press("000")}>
            000
          </button>
        </Show>
      </div>
    </div>
  );
}
