// A row's action menu closes like the header's dropdowns do, and Escape hands focus back.
//
// `RowActions` closed on Escape but left focus on an entry that no longer existed, so it fell to
// `<body>` and a keyboard user started again from the top of the page. It now returns focus to the
// trigger when focus was inside the menu, and its outside-press listener is the shared
// `useClickOutside` (`pointerdown`) rather than a copy of it on `mousedown`. From Jules PR #659.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { RowActions } from "../src/components/kit";

afterEach(cleanup);

describe("RowActions component", () => {
  it("opens and closes the action menu on trigger click", () => {
    render(() => (
      <RowActions label="Actions">
        <button type="button">Edit</button>
      </RowActions>
    ));

    const trigger = screen.getByRole("button", { name: "Actions" });
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("group", { name: "Actions" })).toBeNull();

    fireEvent.click(trigger);
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("group", { name: "Actions" })).not.toBeNull();
    expect(screen.getByRole("button", { name: "Edit" })).not.toBeNull();

    fireEvent.click(trigger);
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByRole("group", { name: "Actions" })).toBeNull();
  });

  it("closes the menu on outside click via pointerdown", () => {
    render(() => (
      <div>
        <div data-testid="outside">Outside area</div>
        <RowActions label="Actions">
          <button type="button">Delete</button>
        </RowActions>
      </div>
    ));

    const trigger = screen.getByRole("button", { name: "Actions" });
    fireEvent.click(trigger);
    expect(screen.getByRole("group", { name: "Actions" })).not.toBeNull();

    const outside = screen.getByTestId("outside");
    fireEvent.pointerDown(outside);

    expect(screen.queryByRole("group", { name: "Actions" })).toBeNull();
  });

  it("restores focus to trigger button when dismissed with Escape key", () => {
    render(() => (
      <RowActions label="Actions">
        <button type="button">Action item</button>
      </RowActions>
    ));

    const trigger = screen.getByRole("button", { name: "Actions" });
    trigger.focus();
    fireEvent.click(trigger);

    const actionItem = screen.getByRole("button", { name: "Action item" });
    actionItem.focus();
    expect(document.activeElement).toBe(actionItem);

    fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.queryByRole("group", { name: "Actions" })).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it("promises no ARIA menu: its entries are ordinary buttons, reached with Tab", () => {
    // `role="menu"` tells a screen reader to expect `menuitem`s and to move with the arrow keys.
    // Neither was there, so the entries were announced as nothing and the keys did nothing.
    render(() => (
      <RowActions label="Actions">
        <button type="button">Edit</button>
      </RowActions>
    ));
    const trigger = screen.getByRole("button", { name: "Actions" });
    expect(trigger.hasAttribute("aria-haspopup")).toBe(false);
    fireEvent.click(trigger);
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(document.getElementById(trigger.getAttribute("aria-controls") ?? "")).toBe(
      screen.getByRole("group", { name: "Actions" }),
    );
  });
});
