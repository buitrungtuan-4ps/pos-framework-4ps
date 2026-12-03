// The reports' bar chart, shared by the revenue panel and the store activity screen.

import { For, Show } from "solid-js";

import { t } from "../../i18n";

/** A minimal, theme-aware inline-SVG bar chart. The data table beside it carries the real values, so
 * the chart is decorative — labelled for a screen reader, but not the source of truth. */
export function BarChart(props: { data: number[]; label: string }) {
  const max = () => Math.max(1, ...props.data);
  const count = () => Math.max(1, props.data.length);
  return (
    <Show
      when={props.data.length > 0}
      fallback={<p class="text-sm text-ink-muted">{t("reports.noChart")}</p>}
    >
      <svg
        viewBox="0 0 100 100"
        preserveAspectRatio="none"
        class="h-28 w-full text-accent"
        role="img"
        aria-label={props.label}
      >
        <For each={props.data}>
          {(value, index) => {
            const width = 100 / count();
            const height = (value / max()) * 100;
            return (
              <rect
                x={index() * width + width * 0.1}
                y={100 - height}
                width={width * 0.8}
                height={height}
                fill="currentColor"
              />
            );
          }}
        </For>
      </svg>
    </Show>
  );
}
