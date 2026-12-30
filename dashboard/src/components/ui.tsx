// The dashboard's small component kit, built only from the design tokens (ADR-0060 reuses the P6
// token set): one radius, one border, the token colour roles, the 48px touch minimum. None of these
// carry user-visible text of their own — every label, placeholder and message is passed in already
// translated by the caller, bar the picker's spoken count, which reads `picker.resultCount`.

import type { JSX, ParentProps } from "solid-js";
import {
  createMemo,
  createSignal,
  createUniqueId,
  For,
  Show,
  splitProps,
} from "solid-js";

import { t } from "../i18n";
import { useClickOutside } from "../lib/dismiss";
import { formatMinor, parseMoney } from "../lib/format";
import { exponentFor } from "../state/money";

/** A titled panel. `title` is already-translated text; `actions` sits on the header's right. */
export function Card(props: ParentProps<{ title: string; actions?: JSX.Element }>) {
  return (
    <section class="rounded-token border border-line bg-surface shadow-raised">
      <header class="flex items-center justify-between gap-4 border-b border-line px-4 py-3">
        <h2 class="text-lg font-semibold text-ink">{props.title}</h2>
        <Show when={props.actions}>{props.actions}</Show>
      </header>
      <div class="p-4">{props.children}</div>
    </section>
  );
}

/** A coloured status pill. `label` is already-translated text. `danger` is for an active fault
 *  (a firing alert, a critical severity): `text-danger` clears AA on the card surface, and the label
 *  always rides with the hue, so meaning is never carried by colour alone.
 *
 *  A primitive rather than part of the CRUD kit, and moved here on a measurement: the account
 *  menu in the header wanted one badge, and importing it from `kit.tsx` merged that whole lazy
 *  chunk into the shell bundle — 14 kB added to every first visit for a coloured pill. It has no
 *  dependencies and no state, which is what makes `ui.tsx` its home. */
export function StatusBadge(props: {
  label: string;
  tone: "active" | "archived" | "disabled" | "neutral" | "danger";
}) {
  const palette = () => {
    switch (props.tone) {
      case "active":
        return "border-ok text-ok";
      case "danger":
        return "border-danger text-danger";
      case "archived":
      case "disabled":
        return "border-ink-muted text-ink-muted";
      default:
        return "border-line text-ink-muted";
    }
  };
  return (
    <span
      class={`inline-flex items-center rounded-full border px-2 py-0.5 text-xs font-medium ${palette()}`}
    >
      {props.label}
    </span>
  );
}

/**
 * The page title, its one-line description, and the screen's own actions.
 *
 * `actions` is the slot the header lacked: every screen that had a create button put it somewhere of
 * its own — above the table, inside a card, at the bottom of a form — so the same act sat in a
 * different place on each of thirty screens. Given here, it is on the title line, right-aligned, on
 * every screen that passes one, and it wraps under the title rather than squeezing it at phone
 * width.
 *
 * The description is bounded to a `measure` (65 characters): a sentence that runs the full width of
 * a 1440px window is a sentence nobody finishes (V2).
 */
export function PageHeader(props: { title: string; description?: string; actions?: JSX.Element }) {
  return (
    <div class="mb-6 flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 class="text-xl font-semibold text-balance text-ink">{props.title}</h1>
        <Show when={props.description}>
          <p class="mt-1 max-w-measure text-sm text-ink-muted">{props.description}</p>
        </Show>
      </div>
      <Show when={props.actions}>
        <div class="flex flex-wrap items-center gap-2">{props.actions}</div>
      </Show>
    </div>
  );
}

type ButtonProps = JSX.ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "ghost" | "danger" | "danger-ghost";
  size?: "sm" | "md" | "lg";
};

/**
 * A button, coloured by role and sized to where it sits.
 *
 * # Two scales, not one (decision D3)
 *
 * Every button in this console was 48px, the till's touch minimum, because both surfaces started
 * from one token. A till is operated with a thumb at arm's length during service and 48 is right
 * there; a back office is operated with a mouse, and a table of stores whose every row carries two
 * 48px buttons is half again as tall as it needs to be — the Stores list fitted eight rows on a
 * laptop where it should fit twelve. So: `lg` 48 stays for the rare full-width primary and for
 * anything a finger will press on a tablet, `md` 40 is the console default, `sm` 32 is for a table
 * row or a toolbar. The till's own components are a separate tree and are untouched.
 *
 * # `danger` is a confirmation, not a trigger (decision D1, finding V1)
 *
 * The run found 28 solid red buttons across the console — Revoke, Delete, Archive, Reject — each
 * one a first-click action painted in the loudest colour the palette has. Red now means one thing
 * and appears in one place: inside a confirmation, on the button that carries out what the dialog
 * just described. The trigger that opens that dialog is `danger-ghost`: the word in red on the
 * page's own ground, which reads as "this one is destructive" without shouting it from every row.
 * `tests/visual-tokens.test.ts` refuses a solid `danger` outside `kit.tsx`.
 */
export function Button(props: ButtonProps) {
  const [local, rest] = splitProps(props, ["variant", "size", "class", "children"]);
  const palette = () => {
    switch (local.variant) {
      case "danger":
        return "bg-danger text-danger-ink";
      case "danger-ghost":
        return "border border-danger text-danger hover:bg-surface-raised";
      case "ghost":
        return "text-ink hover:bg-surface-raised";
      case "secondary":
        return "bg-surface-raised text-ink border border-line";
      default:
        return "bg-primary text-primary-ink";
    }
  };
  const metrics = () => {
    switch (local.size) {
      case "sm":
        return "h-8 px-2.5 text-sm";
      case "lg":
        return "min-h-touch px-4 text-base";
      default:
        return "h-10 px-3.5 text-base";
    }
  };
  return (
    <button
      {...rest}
      class={`inline-flex shrink-0 items-center justify-center gap-1.5 rounded-token font-medium transition hover:brightness-95 disabled:cursor-not-allowed disabled:opacity-50 ${metrics()} ${palette()} ${local.class ?? ""}`}
    >
      {local.children}
    </button>
  );
}

