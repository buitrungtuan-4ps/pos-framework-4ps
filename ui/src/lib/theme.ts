// The device's theme: light or dark as its operator chose it in the device menu, or the system's
// until they do. A person's own display preference, kept on the device as the text size is
// (`./text-scale.ts` says why it is not a setting): without it a till that reloaded or restarted went
// back to the system's theme and was switched by hand again.
//
// The choice is the root's `data-theme` (absent: follow the system), written once when this module
// loads, which is before `main.tsx` renders anything.
//
// The kitchen's screens keep a choice of their own: they are dark until light is chosen on one of
// them, whatever the device's other screens are drawn in.

/** The `localStorage` key of the theme this device's operator chose. */
const CHOSEN = "pos.theme";
/** The one chosen on a kitchen screen. */
const KITCHEN = "pos.theme.kitchen";

type Theme = "light" | "dark";

// Wrapped because storage can be unavailable (a private window, a locked-down kiosk profile).
function kept(key: string): Theme | undefined {
  try {
    const value = globalThis.localStorage?.getItem(key);
    return value === "light" || value === "dark" ? value : undefined;
  } catch {
    return undefined;
  }
}

const chosen: Record<string, Theme | undefined> = { [CHOSEN]: kept(CHOSEN), [KITCHEN]: kept(KITCHEN) };

// Counted, not a flag: going from the board to the pass may mount the one before it drops the other.
let kitchens = 0;
const key = () => (kitchens > 0 ? KITCHEN : CHOSEN);

/** Draws the page in the theme chosen here, or where none is, the system's, and a kitchen screen dark. */
function applyTheme(): void {
  const root = document.documentElement;
  const theme = chosen[key()] ?? (kitchens > 0 ? "dark" : undefined);
  if (theme === undefined) {
    delete root.dataset["theme"];
  } else {
    root.dataset["theme"] = theme;
  }
}

/** A kitchen screen is shown (`1`) or left (`-1`). */
export function kitchenShown(by: 1 | -1): void {
  kitchens += by;
  applyTheme();
}

/** Whether the page is drawn dark now, whoever decided it: the operator, a kitchen board or the system. */
export function drawnDark(): boolean {
  const shown = document.documentElement.dataset["theme"];
  return shown === undefined ? globalThis.matchMedia?.("(prefers-color-scheme: dark)").matches === true : shown === "dark";
}

/** Draws the page in `theme` and keeps it for the next reload: for the kitchen's screens where one is shown. */
export function chooseTheme(theme: Theme): void {
  chosen[key()] = theme;
  applyTheme();
  try {
    globalThis.localStorage?.setItem(key(), theme);
  } catch {
    // Not kept: the next reload starts over.
  }
}

applyTheme();
