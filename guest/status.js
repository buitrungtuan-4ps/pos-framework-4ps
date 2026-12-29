// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

// The status region (ADR-0317, ADR-0324 decision 1): where the sent order stands, above the menu, and
// the page after a send.

import { get, set, watch } from "./store.js";
import { SEND_REFUSALS, el, land, paint, t, token, tokenHeaders } from "./ui.js";

const WORDS = {
  GUEST_ORDER_STAGE_RECEIVED: "guest.status_received",
  GUEST_ORDER_STAGE_ACCEPTED: "guest.status_accepted",
  GUEST_ORDER_STAGE_SENT_TO_KITCHEN: "guest.status_sent",
  GUEST_ORDER_STAGE_REFUSED: "guest.status_refused",
};

// Sent with no answer yet: its reference is still the cart's.
const unsure = () => get("followed") && get("followed") === get("reference");

let follower = null;
let pollTimer = null;

function statusLines() {
  const standing = get("standing");
  if (!get("followed")) return [];
  if (!standing) return [el("p", { class: "muted", role: "status", text: t("guest.status_checking") })];
  const refused = standing.stage === "GUEST_ORDER_STAGE_REFUSED";
  const lines = [el("p", { class: refused ? "status error" : "status", role: "status", text: t(WORDS[standing.stage] || "guest.status_checking") })];
  if (typeof standing.reason === "string" && standing.reason) {
    lines.push(el("p", { class: "muted", text: t("guest.status_reason", { reason: standing.reason }) }));
  } else if (standing.refusal) {
    lines.push(el("p", { class: "muted", text: t(SEND_REFUSALS[standing.refusal] || "guest.error") }));
  }
  return lines;
}

export function mountStatus(region) {
  let view = get("view");
  watch(["followed", "standing", "view", "strings", "reference"], () => {
    const sent = get("view") === "sent";
    paint(region, !sent || unsure() ? statusLines() : [
      ...(get("standing") ? statusLines() : [el("p", { role: "status", text: t("guest.sent") })]),
      el("p", { class: "muted", text: t("guest.pay_at_counter") }),
      el("button", { class: "primary", focusKey: "more", text: t("guest.order_more"), onClick: () => set({ view: "menu" }) }),
    ]);
    // Send went with the order region: focus follows to where the order stands.
    if (sent && view !== "sent") land(region);
    view = get("view");
  });
}

function stopFollowing() {
  follower?.close();
  follower = null;
  window.clearTimeout(pollTimer);
}

function statusQuery(withToken) {
  const query = new URLSearchParams({ reference: get("followed"), lang: get("menuLanguage") });
  if (withToken) query.set("table_token", token);
  return query;
}

// A new answer; following stops once it can no longer change.
function took(next) {
  if (!next || typeof next.stage !== "string") return;
  // Known to the store: the cart was that order, unless the store refused it.
  const taken = next.stage === "GUEST_ORDER_STAGE_REFUSED" ? {} : { cart: [] };
  set({ standing: next, ...(unsure() ? { reference: null, ...taken } : {}) });
  if (next.ended) stopFollowing();
}

// Reads every `poll_secs` when there is no stream, it is refused as busy, or it ends or drops.
async function poll() {
  window.clearTimeout(pollTimer);
  if (!get("followed")) return;
  const response = await fetch(`/v1/qr/order_status?${statusQuery(false)}`, { cache: "no-store", headers: tokenHeaders() }).catch(() => null);
  // Unknown: an unanswered send never arrived, so the guest has it back to send again.
  if (response?.status === 404) return set({ followed: null, standing: null, ...(unsure() ? { view: "menu", notice: { key: "guest.offline" } } : {}) });
  if (response?.ok) took(await response.json().catch(() => null));
  const standing = get("standing");
  if (standing?.ended) return;
  const seconds = Number.isInteger(standing?.poll_secs) && standing.poll_secs > 0 ? standing.poll_secs : 5;
  pollTimer = window.setTimeout(poll, seconds * 1000);
}

// Follows the sent order by stream where there is one, falling back to reads, never reconnecting.
export function follow() {
  stopFollowing();
  if (!get("followed")) return;
  if (typeof window.EventSource !== "function") return poll();
  const stream = new window.EventSource(`/v1/qr/order_status/stream?${statusQuery(true)}`);
  follower = stream;
  stream.addEventListener("status", (event) => {
    try {
      took(JSON.parse(event.data));
    } catch {
      // A malformed event is skipped; the next one, or a read, answers.
    }
  });
  stream.addEventListener("error", () => {
    stream.close();
    if (follower === stream) follower = null;
    if (!get("standing")?.ended) poll();
  });
}