/**
 * A labelled single-line input. `label`/`placeholder`/`hint` are already-translated text.
 *
 * `hint` is standing guidance about the field — what it accepts, or that it may be left blank — not
 * a validation error, which is `FormField`'s job. It renders below the input and is wired with
 * `aria-describedby`, so a screen reader announces it *after* the label rather than instead of it;
 * a `placeholder` cannot do that (it disappears on the first keystroke, which is exactly when a
 * "you can leave this blank" hint still matters).
 */
export function TextField(
  props: {
    label: string;
    value: string;
    onInput: (value: string) => void;
    hint?: string;
    /** Already-translated. What is wrong with the value, said and announced under the field. */
    error?: string;
    /**
     * Values to offer as a native `<datalist>`, for a field that accepts anything but usually holds
     * one of a known set — a currency code, an IANA timezone, a locale tag.
     *
     * Deliberately not a {@link SelectField}: the store-settings fields this replaces are free text
     * on the wire, and a picker would refuse a timezone the console's list has not heard of. Four
     * screens each built the `<datalist>` by hand with a hard-coded `id`, which is how two of them
     * came to share one: `id="currency-options"` appeared twice on the same page, and a duplicate
     * id means the second list is unreachable. The id is generated here.
     *
     * Shaped like {@link SelectField}'s `options` so a caller moving between the two does not have
     * to reshape its data. `label` is optional because a currency code or an IANA zone is already
     * the thing an operator recognises; a locale tag is not, which is why it can carry one.
     */
    suggestions?: readonly { readonly value: string; readonly label?: string }[];
    /**
     * The step gate's handle on this control, when a declared flow types into it
     * (`scripts/step-tasks.mjs`). Forwarded to the `<input>`, as {@link MoneyField} forwards its own.
     */
    "data-step"?: string;
    /** Shown but not editable, for someone who may read the value and not change it. */
    disabled?: boolean;
  } & Pick<JSX.InputHTMLAttributes<HTMLInputElement>, "type" | "placeholder" | "autocomplete">,
) {
  const hintId = createUniqueId();
  const errorId = createUniqueId();
  const listId = createUniqueId();
  return (
    <label class="block">
      <span class="mb-1 block text-sm font-medium text-ink">{props.label}</span>
      <input
        data-step={props["data-step"]}
        class="min-h-touch w-full rounded-token border border-line bg-surface-raised px-3 text-base text-ink disabled:cursor-not-allowed disabled:opacity-50"
        type={props.type ?? "text"}
        placeholder={props.placeholder}
        autocomplete={props.autocomplete}
        disabled={props.disabled}
        list={props.suggestions ? listId : undefined}
        aria-describedby={[props.hint && hintId, props.error && errorId].filter(Boolean).join(" ") || undefined}
        aria-invalid={props.error ? "true" : undefined}
        value={props.value}
        onInput={(event) => props.onInput(event.currentTarget.value)}
      />
      <Show when={props.suggestions}>
        {(values) => (
          <datalist id={listId}>
            <For each={values()}>
              {(entry) => <option value={entry.value}>{entry.label}</option>}
            </For>
          </datalist>
        )}
      </Show>
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
      <Show when={props.error}>
        {(error) => (
          <span id={errorId} role="alert" class="mt-1 block text-sm text-danger">
            {error()}
          </span>
        )}
      </Show>
    </label>
  );
}

/**
 * A labelled `<select>`, the sibling `TextField` never had
 * ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md) §5).
 *
 * Its absence is why there are 53 raw `<select>` across 22 screens. That is not a styling
 * complaint: each hand-rolled one re-invents the label association — most wrap the control in a
 * bare `<label>` with a `<span>`, which works, but nothing checks it — and none can be reached by
 * `FormField`'s error slot, so a refused choice has nowhere to say so.
 *
 * `options` carries already-translated labels; the empty-value option is `placeholder`, present only
 * when given, so "no brand" is an explicit choice a caller opts into rather than a blank row every
 * select inherits.
 */
export function SelectField(props: {
  label: string;
  value: string;
  options: readonly { readonly value: string; readonly label: string }[];
  onChange: (value: string) => void;
  placeholder?: string;
  hint?: string;
  disabled?: boolean;
  /** The step gate's handle, when a declared flow picks here; forwarded as {@link MoneyField}'s is. */
  "data-step"?: string;
}) {
  const hintId = createUniqueId();
  return (
    <label class="block">
      <span class="mb-1 block text-sm font-medium text-ink">{props.label}</span>
      <select
        data-step={props["data-step"]}
        class="min-h-touch w-full rounded-token border border-line bg-surface-raised px-3 text-base text-ink disabled:cursor-not-allowed disabled:opacity-50"
        value={props.value}
        disabled={props.disabled}
        aria-describedby={props.hint ? hintId : undefined}
        onChange={(event) => props.onChange(event.currentTarget.value)}
      >
        <Show when={props.placeholder}>
          {(placeholder) => <option value="">{placeholder()}</option>}
        </Show>
        <For each={props.options}>
          {(option) => (
            // Said on the option too: choices that arrive after the field is drawn replace these, and
            // the browser would fall back to the first.
            <option value={option.value} selected={option.value === props.value}>
              {option.label}
            </option>
          )}
        </For>
      </select>
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
    </label>
  );
}

/** One choice in a picker. `label` is already-translated, or a name the operator authored. */
export interface PickerOption {
  readonly value: string;
  readonly label: string;
  /**
   * Extra text this option should be findable by, beyond its label.
   *
   * The case it exists for is a catalogue authored in two languages (ADR-0074): an item's `label`
   * is its fallback name, often English, while the operator at the console is typing the Vietnamese
   * one. `name_translations` is already on the wire for every item, so passing its values here
   * makes the local filter find what the operator typed — which the server's own `q` also does, but
   * without the round-trip, and *only* the local one can do it while the list is already held.
   */
  readonly keywords?: readonly string[];
}

