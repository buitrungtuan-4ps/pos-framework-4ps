// Identifier columns fold away (UX Phase 1, ux-hq #26). Nearly every table in the console carried a
// "Technical details" column — Stores, People, Floor, Devices… — so an owner's table read as half
// identifiers. A column marked `technical` is hidden until the table's own "Show technical details"
// is pressed, and the rest of the table is unchanged.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { type Column, DataTable } from "../src/components/kit";

type Row = { id: string; name: string };

const ROWS: Row[] = [{ id: "01FAKEROWAAAAAAAAAAAAAAAAA", name: "Fake store" }];

const COLUMNS: Column<Row>[] = [
  { key: "name", header: "Name", cell: (row) => row.name },
  { key: "id", header: "Technical details", technical: true, cell: (row) => row.id },
];

describe("a table's technical columns", () => {
  afterEach(cleanup);

  it("are hidden until asked for, and shown on request", () => {
    render(() => <DataTable columns={COLUMNS} rows={ROWS} empty={<p>none</p>} />);
    expect(screen.getByText("Fake store")).toBeTruthy();
    expect(screen.queryByText("01FAKEROWAAAAAAAAAAAAAAAAA")).toBeNull();
    expect(screen.queryByRole("columnheader", { name: "Technical details" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Show technical details" }));
    expect(screen.getByText("01FAKEROWAAAAAAAAAAAAAAAAA")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Hide technical details" }));
    expect(screen.queryByText("01FAKEROWAAAAAAAAAAAAAAAAA")).toBeNull();
  });

  it("offer no toggle where the table has none", () => {
    render(() => <DataTable columns={COLUMNS.slice(0, 1)} rows={ROWS} empty={<p>none</p>} />);
    expect(screen.queryByRole("button", { name: "Show technical details" })).toBeNull();
  });
});
