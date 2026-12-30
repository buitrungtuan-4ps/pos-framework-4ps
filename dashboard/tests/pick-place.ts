// Choosing a place in a searched list, as a person does: open it by its label, press the option.

import { fireEvent, screen } from "@solidjs/testing-library";

export function openPlaces(label: string): HTMLElement {
  // The button's name is its label, then what it holds.
  fireEvent.click(screen.getByRole("button", { name: (name) => name === label || name.startsWith(`${label} `) }));
  return screen.getByRole("listbox", { name: label });
}

export function pickPlace(label: string, option: string): void {
  openPlaces(label);
  fireEvent.click(screen.getByRole("option", { name: option }));
}
