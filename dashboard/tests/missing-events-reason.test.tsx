// Events a store can no longer send again are acknowledged with a reason, and the reconciliation history says
// what was sent again and what is still missing (ADR-0381).

import { createSignal } from "solid-js";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { Alert } from "../src/api/schemas";
import { t } from "../src/i18n";
import { MissingReason } from "../src/screens/Alerts";
import { runResult } from "../src/screens/Reconcile";

afterEach(cleanup);

const alert = { id: "a1", kind: "events_missing" } as Alert;

describe("acknowledging missing events", () => {
  it("waits for a reason that is not blank nor too long, and forgets it once closed", () => {
    const [asking, setAsking] = createSignal<Alert | null>(alert);
    const onConfirm = vi.fn();
    render(() => (
      <MissingReason alert={asking()} busy={false} onConfirm={onConfirm} onCancel={() => setAsking(null)} />
    ));
    const button = () => screen.getByRole("button", { name: t("alerts.acknowledge") }) as HTMLButtonElement;
    const field = () => screen.getByRole("textbox") as HTMLTextAreaElement;
    const type = (value: string) => fireEvent.input(field(), { target: { value } });
    expect(button().disabled).toBe(true);
    type("   ");
    expect(button().disabled).toBe(true);
    type("x".repeat(281));
    expect(button().disabled).toBe(true);
    type(" The box burned down. ");
    fireEvent.click(button());
    expect(onConfirm).toHaveBeenCalledWith(alert, "The box burned down.");
    setAsking(null);
    setAsking(alert);
    expect(field().value).toBe("");
  });
});

describe("what a reconciliation found", () => {
  it("says what was sent again, what is missing, both, or that it is in sync", () => {
    const sent = t("reconcile.repushed", { count: "4" });
    const missing = t("reconcile.short", { count: "2" });
    expect(runResult({ missing_found: 0, events_resent: 0 })).toBe(t("reconcile.inSync"));
    expect(runResult({ missing_found: 2, events_resent: 0 })).toBe(missing);
    expect(runResult({ missing_found: 0, events_resent: 4 })).toBe(sent);
    expect(runResult({ missing_found: 2, events_resent: 4 })).toBe(`${sent} · ${missing}`);
  });
});
