// The console's date field (UX Phase 2): a text field that reads and takes the date in the
// console's language ("15/03/2026" in Vietnamese), and a calendar beside it. The value is always the
// ISO `YYYY-MM-DD` every route takes. No dependency: a native date input takes its format from the
// browser, not the page, which is why it is not used (`lib/dates.ts`).

import { createSignal, For, Show } from "solid-js";

import { locale, t } from "../i18n";
import {
  type DatePattern,
  formatDate,
  isoOf,
  monthWeeks,
  parseDate,
  partsOf,
  within,
} from "../lib/dates";

/** The pattern the console's language types dates in. */
export function datePattern(): DatePattern {
  return locale() === "vi" ? "dd/mm/yyyy" : "yyyy-mm-dd";
}

let nextId = 0;

/** Today as an ISO date, on the operator's own calendar: only where the calendar opens. */
function today(): string {
  const now = new Date();
  return isoOf(now.getFullYear(), now.getMonth() + 1, now.getDate());
}

export function DateInput(props: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  min?: string;
  max?: string;
}) {
  const id = `date-input-${++nextId}`;
  const [draft, setDraft] = createSignal<string | null>(null);
  const [invalid, setInvalid] = createSignal(false);
  const [open, setOpen] = createSignal(false);
  const [shown, setShown] = createSignal({ year: 2000, month: 1 });
  const text = () => draft() ?? formatDate(props.value, datePattern());

  /**
   * Takes what was typed: a real date is the value, a blank clears it, anything else says so. A date
   * outside `min`/`max` is taken, as the native field took it, so `DateRange` can clamp the pair;
   * the calendar is where those days are greyed out.
   */
  const commit = () => {
    const typed = draft();
    if (typed === null) {
      return;
    }
    if (typed.trim() === "") {
      setDraft(null);
      setInvalid(false);
      props.onChange("");
      return;
    }
    const iso = parseDate(typed, datePattern());
    if (iso === null) {
      setInvalid(true);
      return;
    }
    setDraft(null);
    setInvalid(false);
    props.onChange(iso);
  };

  const toggle = () => {
    const parts = partsOf(props.value) ?? partsOf(today());
    if (!open() && parts !== null) {
      setShown({ year: parts.year, month: parts.month });
    }
    setOpen(!open());
  };

  const choose = (iso: string) => {
    setDraft(null);
    setInvalid(false);
    setOpen(false);
    props.onChange(iso);
  };

  return (
    <div class="relative block">
      <label for={id} class="mb-1 block text-sm font-medium text-ink">
        {props.label}
      </label>
      <div class="flex gap-1">
        <input
          id={id}
          type="text"
          inputmode="numeric"
          autocomplete="off"
          placeholder={datePattern()}
          value={text()}
          aria-invalid={invalid() ? "true" : undefined}
          aria-describedby={invalid() ? `${id}-error` : undefined}
          onInput={(event) => setDraft(event.currentTarget.value)}
          onBlur={commit}
          onKeyDown={(event) => event.key === "Enter" && commit()}
          class="h-10 w-full rounded-token border border-line bg-surface-raised px-3 text-base text-ink"
        />
        <button
          type="button"
          aria-label={t("date.openCalendar", { label: props.label })}
          aria-expanded={open()}
          aria-controls={`${id}-calendar`}
          onClick={toggle}
          class="h-10 shrink-0 rounded-token border border-line bg-surface-raised px-3 text-ink"
        >
          <span aria-hidden="true">▦</span>
        </button>
      </div>
      <Show when={invalid()}>
        <p id={`${id}-error`} class="mt-1 text-xs text-danger">
          {t("date.invalid", { pattern: datePattern() })}
        </p>
      </Show>
      <Show when={open()}>
        <Calendar
          id={`${id}-calendar`}
          year={shown().year}
          month={shown().month}
          value={props.value}
          min={props.min}
          max={props.max}
          onMonth={(step) => setShown({ year: shown().year, month: shown().month + step })}
          onChoose={choose}
          onClose={() => setOpen(false)}
        />
      </Show>
    </div>
  );
}

/** The month a calendar shows, as a name in the console's language. */
function monthName(year: number, month: number): string {
  return new Intl.DateTimeFormat(locale(), { month: "long", year: "numeric", timeZone: "UTC" }).format(
    new Date(Date.UTC(year, month - 1, 1)),
  );
}

/** Monday to Sunday, short, in the console's language. */
function weekdays(): string[] {
  const format = new Intl.DateTimeFormat(locale(), { weekday: "short", timeZone: "UTC" });
  // 2024-01-01 was a Monday.
  return Array.from({ length: 7 }, (_, index) => format.format(new Date(Date.UTC(2024, 0, 1 + index))));
}

function Calendar(props: {
  id: string;
  year: number;
  month: number;
  value: string;
  min?: string;
  max?: string;
  onMonth: (step: number) => void;
  onChoose: (iso: string) => void;
  onClose: () => void;
}) {
  // The month may have overflowed (month 13); read it back through a date.
  const at = () => partsOf(isoOf(props.year, props.month, 1)) ?? { year: props.year, month: 1, day: 1 };
  return (
    <div
      id={props.id}
      role="dialog"
      aria-label={monthName(at().year, at().month)}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          // The calendar's own, not the drawer's it may be in.
          event.preventDefault();
          props.onClose();
        }
      }}
      class="absolute start-0 z-20 mt-1 rounded-token border border-line bg-surface p-2 shadow-overlay"
    >
      <div class="mb-2 flex items-center justify-between gap-2">
        <button type="button" aria-label={t("date.previousMonth")} onClick={() => props.onMonth(-1)} class="px-2 text-ink">
          ‹
        </button>
        <span class="text-sm font-medium text-ink">{monthName(at().year, at().month)}</span>
        <button type="button" aria-label={t("date.nextMonth")} onClick={() => props.onMonth(1)} class="px-2 text-ink">
          ›
        </button>
      </div>
      <table role="grid" class="text-center text-sm">
        <thead>
          <tr>
            <For each={weekdays()}>{(name) => <th class="px-1 font-normal text-ink-muted">{name}</th>}</For>
          </tr>
        </thead>
        <tbody>
          <For each={monthWeeks(at().year, at().month)}>
            {(week) => (
              <tr>
                <For each={week}>
                  {(iso) => (
                    <td class="p-0.5">
                      <Show when={iso}>
                        {(day) => (
                          <button
                            type="button"
                            aria-label={formatDate(day(), datePattern())}
                            aria-pressed={day() === props.value}
                            disabled={!within(day(), props.min, props.max)}
                            onClick={() => props.onChoose(day())}
                            class={`h-8 w-8 rounded-token transition-colors disabled:opacity-30 ${
                              day() === props.value ? "bg-selected font-semibold text-selected-ink" : "text-ink hover:bg-canvas"
                            }`}
                          >
                            {Number(day().slice(8))}
                          </button>
                        )}
                      </Show>
                    </td>
                  )}
                </For>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}
