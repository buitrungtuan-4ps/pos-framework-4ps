// The currency new money starts in: a first price, an open price.
//
// These forms started in đồng whichever country the chain was in, and the item form had nowhere to
// change it, so the first price of an item in Japan was written in VND and refused later, by the
// menu's compile or by the store. A price that exists always keeps its own currency; this answers
// only for one that does not.

import { type Accessor, createEffect, createSignal, on } from "solid-js";

import { api } from "../api/client";
import { storeCountries } from "../api/country-scope";
import { storeId, tenantId } from "../state/session";
import { storeCurrency } from "./fees";

/**
 * What the store in context sells in, else the one currency every store of the chain shares by its
 * published country, else `""`: a chain in two countries has to be asked.
 */
export async function startingCurrency(tenant: string, store: string): Promise<string> {
  const own = store ? storeCurrency(await api.effectiveConfig(tenant, store).catch(() => null)) : null;
  if (own) {
    return own;
  }
  const [located, countries] = await Promise.all([storeCountries(tenant), api.listCountries()]);
  const shared = new Set(
    located.flatMap((row) => countries.filter((country) => country.code === row.country_code).map((country) => country.currency_code)),
  );
  return shared.size === 1 ? [...shared].join("") : "";
}

/** {@link startingCurrency} for the chain and store in context; `""` until it is known, or when it has to be asked. */
export function useStartingCurrency(): Accessor<string> {
  const [currency, setCurrency] = createSignal("");
  createEffect(
    on([tenantId, storeId], ([tenant, store]) => {
      setCurrency("");
      if (tenant) {
        void startingCurrency(tenant, store)
          .catch(() => "") // Unreadable is the same as not known: the form asks.
          // Another chain or store may have been chosen while this one was read.
          .then((read) => tenantId() === tenant && storeId() === store && setCurrency(read));
      }
    }),
  );
  return currency;
}

/** A form's currency: `first`, or the one chosen since; the chain's, which is also the third, while neither says (`""`). */
export function createCurrencyChoice(first = ""): readonly [Accessor<string>, (code: string) => void, Accessor<string>] {
  const [chosen, setChosen] = createSignal(first);
  const chain = useStartingCurrency();
  return [() => chosen() || chain(), (code: string) => setChosen(code), chain];
}