/**
 * Case-insensitive substring match over an option's label and its keywords, and the one place the
 * console decides what "matches" means.
 *
 * Deliberately not a fuzzy or prefix match. The lists these filter are item and ingredient names an
 * operator typed themselves, often in Vietnamese, and the query they type is a fragment of the name
 * they remember — "bến", "margh". A prefix match misses that, and a fuzzy match ranks `Bún bò` above
 * `Bánh mì` for the query `b` on grounds no operator can predict.
 *
 * `toLocaleLowerCase` on both sides rather than `toLowerCase`: the two differ for scripts the
 * console is already translated into, and folding the query one way and the label the other is a
 * search that silently misses.
 *
 * `needle` arrives already folded with `toLocaleLowerCase`: the caller folds the query once per
 * keystroke rather than once per option.
 */
function matchesQuery(option: PickerOption, needle: string): boolean {
  if (option.label.toLocaleLowerCase().includes(needle)) {
    return true;
  }
  return (option.keywords ?? []).some((word) => word.toLocaleLowerCase().includes(needle));
}

/**
 * A searchable single-choice picker.
 *
 * # Why this exists beside {@link SelectField}
 *
 * A native `<select>` is the better control for a short, closed list — a status, a channel, a
 * brand — and 60-odd of them across the console are right as they are: they get the platform's own
 * picker on a phone, cost no JavaScript, and need no ARIA. This is for the other shape, and the
 * console has exactly one of it: **a list as long as the tenant's item master.**
 *
 * `Menus` fed every item a tenant owns into one `<select>` for the placement editor — the *main*
 * menu-authoring path. At 300 items that is a 300-row dropdown an operator scrolls, and a native
 * select's only search is type-ahead on the first character, which for `Bánh mì` means pressing `B`
 * and landing wherever the browser's collation puts it. The fix is not a nicer select; it is a
 * control with a text box in it.
 *
 * # The server-side escape hatch
 *
 * With `onSearch` given, this filters **nothing** locally: the caller is querying a paged endpoint
 * and `options` already answers the query. That matters beyond tidiness — filtering a page of 25
 * against the same string the server already applied would silently hide rows the server chose to
 * return, and the operator would see a list that disagrees with the count beside it.
 */
export function ComboboxField(props: {
  label: string;
  value: string;
  options: readonly PickerOption[];
  onChange: (value: string) => void;
  /** Already-translated. What the trigger reads when nothing is chosen. */
  placeholder: string;
  /** Already-translated. Labels the search box, which has no visible label of its own. */
  searchLabel: string;
  /** Already-translated. Shown, and announced, in place of the list when nothing matches. */
  emptyLabel: string;
  hint?: string;
  disabled?: boolean;
  /**
   * Called as the operator types, when the list is served rather than held. Its presence turns off
   * local filtering — see the note above.
   */
  onSearch?: (query: string) => void;
  /** Controlled open state (ADR-0320's kit API); left out, the picker keeps its own. */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /**
   * The step gate's handle on this control, when a declared flow clicks it
   * (`scripts/step-tasks.mjs`). Forwarded to the element an operator actually presses, so the
   * browser harness finds the same thing `scripts/step-budget.mjs` resolved.
   */
  "data-step"?: string;
}) {
  const labelId = createUniqueId();
  const hintId = createUniqueId();
  const listId = createUniqueId();
  const [open, setOpen] = createPickerOpen(props);
  let root: HTMLDivElement | undefined;
  let trigger: HTMLButtonElement | undefined;

  const chosen = () => props.options.find((option) => option.value === props.value);

  // Every way out a person chose (a choice by key or pointer, Escape, Tab) hands focus back to the
  // trigger. A pointer choice used to leave it on `<body>`, so the next Tab started from the top.
  const close = () => {
    setOpen(false);
    trigger?.focus();
  };

  // Closing on a click elsewhere is what makes this behave like the select it replaces. The helper
  // says why `pointerdown` and why only while open; this was the first of the four and is now the
  // fourth to read it from one place. Focus stays where that press put it.
  useClickOutside(open, () => root, () => setOpen(false));

  return (
    <div class="block" ref={root}>
      <span id={labelId} class="mb-1 block text-sm font-medium text-ink">
        {props.label}
      </span>
      <PickerTrigger
        setRef={(el) => (trigger = el)}
        // The trigger is where a declared click lands: the budget counts choosing in a picker as
        // one step, so the harness presses this and takes an option rather than counting two.
        data-step={props["data-step"]}
        labelId={labelId}
        describedBy={props.hint ? hintId : undefined}
        disabled={props.disabled}
        open={open()}
        setOpen={setOpen}
      >
        <Show when={chosen()} fallback={<span class="text-ink-muted">{props.placeholder}</span>}>
          {(option) => <span>{option().label}</span>}
        </Show>
      </PickerTrigger>
      <Show when={open()}>
        <ComboboxPopup
          listId={listId}
          labelId={labelId}
          isSelected={(value) => value === props.value}
          options={props.options}
          searchLabel={props.searchLabel}
          emptyLabel={props.emptyLabel}
          onSearch={props.onSearch}
          onChoose={(option) => {
            props.onChange(option.value);
            close();
          }}
          onClose={close}
        />
      </Show>
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
    </div>
  );
}

/**
 * The open state both pickers share (ADR-0320's kit API): a caller's `open` wins when given, and
 * every change a person makes is reported through `onOpenChange`, once.
 */
function createPickerOpen(props: {
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}): [() => boolean, (next: boolean) => void] {
  const [ownOpen, setOwnOpen] = createSignal(false);
  const open = () => props.open ?? ownOpen();
  const setOpen = (next: boolean) => {
    if (next === open()) {
      return;
    }
    setOwnOpen(next);
    props.onOpenChange?.(next);
  };
  return [open, setOpen];
}

