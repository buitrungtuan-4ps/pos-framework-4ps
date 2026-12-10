// The sale screen's grid (UX Phase 5, ux-hq #14): a button moves by dragging or with the arrow keys,
// Delete takes it off the grid, a drop on a held cell swaps the two, and a button off the grid can be
// placed on the first free cell without a mouse.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import { LayoutGrid, moveBy } from "../src/screens/layout/LayoutGrid";
import type { LayoutButton } from "../src/api/schemas";

const button = (id: string, label: string, position: { column: number; row: number } | null) =>
  ({
    menu_item_id: id,
    label,
    position,
    display_category_id: "D1",
    display_subcategory_id: null,
    sales_channel: "SALES_CHANNEL_DINE_IN",
    sort: 0,
    tenant_id: "T",
    etag: "e",
  }) as unknown as LayoutButton;

describe("the sale screen grid", () => {
  afterEach(cleanup);

  it("moves one cell per arrow key, never off the grid, and Delete takes it off", () => {
    expect(moveBy({ column: 1, row: 1 }, "ArrowRight")).toEqual({ column: 2, row: 1 });
    expect(moveBy({ column: 0, row: 0 }, "ArrowLeft")).toEqual({ column: 0, row: 0 });
    expect(moveBy({ column: 0, row: 0 }, "ArrowUp")).toEqual({ column: 0, row: 0 });
    expect(moveBy({ column: 0, row: 0 }, "Delete")).toBeNull();
    expect(moveBy({ column: 0, row: 0 }, "a")).toBeUndefined();
  });

  it("moves a focused button with the keyboard, swapping with the one it lands on", () => {
    const onMove = vi.fn();
    const pizza = button("I1", "Pizza", { column: 0, row: 0 });
    const tea = button("I2", "Trà", { column: 1, row: 0 });
    render(() => <LayoutGrid buttons={[pizza, tea]} busy={false} onEdit={vi.fn()} onMove={onMove} />);
    fireEvent.keyDown(screen.getByRole("button", { name: /^Pizza,/ }), { key: "ArrowRight" });
    expect(onMove).toHaveBeenCalledWith(pizza, { column: 1, row: 0 }, tea);
    fireEvent.keyDown(screen.getByRole("button", { name: /^Trà,/ }), { key: "ArrowDown" });
    expect(onMove).toHaveBeenLastCalledWith(tea, { column: 1, row: 1 }, null);
  });

  it("drops a dragged button on a cell, and places a tray button on the first free cell", () => {
    const onMove = vi.fn();
    const pizza = button("I1", "Pizza", { column: 0, row: 0 });
    const loose = button("I3", "Bánh", null);
    const { container } = render(() => (
      <LayoutGrid buttons={[pizza, loose]} busy={false} onEdit={vi.fn()} onMove={onMove} />
    ));
    fireEvent.dragStart(screen.getByRole("button", { name: "Bánh" }));
    fireEvent.drop(container.querySelector('[data-cell="2,0"]')!);
    expect(onMove).toHaveBeenCalledWith(loose, { column: 2, row: 0 }, null);

    fireEvent.click(screen.getAllByRole("button", { name: /Place on the grid|Đặt vào lưới/ })[0]!);
    expect(onMove).toHaveBeenLastCalledWith(loose, { column: 1, row: 0 }, null);
  });
});
