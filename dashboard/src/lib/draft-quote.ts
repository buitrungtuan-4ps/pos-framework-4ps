// A preview priced by POS Cloud through `pos-core` while the operator types (#1650, ADR-0292
// decision 4): one engine for the till, the cloud and the console, so the console carries no copy of
// the arithmetic.
//
// The request is rebuilt from the draft on every change and sent once the typing pauses
// (`QUOTE_DELAY_MS`); an answer to an older draft than the one on screen is dropped, so a slow reply
// never paints over a newer one. A refused draft (the cloud's `422`, the same as its save would
// get) is kept as the error to show in place of the prices.

import { type Accessor, createEffect, createSignal, on, onCleanup } from "solid-js";

import { type DraftsQuoteView, quoteDrafts, type QuoteDraftsRequest } from "../api/quote";
import { apiMessage } from "./errors";

/** How long the typing must pause before the draft is priced. */
export const QUOTE_DELAY_MS = 300;

/** The preview's state: the latest answer, why there is none, and whether one is on its way. */
export interface DraftQuote {
  readonly view: Accessor<DraftsQuoteView | null>;
  readonly error: Accessor<string | null>;
  readonly pricing: Accessor<boolean>;
}

/**
 * Prices `request()` after each pause in its changes; a `null` request clears the preview. Call
 * inside a component or root, which owns the timer.
 */
export function createDraftQuote(
  request: Accessor<QuoteDraftsRequest | null>,
  send: (body: QuoteDraftsRequest) => Promise<DraftsQuoteView> = quoteDrafts,
  delayMs = QUOTE_DELAY_MS,
): DraftQuote {
  const [view, setView] = createSignal<DraftsQuoteView | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [pricing, setPricing] = createSignal(false);
  let generation = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
  };
  createEffect(
    on(
      // Compared as text, so a redraw that rebuilt an equal request does not price it again.
      () => JSON.stringify(request()),
      () => {
        stop();
        generation += 1;
        const mine = generation;
        const body = request();
        if (body === null) {
          setView(null);
          setError(null);
          setPricing(false);
          return;
        }
        setPricing(true);
        timer = setTimeout(() => {
          timer = undefined;
          send(body)
            .then((answer) => {
              if (mine === generation) {
                setView(answer);
                setError(null);
              }
            })
            .catch((caught: unknown) => {
              if (mine === generation) {
                setView(null);
                setError(apiMessage(caught));
              }
            })
            .finally(() => {
              if (mine === generation) {
                setPricing(false);
              }
            });
        }, delayMs);
      },
    ),
  );
  onCleanup(stop);
  return { view, error, pricing };
}