/** The button both pickers open from: a press toggles, and ArrowDown or ArrowUp on it opens. */
function PickerTrigger(
  props: ParentProps<{
    setRef: (el: HTMLButtonElement) => void;
    labelId: string;
    describedBy: string | undefined;
    disabled: boolean | undefined;
    open: boolean;
    setOpen: (next: boolean) => void;
    "data-step"?: string;
  }>,
) {
  // Named by its label and by itself, so what is chosen is said and not only drawn (WCAG 2.5.3, 4.1.2).
  const id = createUniqueId();
  return (
    <button
      ref={props.setRef}
      id={id}
      type="button"
      data-step={props["data-step"]}
      data-state={props.open ? "open" : "closed"}
      class="min-h-touch w-full rounded-token border border-line bg-surface-raised px-3 text-start text-base text-ink disabled:cursor-not-allowed disabled:opacity-50"
      disabled={props.disabled}
      aria-labelledby={`${props.labelId} ${id}`}
      aria-haspopup="listbox"
      aria-expanded={props.open}
      aria-describedby={props.describedBy}
      onClick={() => props.setOpen(!props.open)}
      onKeyDown={(event) => {
        if (!props.open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
          event.preventDefault();
          props.setOpen(true);
        }
      }}
    >
      {props.children}
    </button>
  );
}

/**
 * The search box's keys: arrows, Home and End move, Enter chooses, Escape and Tab close. Tab moves on
 * from the trigger, where focus returns; Shift+Tab stops on the trigger, the control before it.
 */
function onPickerKey(
  event: KeyboardEvent,
  active: number,
  shown: readonly PickerOption[],
  move: (index: number) => void,
  to: { onChoose: (option: PickerOption) => void; onClose: () => void },
): void {
  const jump: Record<string, number> = {
    ArrowDown: active + 1,
    ArrowUp: active - 1,
    Home: 0,
    End: shown.length - 1,
  };
  const target = jump[event.key];
  const option = shown[active];
  if (target !== undefined) {
    event.preventDefault();
    move(target);
  } else if (event.key === "Enter") {
    event.preventDefault();
    if (option) {
      to.onChoose(option);
    }
  } else if (event.key === "Escape" || event.key === "Tab") {
    if (event.key === "Escape" || event.shiftKey) {
      event.preventDefault();
    }
    to.onClose();
  }
}

/** The popup's rows: one option per match, each wearing a check box when the picker is multiple. */
function PickerList(props: {
  listId: string;
  labelId: string;
  multiple?: boolean;
  shown: readonly PickerOption[];
  active: number;
  setActive: (index: number) => void;
  isSelected: (value: string) => boolean;
  setOptionRef: (index: number, el: HTMLLIElement) => void;
  onPick: (option: PickerOption) => void;
}) {
  return (
    <ul
      id={props.listId}
      role="listbox"
      aria-multiselectable={props.multiple}
      aria-labelledby={props.labelId}
      class="max-h-64 overflow-auto"
    >
      <For each={props.shown}>
        {(option, index) => (
          <li
            id={`${props.listId}-option-${index()}`}
            ref={(el) => props.setOptionRef(index(), el)}
            role="option"
            aria-selected={props.isSelected(option.value)}
            class={`flex min-h-touch cursor-pointer items-center gap-2 px-3 text-sm ${
              index() === props.active ? "bg-surface-raised text-ink" : "text-ink"
            }`}
            onPointerEnter={() => props.setActive(index())}
            onClick={() => props.onPick(option)}
          >
            <Show when={props.multiple}>
              <span
                aria-hidden="true"
                class={`inline-block h-4 w-4 shrink-0 rounded-token border ${
                  props.isSelected(option.value)
                    ? "border-accent bg-accent"
                    : "border-line bg-surface"
                }`}
              />
            </Show>
            <span>{option.label}</span>
          </li>
        )}
      </For>
    </ul>
  );
}

/**
 * The open half of {@link ComboboxField} and {@link MultiComboboxField}. Its own component so the
 * query and the active row live as long as one opening: re-opening starts clean however it was
 * closed, a caller's `open` included.
 *
 * With `multiple`, a choice toggles and the list stays open, each row wears a check box, and a
 * pointer choice hands focus back to the search box so the keys carry on from there. Backspace in an
 * empty search box takes the last chosen value off (`onRemoveLast`), the keyboard twin of a chip's ×.
 */
function ComboboxPopup(props: {
  listId: string;
  labelId: string;
  isSelected: (value: string) => boolean;
  multiple?: boolean;
  options: readonly PickerOption[];
  searchLabel: string;
  emptyLabel: string;
  onSearch?: (query: string) => void;
  onChoose: (option: PickerOption) => void;
  onClose: () => void;
  onRemoveLast?: () => void;
}) {
  const [query, setQuery] = createSignal("");
  const [active, setActive] = createSignal(0);
  const optionRefs: HTMLLIElement[] = [];
  let search: HTMLInputElement | undefined;

  const shown = createMemo(() => {
    const needle = query().trim().toLocaleLowerCase();
    if (props.onSearch !== undefined || needle === "") {
      return props.options;
    }
    return props.options.filter((option) => matchesQuery(option, needle));
  });

  const move = (index: number) => {
    const last = shown().length - 1;
    const next = Math.max(0, Math.min(index, last));
    setActive(next);
    optionRefs[next]?.scrollIntoView?.({ block: "nearest" });
  };

  return (
    <div class="relative">
      <div class="absolute z-30 mt-1 w-full overflow-hidden rounded-token border border-line bg-surface shadow-overlay">
        <input
          ref={(el) => {
            search = el;
            queueMicrotask(() => el.focus());
          }}
          type="text"
          role="combobox"
          class="w-full border-b border-line bg-surface px-3 py-2 text-base text-ink outline-none"
          aria-label={props.searchLabel}
          placeholder={props.searchLabel}
          aria-expanded={true}
          aria-controls={props.listId}
          aria-autocomplete="list"
          aria-activedescendant={
            shown().length > 0 ? `${props.listId}-option-${active()}` : undefined
          }
          value={query()}
          onInput={(event) => {
            const next = event.currentTarget.value;
            setQuery(next);
            setActive(0);
            props.onSearch?.(next);
          }}
          onKeyDown={(event) => {
            if (event.key === "Backspace" && query() === "" && props.onRemoveLast) {
              event.preventDefault();
              props.onRemoveLast();
            } else {
              onPickerKey(event, active(), shown(), move, props);
            }
          }}
        />
        {/* One polite live region: the count while rows match, the empty message (shown too) when none do. */}
        <p
          role="status"
          aria-live="polite"
          class={shown().length > 0 ? "sr-only" : "px-3 py-2 text-sm text-ink-muted"}
        >
          {shown().length > 0 ? t("picker.resultCount", { count: shown().length }) : props.emptyLabel}
        </p>
        <Show when={shown().length > 0}>
          <PickerList
            listId={props.listId}
            labelId={props.labelId}
            multiple={props.multiple}
            shown={shown()}
            active={active()}
            setActive={setActive}
            isSelected={props.isSelected}
            setOptionRef={(index, el) => (optionRefs[index] = el)}
            onPick={(option) => {
              props.onChoose(option);
              if (props.multiple) {
                search?.focus();
              }
            }}
          />
        </Show>
      </div>
    </div>
  );
}

