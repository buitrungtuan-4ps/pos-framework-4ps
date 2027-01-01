// One card of the store hub: a headline figure, a supporting line, and a link to the screen that
// owns the subject. Moved out of `StoreHub.tsx` so a card with its own read can live in its own file
// (UX Phase 4: the integrations card) without the hub growing past its size baseline.

import { createMemo, Show, type JSXElement } from "solid-js";

import { Card, Skeleton } from "../../components/ui";
import { KpiTile } from "../../components/kit";
import { t } from "../../i18n";
import type { Panel } from "../../lib/panel";
import type { Tone } from "../../lib/posture";
import { storeId, tenantId } from "../../state/session";
import { screenHref, type ScreenId } from "../../state/screens";

/** One card: a headline figure, a supporting line, and a link to the screen that owns the subject. */
export function HubCard<T>(props: {
  title: string;
  panel: Panel<T>;
  link: ScreenId;
  linkLabel: string;
  children: (value: T) => { headline: string; support: string; tone?: Tone };
  /**
   * An optional affordance under the answer, rendered only when the panel is ready.
   *
   * One card uses it — the region warning, which ADR-0114 requires be answerable in the place it is
   * drawn. Every other card stays read-only and links out, per ADR-0099: a hub that could edit five
   * things would be a second copy of five editors, free to drift from the real ones.
   */
  action?: (value: T) => JSXElement;
  /**
   * The step gate's outcome mark, carried on the answer rather than on the card.
   *
   * The card renders while the panel is still loading and when the read has failed; only the ready
   * branch below is the shop's actual answer, so that is where the mark goes and what the browser
   * harness waits for.
   */
  "data-outcome"?: string;
}) {
  return (
    <Card title={props.title}>
      <Show
        when={props.panel.state === "ready" ? props.panel : null}
        fallback={
          <Show
            when={props.panel.state === "failed" ? props.panel : null}
            // Two bars: a card answers with one figure and one supporting line, so that is the
            // shape the placeholder holds. A refusal stays words — there is nothing arriving for a
            // skeleton to stand in for.
            fallback={<Skeleton label={t("common.loading")} rows={2} />}
          >
            {(failed) => <p class="text-sm text-ink-muted">{failed().message}</p>}
          </Show>
        }
      >
        {(ready) => {
          // A figure read again is drawn again, in place.
          const rendered = createMemo(() => props.children(ready().value));
          // The kit's tile rather than this card's own paragraph pair (V16): the hub had the only
          // figure-first rendering in the console, written here, so every other screen that wanted
          // one either did without or invented a second. `KpiTile` is that rendering, moved where
          // the rest of the console can reach it; the card keeps what is particular to the hub —
          // the panel states and the link out.
          return (
            <div data-outcome={props["data-outcome"]}>
              <KpiTile
                label={props.title}
                value={rendered().headline}
                support={rendered().support}
                tone={rendered().tone ?? "plain"}
                action={props.action?.(ready().value)}
              />
            </div>
          );
        }}
      </Show>
      <p class="mt-3 text-sm">
        <a class="text-accent underline" href={screenHref(props.link, tenantId(), storeId())}>
          {props.linkLabel}
        </a>
      </p>
    </Card>
  );
}

