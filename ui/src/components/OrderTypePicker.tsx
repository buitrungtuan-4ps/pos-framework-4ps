// New order's one choice (ADR-0260, ux-store #8): one tap on one of the store's active order types
// opens the order on that type's base kind's channel, which alone sets its price and tax. The
// store's default type is drawn first and filled. Which types show is HQ's list, never the till's.
//
// The source is the till's own, "Tại quầy", unless staff change it: where the store lists sources,
// one line under the types names the source and opens the store's list on a tap, so the common order
// is one tap and a phone order two more, rather than every order answering two questions.

import { For, Show, createSignal } from "solid-js";

import { t } from "../i18n";
import {
  channelOf,
  offeredSources,
  offeredTypes,
  sourceLabel,
  typeLabel,
  type OrderRecording,
} from "../state/order-channels";

export function OrderTypePicker(props: { onPick: (channel: string, recording: OrderRecording) => void }) {
  const [source, setSource] = createSignal<string | undefined>(undefined);
  const [changing, setChanging] = createSignal(false);
  const sourceName = () => {
    const picked = offeredSources().find((offered) => offered.source === source());
    return picked === undefined ? t("counter.source_pos") : sourceLabel(picked);
  };
  return (
    <div data-component="order-type-picker">
      <p class="mt-3 text-sm font-medium text-ink">{t("counter.order_type")}</p>
      <div class="mt-1 grid grid-cols-2 gap-2">
        <For each={offeredTypes()}>
          {(offered) => (
            <button
              type="button"
              class="min-h-money rounded-token border border-primary px-4 text-lg font-semibold text-ink"
              classList={{ "bg-primary text-primary-ink": offered.default }}
              data-step="pickType"
              data-order-type={offered.order_type}
              onClick={() =>
                props.onPick(channelOf(offered), { order_type: offered.order_type, sale_source: source() })
              }
            >
              {typeLabel(offered)}
            </button>
          )}
        </For>
      </div>
      <Show when={offeredSources().length > 0}>
        <Show
          when={changing()}
          fallback={
            <button
              type="button"
              class="mt-2 min-h-touch rounded-token px-2 text-sm text-ink-muted underline"
              data-step="changeSource"
              onClick={() => setChanging(true)}
            >
              {t("counter.source_now", { source: sourceName() })}
            </button>
          }
        >
          <p class="mt-3 text-sm font-medium text-ink">{t("counter.source")}</p>
          <div class="mt-1 flex flex-wrap gap-2" role="radiogroup" aria-label={t("counter.source")}>
            <For each={[undefined, ...offeredSources()]}>
              {(offered) => (
                <button
                  type="button"
                  role="radio"
                  aria-checked={source() === offered?.source}
                  class="min-h-touch rounded-token border px-4"
                  classList={{
                    "border-primary bg-primary text-primary-ink": source() === offered?.source,
                    "border-line text-ink": source() !== offered?.source,
                  }}
                  data-step="pickSource"
                  onClick={() => setSource(offered?.source)}
                >
                  {offered === undefined ? t("counter.source_pos") : sourceLabel(offered)}
                </button>
              )}
            </For>
          </div>
        </Show>
      </Show>
    </div>
  );
}
