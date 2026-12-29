// Watching a card the terminal is being asked for (ADR-0353 decision 9). The store server may stop
// answering the request before the terminal does, and another till may be the one that asked: either way
// the till reads the attempt again until it is no longer being asked for, and never sends it again.

import { ApiError, api } from "../api/client";
import { RECHECK_EVERY_MS } from "./money-act";

/**
 * What a card attempt came to: held under this payment, for a person to resolve; no longer holding the
 * bill, so it was taken or declined; or never read.
 */
export type CardFate = { readonly held: string } | "ended" | "unread";

const REQUESTED = "PAYMENT_OUTCOME_REQUESTED";

const pause = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/**
 * Reads the attempt that holds `billId` until the terminal is no longer being asked, calling `asking`
 * when it is. Once it has been seen being asked, a read that fails is tried again. `null` when `wanted`
 * says the screen has moved on.
 */
export async function watchCard(
  billId: string,
  asking: () => void,
  wanted: () => boolean,
  wait: (ms: number) => Promise<void> = pause,
): Promise<CardFate | null> {
  let seen = false;
  while (wanted()) {
    try {
      const card = await api.parkedCard(billId);
      if (card.outcome !== REQUESTED) {
        return wanted() ? { held: card.payment_id } : null;
      }
      seen = true;
      asking();
    } catch (caught) {
      if (caught instanceof ApiError && caught.status === 404) {
        return wanted() ? "ended" : null;
      }
      if (!seen) {
        return "unread";
      }
    }
    await wait(RECHECK_EVERY_MS);
  }
  return null;
}
