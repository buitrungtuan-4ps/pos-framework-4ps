// The country the new-store wizard asked for, carried to the Settings area's Store profile group in
// its link (UX Phase 2; the Store settings screen until step 4.9): `?country=VN`. On a store that
// names no country yet, the group's form chooses it once the store's read lands, which fills the
// country's pack into the form, as choosing it by hand does. Nothing is saved or applied: the
// operator still saves the draft and applies it. A store that names a country keeps its own.

import { createEffect, type Accessor } from "solid-js";

import type { Country } from "../api/schemas";

/** The `country` the page's address carries, upper-cased, or `""`. Read from the address itself. */
function linkedCountry(): string {
  try {
    return (new URLSearchParams(window.location.search).get("country") ?? "").trim().toUpperCase();
  } catch {
    return "";
  }
}

/** Chooses the linked country once, on a store with none, when it is one the registry knows. */
export function useCountryFromLink(
  ready: Accessor<boolean>,
  current: Accessor<string>,
  countries: Accessor<readonly Country[]>,
  choose: (code: string) => void,
): void {
  let done = false;
  createEffect(() => {
    const code = linkedCountry();
    if (done || !ready() || code === "") {
      return;
    }
    done = true;
    if (current() === "" && countries().some((known) => known.code === code)) {
      choose(code);
    }
  });
}
