// The device's text size (migration plan step 3.9): standard, large or largest, chosen in the device
// menu, for older eyes and for a screen in glare.
//
// # Why it is the device's and not a setting
//
// It is a person's own display preference, which ADR-0160 decision 4 keeps on the device beside the
// till's UI language and the kitchen chime: it changes nothing the store does or prints, so it is not
// configuration and has no field in `pos-proto`, no entry in the settings register and no snapshot.
// ADR-0320 decision 3 names it the same way: `--text-scale`, "a device preference", not a tenant
// setting. It is kept in `localStorage` as the language choice is (`../i18n/index.ts`): a display
// fact about this screen, never personal data.
//
// # How it reaches the type
//
// The step is the root's `data-text-scale` (absent for standard). `packages/shared/styles/scale.css`
// turns it into `--text-scale`, and every type token in `theme.css` is multiplied by it, so the
// numbers live in the tokens and this module never restates one. It is written once when this module
// loads, which is before `main.tsx` renders anything, so a till that restarts does not draw a frame
// at the wrong size first.

import { createSignal } from "solid-js";

/** The steps, smallest first: the order the device menu's button goes through them. */
export const TEXT_SCALES = ["standard", "large", "largest"] as const;

export type TextScale = (typeof TEXT_SCALES)[number];

/** The `localStorage` key of the step this device's operator chose. */
const CHOSEN = "pos.text_scale";

// Wrapped because storage can be unavailable (a private window, a locked-down kiosk profile), and a
// text size is not worth failing a boot over.
function chosen(): TextScale {
  try {
    const value = globalThis.localStorage?.getItem(CHOSEN);
    return TEXT_SCALES.find((step) => step === value) ?? "standard";
  } catch {
    return "standard";
  }
}

function keep(step: TextScale): void {
  try {
    if (step === "standard") {
      globalThis.localStorage?.removeItem(CHOSEN);
    } else {
      globalThis.localStorage?.setItem(CHOSEN, step);
    }
  } catch {
    // Not kept: the next reload draws the standard size.
  }
}

function reflect(step: TextScale): void {
  if (typeof document === "undefined") {
    return;
  }
  if (step === "standard") {
    delete document.documentElement.dataset["textScale"];
  } else {
    document.documentElement.dataset["textScale"] = step;
  }
}

const [textScale, setTextScaleSignal] = createSignal<TextScale>(chosen());
export { textScale };
reflect(textScale());

/** The step after `step`, back to standard after the largest. */
export function nextTextScale(step: TextScale): TextScale {
  return TEXT_SCALES[(TEXT_SCALES.indexOf(step) + 1) % TEXT_SCALES.length] ?? "standard";
}

/** Draws the till at `step` and keeps it for the next reload. */
export function setTextScale(step: TextScale): void {
  setTextScaleSignal(step);
  keep(step);
  reflect(step);
}
