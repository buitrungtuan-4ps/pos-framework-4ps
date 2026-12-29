// The console's modals share one native `<dialog>` (`lib/dialog.ts`; ADR-0320 decision 6). A browser
// checks the focus trap itself (`replay.spec.mjs`); the rules the console adds are pinned here.

import { cleanup, fireEvent, render, screen, within } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it } from "vitest";

import { ConfirmDialog, Drawer, RowActions } from "../src/components/kit";
import { toast, ToastHost } from "../src/components/Toast";

/** A row whose menu opens a drawer, which can ask a question over itself. */
function Screen() {
  const [open, setOpen] = createSignal(false);
  const [asking, setAsking] = createSignal(false);
  return (
    <>
      <RowActions label="Actions">
        <button type="button" onClick={() => setOpen(true)}>
          Edit
        </button>
      </RowActions>
      <Drawer open={open()} title="Edit it" closeLabel="Close" onClose={() => setOpen(false)}>
        <input aria-label="Name" />
        <button type="button" onClick={() => setAsking(true)}>
          Archive
        </button>
      </Drawer>
      <ConfirmDialog
        open={asking()}
        title="Archive it?"
        message="It goes."
        confirmLabel="Yes"
        cancelLabel="No"
        closeLabel="Close"
        onConfirm={() => setAsking(false)}
        onCancel={() => setAsking(false)}
      />
      <ToastHost />
    </>
  );
}

function openDrawer() {
  render(() => <Screen />);
  fireEvent.click(screen.getByRole("button", { name: "Actions" }));
  const entry = screen.getByRole("button", { name: "Edit" });
  entry.focus();
  fireEvent.click(entry);
  return screen.getByRole("dialog", { name: "Edit it" });
}

const escape = () => fireEvent.keyDown(window, { key: "Escape" });

describe("a modal", () => {
  afterEach(cleanup);

  it("starts the focus on its title, so that opening a form chooses nothing", () => {
    const drawer = openDrawer();
    expect(document.activeElement).toBe(within(drawer).getByRole("heading"));
  });

  it("gives the focus back beside what opened it when that is gone, as a menu's entry is", () => {
    openDrawer();
    escape();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Actions" }));
  });

  it("closes one at a time on Escape, the one on top first", () => {
    openDrawer();
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    expect(screen.getAllByRole("dialog")).toHaveLength(2);
    escape();
    expect(screen.getAllByRole("dialog").map((dialog) => dialog.getAttribute("aria-labelledby"))).toHaveLength(1);
    expect(screen.getByRole("dialog", { name: "Edit it" })).toBeTruthy();
    escape();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("closes on a press on the scrim, not on one that began in a field", () => {
    const drawer = openDrawer();
    // A text selection let go outside: the browser gives the click to the scrim.
    fireEvent.pointerDown(within(drawer).getByLabelText("Name"));
    fireEvent.click(drawer);
    expect(screen.getByRole("dialog")).toBeTruthy();
    fireEvent.pointerDown(drawer);
    fireEvent.click(drawer);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("asks before Escape, the scrim or ✕ throws away what was typed", () => {
    const drawer = openDrawer();
    fireEvent.input(within(drawer).getByLabelText("Name"), { target: { value: "Oven" } });
    escape();
    expect(within(drawer).getByText("Discard your unsaved changes?")).toBeTruthy();
    fireEvent.click(within(drawer).getByRole("button", { name: "Keep editing" }));
    fireEvent.click(within(drawer).getByRole("button", { name: "Close" }));
    fireEvent.click(within(drawer).getByRole("button", { name: "Discard" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    // Opened again, it has nothing to lose.
    fireEvent.click(screen.getByRole("button", { name: "Actions" }));
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    escape();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("holds the toasts raised while it is open, which the page behind it would hide", () => {
    const drawer = openDrawer();
    toast.ok("Saved it");
    expect(drawer.contains(screen.getByText("Saved it"))).toBe(true);
    escape();
    expect(screen.getByText("Saved it")).toBeTruthy();
  });
});