/** The chosen values as removable chips, kept on screen whatever the search hides. */
function ChipRow(props: {
  chips: readonly PickerOption[];
  removeLabel: string;
  disabled?: boolean;
  onRemove: (value: string) => void;
}) {
  return (
    <Show when={props.chips.length > 0}>
      <ul class="mb-2 flex flex-wrap gap-1">
        <For each={props.chips}>
          {(option) => (
            <li class="inline-flex items-center gap-1 rounded-full border border-line bg-surface-raised py-0.5 ps-2 pe-1 text-xs text-ink">
              <span>{option.label}</span>
              <button
                type="button"
                class="min-h-6 min-w-6 rounded-full px-1 text-ink-muted transition-colors hover:text-ink disabled:cursor-not-allowed disabled:opacity-50"
                disabled={props.disabled}
                aria-label={`${props.removeLabel}: ${option.label}`}
                onClick={() => props.onRemove(option.value)}
              >
                ×
              </button>
            </li>
          )}
        </For>
      </ul>
    </Show>
  );
}

/**
 * A searchable multi-choice picker, replacing the `<select multiple>` this kit used to carry.
 *
 * # The defect that retired its predecessor
 *
 * `MultiSelectField` was a `<select multiple size={6}>` reading `selectedOptions` on change. Two
 * things follow from that, and both are only visible with a real list in front of you. It had no
 * search, over the same item master {@link ComboboxField} exists for. And a plain click in a native
 * multi-select **replaces** the selection rather than adding to it — the platform reserves adding
 * for Ctrl/Cmd-click — so an operator fifteen toppings into a modifier group who clicks the
 * sixteenth without holding a modifier key loses all fifteen, with no undo and nothing on screen
 * that warned them. The only two callers in the console were exactly that: a modifier group's
 * members and the items it attaches to.
 *
 * So this toggles. A click adds or removes one choice and touches nothing else, which is what every
 * operator already believed the old control did.
 *
 * # Why the chips
 *
 * The selection is rendered above the search box rather than only inside the list, because filtering
 * hides rows: type `bánh` with eight things chosen and seven of them leave the viewport. The chips
 * keep the whole selection on screen and removable no matter what the query is, so "what have I
 * picked" is never a question you answer by clearing the search.
 *
 * # One popup, two pickers
 *
 * The list opens from a trigger and shares {@link ComboboxField}'s popup, keys and open state, so
 * both pass the same checklist (ADR-0320): ArrowDown opens, arrows, Home and End move, Escape and Tab
 * close with focus back on the trigger, rows are 48 px, and the match count is announced. What
 * differs is that Enter or a press toggles and keeps the list open, and Backspace in an empty search
 * box takes the last chip off.
 */
