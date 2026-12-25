// `state/table-check.ts`: the order screen's total is the figure of the order it shows, and never one
// the edge gave for another. Found on the phase-11 demo: a table cleaned after its last bill was paid,
// then seated again, showed "No items yet" over that paid bill's subtotal, tax and total, and a paid
// table waiting for cleaning showed what it had paid; a reload put both right.

import { createRoot, createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { api } from "../src/api/client";
import type { CheckResponse } from "../src/api/schemas";
import { createTableCheck } from "../src/state/table-check";
import { updateStore } from "../src/state/store";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });

function figure(total: number): CheckResponse {
    return {
        subtotal: vnd(total),
        discount_total: vnd(0),
        comp_total: vnd(0),
        manual_discount_total: vnd(0),
        tax_total: vnd(0),
        total_due: vnd(total),
        fee_lines: [],
    } as CheckResponse;
}

// Long enough for a read the screen would make to have been made and answered.
const settle = () => new Promise((resolve) => setTimeout(resolve, 120));

function mounted(table: string) {
    return createRoot((dispose) => {
        const [key] = createSignal(table);
        return { ...createTableCheck(key, () => true), dispose };
    });
}

afterEach(() => vi.restoreAllMocks());

describe("the total on the order screen", () => {
    it("is never a figure read before the table's order was opened", async () => {
        // The edge still points the cleaned table at the order it last paid, until the seat lands.
        let seated = false;
        const read = vi
            .spyOn(api, "check")
            .mockImplementation(() => Promise.resolve(figure(seated ? 0 : 240_000)));
        const screen = mounted("TB2");
        await settle();
        expect(screen.check()?.total_due.amount_minor).not.toBe(240_000);

        // The seat lands: the table's new order, with nothing on it yet.
        seated = true;
        updateStore((draft) => {
            draft.tableOrder["TB2"] = "01NEWORDER";
            draft.orderTable["01NEWORDER"] = "TB2";
        });
        await vi.waitFor(() => expect(screen.check()?.total_due.amount_minor).toBe(0));
        expect(read).toHaveBeenCalledWith("TB2");
        screen.dispose();
    });

    it("is not the paid order's figure on a table waiting for cleaning", async () => {
        updateStore((draft) => {
            draft.tableOrder["TB1"] = "01PAIDORDER";
            draft.orderTable["01PAIDORDER"] = "TB1";
            draft.liveOrders["01PAIDORDER"] = false;
        });
        vi.spyOn(api, "check").mockResolvedValue(figure(150_000));
        const screen = mounted("TB1");
        await settle();
        expect(screen.check()).toBeUndefined();
        screen.dispose();
    });

});

describe("a figure kept with its order", () => {
    it("drops a read that answers after the table has moved on to another order", async () => {
        updateStore((draft) => {
            draft.tableOrder["TB3"] = "01FIRSTORDER";
            draft.liveOrders["01FIRSTORDER"] = true;
        });
        let answer: (value: CheckResponse) => void = () => undefined;
        vi.spyOn(api, "check")
            .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)))
            .mockResolvedValue(figure(0));
        const screen = mounted("TB3");
        await vi.waitFor(() => expect(api.check).toHaveBeenCalledTimes(1));
        updateStore((draft) => {
            draft.liveOrders["01FIRSTORDER"] = false;
            draft.tableOrder["TB3"] = "01SECONDORDER";
        });
        answer(figure(99_000));
        await vi.waitFor(() => expect(screen.check()?.total_due.amount_minor).toBe(0));
        screen.dispose();
    });

    it("shows a seated table's own figure", async () => {
        updateStore((draft) => {
            draft.tableOrder["TB4"] = "01LIVEORDER";
            draft.liveOrders["01LIVEORDER"] = true;
        });
        vi.spyOn(api, "check").mockResolvedValue(figure(45_000));
        const screen = mounted("TB4");
        await vi.waitFor(() => expect(screen.check()?.total_due.amount_minor).toBe(45_000));
        screen.dispose();
    });
});

describe("a read of the figure that fails", () => {
    it("is read again on its own, with no change to the order", async () => {
        // The one failing read was the last one (the line's own confirmation): nothing would read
        // it again, and the total stayed at "—" (a CI replay, 2026-12-22).
        updateStore((draft) => {
            draft.tableOrder["TB5"] = "01RETRYORDER";
            draft.liveOrders["01RETRYORDER"] = true;
        });
        const read = vi
            .spyOn(api, "check")
            .mockRejectedValueOnce(new Error("a blip"))
            .mockResolvedValue(figure(43_450));
        const screen = mounted("TB5");
        await vi.waitFor(() => expect(screen.check()?.total_due.amount_minor).toBe(43_450), { timeout: 2_000 });
        expect(read).toHaveBeenCalledTimes(2);
        screen.dispose();
    });

    it("is not asked for in a loop when every read fails", async () => {
        updateStore((draft) => {
            draft.tableOrder["TB6"] = "01DOWNORDER";
            draft.liveOrders["01DOWNORDER"] = true;
        });
        vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
        try {
            const read = vi.spyOn(api, "check").mockRejectedValue(new Error("the edge is down"));
            const screen = mounted("TB6");
            for (let tick = 0; tick < 10; tick += 1) {
                await vi.advanceTimersByTimeAsync(2_000);
            }
            // The first read, and one more per delay in the bounded list.
            expect(read).toHaveBeenCalledTimes(4);
            expect(screen.check()).toBeUndefined();
            screen.dispose();
        } finally {
            vi.useRealTimers();
        }
    });
});

