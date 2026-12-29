// Where a subject held at stores stands (ADR-0206 decision 4, ADR-0359): a value typed at a till stays on
// its store, so an erasure is sent to each store by id and stays pending until the store answers, and the
// store says what it did.

import type { SubjectStores } from "../api/schemas";

type SubjectStore = SubjectStores["stores"][number];

/** A store's standing for one subject. */
export type StoreStanding = "masked" | "pending" | "nothing" | "refused" | "answered" | "holds";

/** The standing of one store row. A masked subject stays masked, whatever was asked since. */
export function storeStanding(store: SubjectStore): StoreStanding {
    if (store.masked) return "masked";
    if (store.erasure_pending) return "pending";
    if (store.answer === "SUBJECT_ERASURE_NOTHING_HELD") return "nothing";
    if (store.answer === "SUBJECT_ERASURE_REFUSED_INVOICE_BUYER") return "refused";
    // An answer this console does not know is never shown as an erasure.
    return store.answered_at_ms === undefined ? "holds" : "answered";
}

/** How many stores still have to answer an erasure. */
export function pendingCount(view: SubjectStores): number {
    return view.stores.filter((store) => storeStanding(store) === "pending").length;
}

/** Whether an erasure would reach a store that holds the subject, has not masked it and is not asked. */
export function canEraseAtStores(view: SubjectStores): boolean {
    return view.stores.some((store) => store.named && !store.masked && !store.erasure_pending);
}
