// The sale-window rows of the placement editor (ADR-0292 decision 3): when in the week an item on
// this menu is sold. No rows is the default and means whenever the menu is open.

import { For, Index, Show } from "solid-js";

import { t } from "../../i18n";
import { Button, CheckboxField, TextField } from "../../components/ui";
import { MOST_SALE_WINDOWS, newSaleWindow, type SaleWindowDraft } from "../../lib/sale-windows";
import { weekdayNames } from "../../lib/weekdays";

export function SaleWindows(props: {
  windows: readonly SaleWindowDraft[];
  onChange: (windows: SaleWindowDraft[]) => void;
}) {
  const names = () => weekdayNames();
  const update = (index: number, change: Partial<SaleWindowDraft>) =>
    props.onChange(props.windows.map((draft, at) => (at === index ? { ...draft, ...change } : draft)));
  const full = () => props.windows.length >= MOST_SALE_WINDOWS;

  return (
    <fieldset class="flex flex-col gap-3">
      <legend class="mb-1 text-sm font-medium text-ink">{t("saleWindows.title")}</legend>
      <p class="text-xs text-ink-muted">{t("saleWindows.hint")}</p>
      {/* By position, not by object: an edit replaces the draft, and a keyed row would be rebuilt
          under the operator's cursor mid-time. */}
      <Index each={props.windows}>
        {(draft, index) => (
          <div
            class="flex flex-col gap-2 rounded border border-line p-3"
            role="group"
            data-sale-window={index}
            aria-label={t("saleWindows.number", { number: index + 1 })}
          >
            <div class="flex flex-wrap gap-x-3">
              <For each={names()}>
                {(name, bit) => (
                  <CheckboxField
                    label={name}
                    checked={draft().days[bit()] ?? false}
                    onChange={(on) =>
                      update(index, { days: draft().days.map((was, at) => (at === bit() ? on : was)) })
                    }
                  />
                )}
              </For>
            </div>
            <div class="grid gap-3 sm:grid-cols-2">
              <TextField
                label={t("saleWindows.start")}
                type="time"
                value={draft().start}
                onInput={(start) => update(index, { start })}
              />
              <TextField
                label={t("saleWindows.end")}
                type="time"
                value={draft().end}
                onInput={(end) => update(index, { end })}
              />
            </div>
            <div>
              <Button
                variant="danger-ghost"
                data-sale-windows="remove"
                onClick={() => props.onChange(props.windows.filter((_, at) => at !== index))}
              >
                {t("saleWindows.remove")}
              </Button>
            </div>
          </div>
        )}
      </Index>
      <div class="flex flex-wrap items-center gap-3">
        <Button
          variant="secondary"
          data-sale-windows="add"
          disabled={full()}
          onClick={() => props.onChange([...props.windows, newSaleWindow()])}
        >
          {t("saleWindows.add")}
        </Button>
        <Show when={full()}>
          <span class="text-xs text-ink-muted">{t("saleWindows.atMost", { count: MOST_SALE_WINDOWS })}</span>
        </Show>
      </div>
    </fieldset>
  );
}
