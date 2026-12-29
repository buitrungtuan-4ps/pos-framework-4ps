// What is wrong with a field is said with the field, not only drawn near it (WCAG 1.3.1, 3.3.1).

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { FormField } from "../src/components/kit";
import { CellField, NumberField } from "../src/components/ui";

afterEach(cleanup);

/** The text a screen reader adds after the element's name. */
const described = (element: HTMLElement) =>
  (element.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((id) => document.getElementById(id)?.textContent ?? "")
    .join(" ")
    .trim();

describe("a field's error", () => {
  it("is read with a number and marks it invalid, after its hint", () => {
    render(() => <NumberField label="Guests" value={40} onChange={() => undefined} hint="From 1 to 20" error="At most 20" />);
    const field = screen.getByLabelText(/^Guests/);
    expect(described(field)).toBe("From 1 to 20 At most 20");
    expect(field.getAttribute("aria-invalid")).toBe("true");
  });

  it("leaves a number that is fine unmarked", () => {
    render(() => <NumberField label="Guests" value={4} onChange={() => undefined} />);
    const field = screen.getByLabelText("Guests");
    expect(field.hasAttribute("aria-invalid")).toBe(false);
    expect(field.hasAttribute("aria-describedby")).toBe(false);
  });

  it("is read with a grid's cell, which has no room for one of its own", () => {
    render(() => (
      <>
        <CellField label="Food Dine-in" value="ten" onInput={() => undefined} errorId="why" />
        <p id="why">Not a percent</p>
      </>
    ));
    const cell = screen.getByLabelText("Food Dine-in");
    expect(described(cell)).toBe("Not a percent");
    expect(cell.getAttribute("aria-invalid")).toBe("true");
  });

  it("belongs to a named group when the field is several controls", () => {
    render(() => (
      <FormField label="Permissions" error="Choose one">
        <label>
          <input type="checkbox" /> Refund
        </label>
      </FormField>
    ));
    expect(described(screen.getByRole("group", { name: "Permissions" }))).toBe("Choose one");
  });
});
