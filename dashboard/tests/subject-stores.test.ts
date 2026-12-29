// A subject at stores (ADR-0206 decision 4, ADR-0359): each store reads as holding it, waiting on an
// erasure, or by what it answered, and an erasure is offered only where a store holds it unasked.

import { describe, expect, it } from "vitest";

import { canEraseAtStores, pendingCount, storeStanding } from "../src/lib/subject-stores";

const row = (more: { masked?: boolean; erasure_pending?: boolean; named?: boolean; answer?: string } = {}) => ({
    store_id: "01J0000000000000000000ST01",
    masked: false,
    erasure_pending: false,
    named: true,
    ...(more.answer === undefined ? {} : { answered_at_ms: 1_000 }),
    ...more,
});
const view = (...stores: ReturnType<typeof row>[]) => ({ subject_id: "S", stores });

describe("subject stores", () => {
    it("reads each store's standing, and what it answered", () => {
        expect(storeStanding(row())).toBe("holds");
        expect(storeStanding(row({ erasure_pending: true }))).toBe("pending");
        expect(storeStanding(row({ masked: true }))).toBe("masked");
        expect(storeStanding(row({ answer: "SUBJECT_ERASURE_NOTHING_HELD" }))).toBe("nothing");
        expect(storeStanding(row({ answer: "SUBJECT_ERASURE_REFUSED_INVOICE_BUYER" }))).toBe("refused");
        expect(storeStanding(row({ answer: "SUBJECT_ERASURE_SOMETHING_NEWER" }))).toBe("answered");
    });

    it("counts the stores still to answer and offers an erasure only where one is unasked", () => {
        const sent = view(row({ erasure_pending: true }), row({ masked: true }));
        expect(pendingCount(sent)).toBe(1);
        expect(canEraseAtStores(sent)).toBe(false);
        expect(canEraseAtStores(view(row()))).toBe(true);
    });

    it("offers no erasure at a store that was only asked: the contact names it again", () => {
        const asked = view(row({ named: false, answer: "SUBJECT_ERASURE_NOTHING_HELD" }));
        expect(canEraseAtStores(asked)).toBe(false);
    });
});
