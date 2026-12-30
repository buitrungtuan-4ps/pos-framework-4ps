// Choosing a place in a searched list, as a person does: open it by its label, press the option.

import { fireEvent, screen } from "@solidjs/testing-library";

export function openPlaces(label: string): HTMLElement {
  fireEvent.click(screen.getByRole("button", { name: label }));
  return screen.getByRole("listbox", { name: label });
}

export function pickPlace(label: string, option: string): void {
  openPlaces(label);
  fireEvent.click(screen.getByRole("option", { name: option }));
}
