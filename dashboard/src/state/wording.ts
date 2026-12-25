// The chain's corrections to the console's words, read whenever the chain in context changes
// (ADR-0273 decision 2): `wording.console` and `wording.reviewed_languages`, both written at the
// chain only. A read that fails leaves the shipped catalogue showing, which is never wrong, only
// uncorrected. Each correction is checked against the English catalogue, fetched only when the chain
// has corrections to check, so it stays out of the entry chunk (step 4.6).

import { createEffect, on } from "solid-js";

import { api } from "../api/client";
import type { Json } from "../api/types";
import { applyWording } from "../i18n";
import { REVIEWED, SETTING, soundTexts, textsOf } from "../lib/wording";
import { tenantId } from "./session";

/** Reads `tenant`'s console wording and lays it over the catalogue; none for no chain. */
export async function loadChainWording(tenant: string): Promise<void> {
  if (tenant === "") {
    applyWording({}, []);
    return;
  }
  try {
    const values = await api.listSettingValues(tenant);
    const atChain = (key: string): Json | undefined =>
      values.find((value) => value.setting_key === key && value.scope === "SETTING_SCOPE_TENANT")
        ?.value as Json | undefined;
    const reviewed = atChain(REVIEWED);
    const texts = atChain(SETTING.console);
    const english = Object.keys(textsOf(texts)).length === 0 ? {} : (await import("virtual:catalogue/en")).default;
    applyWording(
      soundTexts(texts, english),
      Array.isArray(reviewed) ? reviewed.filter((tag): tag is string => typeof tag === "string") : [],
    );
  } catch {
    applyWording({}, []);
  }
}

/** Keeps the console's words in step with the chain in context. */
export function useChainWording(): void {
  createEffect(on(tenantId, (tenant) => void loadChainWording(tenant ?? "")));
}
