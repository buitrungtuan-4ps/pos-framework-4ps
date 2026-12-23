// Why an item's button will not sell it, in the price's place: "Unavailable", and under it, when
// the item is sold only at certain times (ADR-0292 decision 3), when it is: "Mon–Fri 06:00–10:30".
//
// The edge decides whether the item is on sale now, in the store's zone (`pos_core::menu::sold_at`),
// and says so in `available`; the till does not work it out again. It only shows the windows beside
// the refusal, so a cashier asked for the breakfast pizza at noon can say when it comes back.

import { Show } from "solid-js";

import type { MenuItemResponse } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import { describeWindows, type WindowWords } from "../../../packages/shared/time/weekly-windows";

const WEEKDAYS: readonly MessageKey[] = [
  "weekday.mon",
  "weekday.tue",
  "weekday.wed",
  "weekday.thu",
  "weekday.fri",
  "weekday.sat",
  "weekday.sun",
];

/** The till's words for a weekly window, in the language it is showing. */
export function windowWords(): WindowWords {
  return {
    weekdays: WEEKDAYS.map((key) => t(key)),
    everyDay: t("sale_windows.every_day"),
    window: (days, start, end) => t("sale_windows.window", { days, start, end }),
  };
}

export function UnavailableWords(props: { item: MenuItemResponse }) {
  const windows = () => props.item.availability ?? [];
  return (
    <span class="flex flex-col items-end">
      <span>{t("order.unavailable")}</span>
      <Show when={windows().length > 0}>
        <span class="text-xs" data-outcome="item-sale-windows">
          {describeWindows(windows(), windowWords())}
        </span>
      </Show>
    </span>
  );
}
