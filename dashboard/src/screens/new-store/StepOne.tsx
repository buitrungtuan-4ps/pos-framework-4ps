// The wizard's first step (UX Phase 4, ux-global #2): the country first, then what its pack sets up,
// then the store's name, its brand and a template. A store's country decides everything a partner
// in a new market needs to see, so it is asked before the name rather than after it.
//
// The templates offered follow the country too: its pack's starter (ADR-0375) shows where the pack
// states one, and a copy of another store is offered for any.

import { createEffect, type JSXElement, Show } from "solid-js";

import type { Brand, Country, Store } from "../../api/schemas";
import { PlaceField } from "../../components/PlaceField";
import { Card, SelectField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { countryName } from "../../lib/setting-source";
import { hasStarter } from "../../lib/store-template";
import { CountryFacts } from "./CountryFacts";

/** The choice that means the chosen country's starter rather than a store to copy from. */
export const STARTER = "starter";

/** The wizard's starting setup: nothing, the chosen country's starter, or another store to copy. */
function TemplateField(props: { value: string; onChange: (choice: string) => void; stores: readonly Store[]; country: Country | undefined }) {
  const starters = () =>
    props.country && hasStarter(props.country.starter)
      ? [{ value: STARTER, label: t("wizard.starter", { country: countryName(props.country.code) }) }]
      : [];
  return (
    // ADR-0262 decision 6: a starter or another store fills the new store's authoring; nothing is
    // applied until HQ applies it from the pending-changes bar.
    <>
      <PlaceField
        label={t("wizard.copyFrom")}
        value={props.value}
        options={[
          ...starters(),
          ...props.stores.map((row) => ({ value: row.store_id, label: t("wizard.copyStore", { name: row.name }) })),
        ]}
        onChange={props.onChange}
        optional
        placeholder={t("wizard.copyNone")}
        hint={t("wizard.copyHint")}
      />
      <Show when={props.value === STARTER}>
        <div class="flex flex-col gap-1 text-sm text-ink-muted" data-testid="starter-notes">
          <p>{t("wizard.starterConfirm")}</p>
          {/* A rate the law grants for a time is never in a starter (ADR-0375 decision 3). */}
          <Show when={props.country?.starter.has_dated_rate}>
            <p>{t("wizard.starterDatedRate")}</p>
          </Show>
        </div>
      </Show>
    </>
  );
}

export interface StepOneProps {
  readonly countries: readonly Country[];
  readonly country: string;
  readonly onCountry: (code: string) => void;
  readonly name: string;
  readonly onName: (name: string) => void;
  readonly brands: readonly Brand[];
  readonly brandId: string;
  readonly onBrand: (brandId: string) => void;
  readonly stores: readonly Store[];
  readonly template: string;
  readonly onTemplate: (choice: string) => void;
  /** The Create button, which stays with the wizard that creates the store. */
  readonly children: JSXElement;
}

/** Step 1: country, its pack, name, brand and template, then Create. */
export function StepOne(props: StepOneProps) {
  const chosen = () => props.countries.find((row) => row.code === props.country);
  // A starter is let go when the country changes to one that has none.
  createEffect(() => {
    if (props.template === STARTER && !hasStarter(chosen()?.starter)) {
      props.onTemplate("");
    }
  });
  return (
    <Card title={t("wizard.step1")}>
      <div class="flex flex-col gap-4">
        <p class="text-sm text-ink-muted">{t("wizard.step1Hint")}</p>
        <SelectField
          label={t("wizard.country")}
          value={props.country}
          options={props.countries.map((row) => ({ value: row.code, label: countryName(row.code) }))}
          onChange={props.onCountry}
          placeholder={t("wizard.countryChoose")}
          hint={t("wizard.countryHint")}
        />
        <CountryFacts country={chosen()} />
        <TextField
          label={t("stores.name")}
          value={props.name}
          onInput={props.onName}
          placeholder={t("stores.namePlaceholder")}
        />
        <SelectField
          label={t("stores.brand")}
          value={props.brandId}
          options={props.brands.map((brand) => ({ value: brand.brand_id, label: brand.name }))}
          onChange={props.onBrand}
          placeholder={t("stores.noBrand")}
        />
        <TemplateField value={props.template} onChange={props.onTemplate} stores={props.stores} country={chosen()} />
        <div>{props.children}</div>
      </div>
    </Card>
  );
}
