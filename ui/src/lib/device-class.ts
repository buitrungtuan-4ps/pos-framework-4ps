// The device class the till draws for (ADR-0201 decision 3, as ADR-0321 decision 4 amends it). It is
// the device dimension a package screen's variants are chosen by (ADR-0189 decision 4), and it
// reaches CSS as `data-device-class` on the root, where `tablet:`, `terminal:`, `kds:` and `kiosk:`
// are variants on it (`../app.css`). It decides the layout's structure even where the width says
// otherwise.
//
// Resolved in this order:
// 1. the class the store publishes for this device: the `device_class` the `TERMINAL` entry this
//    device is bound to names, which `GET /api/session` answers (`../state/session.ts`);
// 2. until a session read has answered, the class this device was last published, remembered in
//    `localStorage` (a display fact, not personal data), so a reload does not flip the layout before
//    the edge answers;
// 3. else the screen, through the named breakpoints of `packages/shared/styles/theme.css`,
//    `terminal` from 64rem and `tablet` from 48rem, the phone below, which changes only when the
//    screen crosses a breakpoint.
//
// A session read replaces what is remembered: a class it names is kept, and one that names none
// ("read it from the screen") forgets it. The root attribute is written imperatively whenever one of
// the three changes, and once when this module loads, which is before `main.tsx` renders anything.

import { createSignal } from "solid-js";

type Watched = { readonly query: string; readonly deviceClass: string };

const BREAKPOINTS: readonly Watched[] = [
  { query: "(min-width: 64rem)", deviceClass: "DEVICE_CLASS_TERMINAL" },
  { query: "(min-width: 48rem)", deviceClass: "DEVICE_CLASS_TABLET" },
];

/** The `data-device-class` value of each class this release draws for. */
const ROOT_VALUES: Readonly<Record<string, string>> = {
  DEVICE_CLASS_PHONE: "phone",
  DEVICE_CLASS_TABLET: "tablet",
  DEVICE_CLASS_TERMINAL: "terminal",
  DEVICE_CLASS_KITCHEN_DISPLAY: "kitchen_display",
  DEVICE_CLASS_KIOSK: "kiosk",
};

/** The `localStorage` key of the last class published for this device. */
const REMEMBERED = "pos.device_class";

function read(): string {
  if (typeof matchMedia !== "function") {
    return "DEVICE_CLASS_TERMINAL";
  }
  return BREAKPOINTS.find((breakpoint) => matchMedia(breakpoint.query).matches)?.deviceClass ?? "DEVICE_CLASS_PHONE";
}

// Wrapped because storage can be unavailable (a private window, a locked-down kiosk profile), and a
// layout is not worth failing a boot over.
function remembered(): string | undefined {
  try {
    return globalThis.localStorage?.getItem(REMEMBERED) ?? undefined;
  } catch {
    return undefined;
  }
}

function remember(deviceClass: string | undefined): void {
  try {
    if (deviceClass === undefined) {
      globalThis.localStorage?.removeItem(REMEMBERED);
    } else {
      globalThis.localStorage?.setItem(REMEMBERED, deviceClass);
    }
  } catch {
    // Not kept: the next reload reads the screen until the edge answers.
  }
}

const [current, setCurrent] = createSignal(read());
// The published class, or before any session read the remembered one.
const [published, setPublished] = createSignal<string | undefined>(remembered());

/** The value the root's `data-device-class` takes: the class's, or the screen's for a class this release does not know. */
export function rootDeviceClass(): string {
  return ROOT_VALUES[deviceClass()] ?? ROOT_VALUES[current()] ?? "terminal";
}

function reflect(): void {
  if (typeof document !== "undefined") {
    document.documentElement.dataset["deviceClass"] = rootDeviceClass();
  }
}

if (typeof matchMedia === "function") {
  for (const breakpoint of BREAKPOINTS) {
    matchMedia(breakpoint.query).addEventListener("change", () => {
      setCurrent(read());
      reflect();
    });
  }
}
reflect();

/**
 * Takes the class the store publishes for this device, or none, and remembers it for the next
 * reload. `DEVICE_CLASS_UNSPECIFIED`, like an edge too old to send one, is none: the screen says.
 */
export function publishDeviceClass(deviceClass: string | undefined): void {
  const named = deviceClass === "DEVICE_CLASS_UNSPECIFIED" ? undefined : deviceClass;
  setPublished(named);
  remember(named);
  reflect();
}

/** The device class the till draws for now. */
export function deviceClass(): string {
  return published() ?? current();
}