export function MultiComboboxField(props: {
  label: string;
  values: readonly string[];
  options: readonly PickerOption[];
  onChange: (values: string[]) => void;
  /** Already-translated. Labels the search box, and is what the closed trigger reads. */
  searchLabel: string;
  /** Already-translated. Shown, and announced, in place of the list when nothing matches. */
  emptyLabel: string;
  /** Already-translated. The accessible name of a chip's remove button. */
  removeLabel: string;
  hint?: string;
  disabled?: boolean;
  /** Called as the operator types, when the list is served rather than held. Turns off local filtering. */
  onSearch?: (query: string) => void;
  /** Controlled open state (ADR-0320's kit API); left out, the picker keeps its own. */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const labelId = createUniqueId();
  const hintId = createUniqueId();
  const listId = createUniqueId();
  const [open, setOpen] = createPickerOpen(props);
  let root: HTMLDivElement | undefined;
  let trigger: HTMLButtonElement | undefined;

  // The chosen options in the order the *option list* has them, not the order they were clicked, so
  // the chip row is stable across re-renders and reads the same as the list beneath it.
  const chips = createMemo(() => props.options.filter((option) => props.values.includes(option.value)));

  const toggle = (value: string) => {
    if (props.disabled) {
      return;
    }
    const next = props.values.includes(value)
      ? props.values.filter((held) => held !== value)
      : [...props.values, value];
    props.onChange(next);
  };

  // Escape and Tab hand focus back to the trigger, as the single picker does. A chip's × does too:
  // the button that held focus is gone with its chip, and focus would otherwise fall to `<body>`.
  const close = () => {
    setOpen(false);
    trigger?.focus();
  };

  useClickOutside(open, () => root, () => setOpen(false));

  return (
    <div class="block" ref={root}>
      <span id={labelId} class="mb-1 block text-sm font-medium text-ink">
        {props.label}
      </span>
      <ChipRow
        chips={chips()}
        removeLabel={props.removeLabel}
        disabled={props.disabled}
        onRemove={(value) => {
          toggle(value);
          trigger?.focus();
        }}
      />
      <PickerTrigger
        setRef={(el) => (trigger = el)}
        labelId={labelId}
        describedBy={props.hint ? hintId : undefined}
        disabled={props.disabled}
        open={open()}
        setOpen={setOpen}
      >
        <span class="text-ink-muted">{props.searchLabel}</span>
      </PickerTrigger>
      <Show when={open()}>
        <ComboboxPopup
          listId={listId}
          labelId={labelId}
          isSelected={(value) => props.values.includes(value)}
          multiple
          options={props.options}
          searchLabel={props.searchLabel}
          emptyLabel={props.emptyLabel}
          onSearch={props.onSearch}
          onChoose={(option) => toggle(option.value)}
          onClose={close}
          onRemoveLast={() => {
            const last = chips().at(-1);
            if (last) {
              toggle(last.value);
            }
          }}
        />
      </Show>
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
    </div>
  );
}

/**
 * A money input (ADR-0082) that reads and writes money the way the till does
 * ([ADR-0135](../../../docs/adr/0135-the-console-reads-money-the-way-the-till-does.md)): the
 * operator types `261.45`, the field emits the `26145` that `amount_minor` stores. It groups for the
 * active locale as they type and shows the (separately chosen) currency code as a static adornment.
 * An empty field emits `null` — not priced.
 *
 * It used to edit the integer directly, and said why: *"VND (v1) has no minor part, and other
 * currencies are authored in their minor units."* That was the ADR-0082 convention, contingent on a
 * read of the store's currency that did not exist yet. It does now, so a price in a two-decimal
 * country is typed as the price rather than as its paise, and the figure beside the field agrees
 * with what the field holds. Vietnam and Japan see no change: their exponent is zero.
 *
 * The exponent is resolved from the currency rather than passed in, so no call site can pair a
 * field with the wrong one; a currency the country list has not named falls back to the compiled-in
 * table in `state/money.ts`, and one that names neither takes no typing.
 */
export function MoneyField(props: {
  label: string;
  currencyCode: string;
  value: number | null;
  onChange: (minor: number | null) => void;
  placeholder?: string;
  /**
   * The step gate's handle on this control, when a declared flow clicks it
   * (`scripts/step-tasks.mjs`). Forwarded to the element an operator actually presses, so the
   * browser harness finds the same thing `scripts/step-budget.mjs` resolved.
   */
  "data-step"?: string;
}) {
  const exponent = () => exponentFor(props.currencyCode);
  // What the operator is part-way through typing, and `null` when they are not typing.
  //
  // Without it a decimal currency cannot be typed at all. The input is controlled from `value`, so
  // every keystroke round-trips through the parent: typing the `.` of `261.45` would emit 26100,
  // redraw the field as `261.00`, and put the caret past the `45` the operator had not typed yet.
  // The draft is what is shown while the field has focus; dropping it on blur is what guarantees the
  // field always settles on the canonical rendering of what was actually stored, never on a
  // half-typed string that outlived the typing.
  const [draft, setDraft] = createSignal<string | null>(null);
  const shown = () => {
    const typing = draft();
    if (typing !== null) {
      return typing;
    }
    return props.value === null ? "" : formatMinor(props.value, exponent());
  };
  return (
    <label class="block">
      <span class="mb-1 block text-sm font-medium text-ink">{props.label}</span>
      <div class="flex items-center gap-2">
        <input
          data-step={props["data-step"]}
          class="min-h-touch w-full rounded-token border border-line bg-surface-raised px-3 text-base text-ink disabled:cursor-not-allowed disabled:opacity-50"
          // A phone keypad with no decimal key cannot type a decimal price, and one with a decimal
          // key is a wasted column in a country that has no minor unit.
          // No figure can be typed until the currency's decimals are known.
          disabled={exponent() === null}
          inputmode={(exponent() ?? 0) > 0 ? "decimal" : "numeric"}
          placeholder={props.placeholder}
          value={shown()}
          onInput={(event) => {
            const typed = event.currentTarget.value;
            setDraft(typed);
            // A figure this cannot read is `null` — the same thing an empty field is — rather than a
            // salvaged one. Dropping the characters it did not like is how `2,615` gets published as
            // a price nobody typed, and on blur the field redraws from `value`, so a refusal is
            // visible rather than silent.
            props.onChange(typed.trim() === "" ? null : parseMoney(typed, exponent()));
          }}
          onBlur={() => setDraft(null)}
        />
        <span class="shrink-0 text-sm text-ink-muted">{props.currencyCode}</span>
      </div>
    </label>
  );
}

/**
 * A labelled checkbox with its caption, the sibling `TextField` and `SelectField` never had
 * ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md) §5).
 *
 * Its absence is why there are twenty raw `type="checkbox"` inputs across eleven screens. They are
 * not merely unstyled: the hand-rolled ones split three ways on hit area — a bare 16px box, a box
 * inside a `<label>`, and a box beside a `<span>` that is not a label at all and so is not
 * clickable. On a touch till the difference between those is whether the control can be hit.
 *
 * `hint` is standing guidance, as on `TextField`. The whole row is the label, so the caption is a
 * hit target too, which is what gets this to the touch minimum without a 48px box.
 *
 * `caption` is the escape hatch, and it earns its keep on exactly one screen: the Config capability
 * editor captions each flag with its wire key in `<code>`, a "default on" badge, and a description —
 * a caption a `label: string` cannot express. Without it that screen would keep its hand-rolled
 * checkbox and the whole point of having one control would be lost for the sake of the rule. When
 * `caption` is given, `label` is still required and becomes the input's `aria-label`, so a rich
 * caption never costs the control its accessible name. `class` lets a caller that lays these out as
 * cards (again, Config) put the border on the row rather than wrapping it in another element.
 */
export function CheckboxField(props: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  hint?: string;
  disabled?: boolean;
  caption?: JSX.Element;
  class?: string;
}) {
  const hintId = createUniqueId();
  return (
    <label
      class={`flex min-h-touch cursor-pointer gap-2 py-1 ${
        props.caption ? "items-start" : "items-center"
      } ${props.class ?? ""}`}
    >
      <input
        type="checkbox"
        class={`size-5 shrink-0 accent-accent disabled:cursor-not-allowed disabled:opacity-50 ${
          props.caption ? "mt-1" : ""
        }`}
        checked={props.checked}
        disabled={props.disabled}
        aria-label={props.caption ? props.label : undefined}
        aria-describedby={props.hint ? hintId : undefined}
        onChange={(event) => props.onChange(event.currentTarget.checked)}
      />
      <Show when={props.caption} fallback={<span class="text-sm text-ink">{props.label}</span>}>
        {props.caption}
      </Show>
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
    </label>
  );
}

