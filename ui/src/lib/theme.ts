// The device's theme: light or dark as its operator chose it in the device menu, or the system's
// until they do. A person's own display preference, kept on the device as the text size is
// (`./text-scale.ts` says why it is not a setting): without it a till that reloaded or restarted went
// back to the system's theme and was switched by hand again.
//
// The choice is the root's `data-theme` (absent: follow the system), written once when this module
// loads, which is before `main.tsx` renders anything.

/** The `localStorage` key of the theme this device's operator chose. */
const CHOSEN = "pos.theme";

type Theme = "light" | "dark";

// Wrapped because storage can be unavailable (a private window, a locked-down kiosk profile).
function kept(): Theme | undefined {
  try {
    const value = globalThis.localStorage?.getItem(CHOSEN);
    return value === "light" || value === "dark" ? value : undefined;
  } catch {
    return undefined;
  }
}

let chosen = kept();

/** Draws the page in the theme chosen on this device, or the system's where none is. */
export function applyTheme(): void {
  const root = document.documentElement;
  if (chosen === undefined) {
    delete root.dataset["theme"];
  } else {
    root.dataset["theme"] = chosen;
  }
}

/** Whether the page is drawn dark now, whoever decided it: the operator, a kitchen board or the system. */
export function drawnDark(): boolean {
  const shown = document.documentElement.dataset["theme"];
  return shown === undefined ? globalThis.matchMedia?.("(prefers-color-scheme: dark)").matches === true : shown === "dark";
}

/** Draws the page in `theme` and keeps it for the next reload. */
export function chooseTheme(theme: Theme): void {
  chosen = theme;
  applyTheme();
  try {
    globalThis.localStorage?.setItem(CHOSEN, theme);
  } catch {
    // Not kept: the next reload follows the system.
  }
}

applyTheme();