/**
 * A labelled on/off switch: a `role="switch"` button that says which way it is set.
 *
 * For a value that is on or off rather than a thing ticked into a list — a setting written for many
 * stores (ADR-0160). A checkbox reads as "include this"; a switch reads as "this is on", which is
 * what such a value is. The state is announced by `aria-checked` and written beside the track in
 * words (`onLabel` / `offLabel`), so it is never carried by the colour of the track alone. The track
 * wears the accent when on, as a picked option in {@link MultiComboboxField} does.
 *
 * `label` names the control through `aria-labelledby`, so its accessible name stays the label and
 * does not change as the words beside the track do.
 */
export function SwitchField(props: {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** Already-translated: what the switch says when on. */
  onLabel: string;
  /** Already-translated: what the switch says when off. */
  offLabel: string;
  hint?: string;
  disabled?: boolean;
}) {
  const labelId = createUniqueId();
  const hintId = createUniqueId();
  return (
    <div class="block">
      <span id={labelId} class="mb-1 block text-sm font-medium text-ink">
        {props.label}
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={props.checked}
        aria-labelledby={labelId}
        aria-describedby={props.hint ? hintId : undefined}
        disabled={props.disabled}
        class="inline-flex min-h-touch items-center gap-3 rounded-token px-1 text-ink focus-visible:outline-2 focus-visible:outline-focus disabled:cursor-not-allowed disabled:opacity-50"
        onClick={() => props.onChange(!props.checked)}
      >
        <span
          aria-hidden="true"
          class={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full border transition-colors ${
            props.checked ? "border-accent bg-accent" : "border-line bg-surface-raised"
          }`}
        >
          <span
            class={`inline-block size-5 rounded-full border border-line bg-surface shadow-raised transition-transform ${
              props.checked ? "translate-x-5" : "translate-x-0.5"
            }`}
          />
        </span>
        <span class="text-sm">{props.checked ? props.onLabel : props.offLabel}</span>
      </button>
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
    </div>
  );
}

/**
 * A labelled whole-number input that emits a number, not a string
 * ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md) §5).
 *
 * The twenty-two hand-rolled `type="number"` inputs this replaces all had the same shape: a string
 * in the signal, `Number(...)` at the write, and `NaN` for anything in between. `NaN` is the
 * problem — it is not caught by an `if (!value)` guard the way `""` is, it survives `JSON.stringify`
 * as `null`, and a browser's number input hands back `""` for "12e" and for empty alike. So this
 * emits `null` for "no value given" and a real number otherwise, and the caller's `null` check is
 * the only check it needs.
 *
 * `min`/`max` are advisory (the browser's spinner respects them; typing past them does not refuse) —
 * a server refusal is still the authority, which is what `FormField`'s error slot is for.
 */
export function NumberField(props: {
  label: string;
  value: number | null;
  onChange: (value: number | null) => void;
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
  hint?: string;
  /** Why the number typed cannot be used, already translated: shown under the field and read with it. */
  error?: string;
  disabled?: boolean;
  /** The step gate's mark, on the input itself (`scripts/step-tasks.mjs`). */
  "data-step"?: string;
}) {
  const hintId = createUniqueId();
  const errorId = createUniqueId();
  return (
    <label class="block">
      <span class="mb-1 block text-sm font-medium text-ink">{props.label}</span>
      <input
        data-step={props["data-step"]}
        type="number"
        class="min-h-touch w-full rounded-token border border-line bg-surface-raised px-3 text-base text-ink disabled:cursor-not-allowed disabled:opacity-50"
        inputmode="numeric"
        min={props.min}
        max={props.max}
        step={props.step}
        placeholder={props.placeholder}
        disabled={props.disabled}
        aria-describedby={[props.hint && hintId, props.error && errorId].filter(Boolean).join(" ") || undefined}
        aria-invalid={props.error ? "true" : undefined}
        value={props.value === null ? "" : String(props.value)}
        onInput={(event) => {
          const raw = event.currentTarget.value.trim();
          if (raw === "") {
            props.onChange(null);
            return;
          }
          const parsed = Number(raw);
          props.onChange(Number.isFinite(parsed) ? parsed : null);
        }}
      />
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
      <Show when={props.error}>
        {(message) => <span id={errorId} class="mt-1 block text-sm text-danger">{message()}</span>}
      </Show>
    </label>
  );
}

/**
 * A `Button` that opens the file picker — the one control a form cannot express as a value
 * ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md) §5).
 *
 * There were three hand-rolled versions of this and all three were wrong in a different way. The
 * media library and the item picker exposed the raw `<input type="file">`, which every browser
 * styles for itself, so those two screens carry a control that matches nothing else in the console
 * and whose label ("Choose File") no locale catalogue can reach. The translation grid instead
 * styled a `<label>` to look like a button — which reads as a button, sits in a row of real ones,
 * and is not one: it takes no focus ring of its own and `disabled` on the inner input silently makes
 * the whole thing inert rather than looking it.
 *
 * So the input is hidden and a real `Button` clicks it. The value is cleared after each pick,
 * because choosing the same file twice in a row must fire twice — an operator who re-exports a
 * corrected CSV and re-imports it under the same name is the ordinary case, not the odd one.
 */
export function FileButton(props: {
  label: string;
  accept: string;
  onPick: (file: File) => void;
  variant?: "primary" | "secondary";
  disabled?: boolean;
}) {
  let input!: HTMLInputElement;
  return (
    <>
      <input
        ref={input}
        type="file"
        accept={props.accept}
        class="hidden"
        onChange={(event) => {
          const file = event.currentTarget.files?.[0];
          event.currentTarget.value = "";
          if (file) {
            props.onPick(file);
          }
        }}
      />
      <Button
        variant={props.variant ?? "secondary"}
        disabled={props.disabled}
        onClick={() => input.click()}
      >
        {props.label}
      </Button>
    </>
  );
}

/**
 * One editable cell of a grid — a `<td>`'s input, named by `aria-label` because its visible label is
 * the column header ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md) §2).
 *
 * This is the escape hatch §2 anticipated when it declined a declarative field schema: the tax-rate
 * grid is class × channel and the translation grid is key × locale, and in both the label an
 * operator reads is printed once at the top of the column, not once per row. A {@link TextField} in
 * each cell would stack forty copies of the same word down the page.
 *
 * So the *presentation* differs and the plumbing does not: the accessible name is still required
 * (there is no way to omit it), the token styling is still in one place, and a screen reader still
 * announces which cell it is in — which the three hand-rolled versions did get right, and which is
 * exactly the kind of thing that survives four screens and then does not survive the fifth.
 */
export function CellField(props: {
  /** The accessible name — usually "<row> <column>", since the visible label is the header. */
  label: string;
  value: string;
  /**
   * What was typed, and the input it was typed in, for a handler that rewrites the text and must
   * put the caret back where it was (the tax grid's breakdown upper-cases as it is typed).
   */
  onInput: (value: string, input: HTMLInputElement) => void;
  placeholder?: string;
  /** A Tailwind width class, because a grid's columns are sized by the grid, not by the cell. */
  class?: string;
  disabled?: boolean;
  /** The id of the text that says what is wrong with the cell, while it is shown. */
  errorId?: string;
  /** The id of a note about the cell. */
  describedBy?: string;
}) {
  return (
    <input
      class={`min-h-touch rounded-token border border-line bg-surface-raised px-2 text-sm text-ink disabled:cursor-not-allowed disabled:opacity-50 ${
        props.class ?? "w-full"
      }`}
      aria-label={props.label}
      aria-invalid={props.errorId ? "true" : undefined}
      aria-describedby={[props.describedBy, props.errorId].filter(Boolean).join(" ") || undefined}
      placeholder={props.placeholder}
      disabled={props.disabled}
      value={props.value}
      onInput={(event) => props.onInput(event.currentTarget.value, event.currentTarget)}
    />
  );
}

/** A labelled multi-line input, for JSON documents and translation values. */
export function TextArea(props: {
  label: string;
  value: string;
  onInput: (value: string) => void;
  rows?: number;
  placeholder?: string;
  hint?: string;
}) {
  const hintId = createUniqueId();
  return (
    <label class="block">
      <span class="mb-1 block text-sm font-medium text-ink">{props.label}</span>
      <textarea
        class="w-full rounded-token border border-line bg-surface-raised p-3 font-mono text-sm text-ink"
        rows={props.rows ?? 10}
        placeholder={props.placeholder}
        aria-describedby={props.hint ? hintId : undefined}
        value={props.value}
        onInput={(event) => props.onInput(event.currentTarget.value)}
      />
      <Show when={props.hint}>
        {(hint) => (
          <span id={hintId} class="mt-1 block text-sm text-ink-muted">
            {hint()}
          </span>
        )}
      </Show>
    </label>
  );
}

/**
 * A placeholder in roughly the shape of the content that is loading.
 *
 * # Why a shape instead of the word "Loading…"
 *
 * Fourteen places in this console answered a pending read with `<p>Loading…</p>` — a line of text
 * where a table, a card or a whole screen is about to appear. The page therefore jumps twice: once
 * when the sentence replaces nothing, and again when the real content replaces the sentence and
 * pushes everything below it. A block the size of the answer removes the second jump, and it tells
 * an operator *what* is coming, not merely that something is.
 *
 * This is perceived performance and it is worth being precise about that: the console has no
 * measured load problem in the path an operator uses. What it had was a load *appearance* problem.
 *
 * # The accessibility half, which is the half easy to get wrong
 *
 * Replacing the sentence with bare grey bars would make the loading state **silent** for a screen
 * reader — a regression dressed as an improvement. So the container is a `status` region carrying
 * the same words the sentence carried, and the bars are `aria-hidden`: a sighted reader gets the
 * shape, a screen-reader user keeps the announcement, and neither loses anything.
 *
 * The pulse needs no `prefers-reduced-motion` guard of its own — `app.css` already clamps every
 * animation to 0.01ms under that preference, for exactly this class of decoration.
 *
 * `label` is already-translated text, like every other string in this file.
 */
export function Skeleton(props: { label: string; rows?: number; class?: string }) {
  const rows = () => Math.max(1, props.rows ?? 3);
  return (
    <div role="status" aria-label={props.label} class={props.class}>
      <div class="flex flex-col gap-2" aria-hidden="true">
        <For each={Array.from({ length: rows() }, (_, position) => position)}>
          {(position) => (
            // `bg-line` rather than `bg-surface-raised`: raised is a hair off the surface it sits
            // on (0.995 against 1.0 in the light theme) and a bar in it is invisible. The last bar
            // is short, because the last line of real content usually is — an even stack of full
            // bars reads as a loading widget, an uneven one reads as content arriving.
            <div
              class={`h-4 animate-pulse rounded-token bg-line ${
                position === rows() - 1 && rows() > 1 ? "w-2/3" : "w-full"
              }`}
            />
          )}
        </For>
      </div>
    </div>
  );
}

/** A dismissable status line. `tone` sets the colour; `message` is already-translated text. */
export function Banner(props: { tone: "ok" | "danger"; message: string }) {
  const palette = props.tone === "ok" ? "border-ok text-ok" : "border-danger text-danger";
  return (
    <div
      role={props.tone === "danger" ? "alert" : "status"}
      class={`whitespace-pre-line rounded-token border bg-surface-raised px-3 py-2 text-sm ${palette}`}
    >
      {props.message}
    </div>
  );
}
