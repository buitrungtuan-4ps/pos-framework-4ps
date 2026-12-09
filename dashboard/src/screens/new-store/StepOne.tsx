// The wizard's first step (UX Phase 4, ux-global #2): the country first, then what its pack sets up,
// then the store's name, its brand and a template. A store's country decides everything a partner
// in a new market needs to see, so it is asked before the name rather than after it.
//
// The templates offered follow the country too: the "Pizza 4P's VN" preset is data naming its
// country (ADR-0269 decision 3) and shows only for that country, where a copy of another store is
// offered for any.

import { createEffect } from "solid-js";

import type { Brand, Country, Store } from "../../api/schemas";
import { Button, Card, SelectField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { countryName } from "../../lib/setting-source";
import { VN_PRESET } from "../../lib/store-template";
import { CountryFacts } from "./CountryFacts";

/** The choice that means the "Pizza 4P's VN" preset rather than a store to copy from. */
export const PRESET_VN = "preset:vn";

/** The wizard's starting setup: nothing, a preset for the chosen country, or another store to copy. */
function TemplateField(props: { value: string; onChange: (choice: string) => void; stores: readonly Store[]; country: string }) {
  const presets = () =>
    props.country === VN_PRESET.country ? [{ value: PRESET_VN, label: t("wizard.presetVn") }] : [];
  return (
    // ADR-0262 decision 6: a preset or another store fills the new store's authoring; nothing is
    // applied until HQ applies it from the pending-changes bar.
    <SelectField
      label={t("wizard.copyFrom")}
      value={props.value}
      options={[
        ...presets(),
        ...props.stores.map((row) => ({ value: row.store_id, label: t("wizard.copyStore", { name: row.name }) })),
      ]}
      onChange={props.onChange}
      placeholder={t("wizard.copyNone")}
      hint={t("wizard.copyHint")}
    />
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
  readonly busy: boolean;
  readonly onCreate: () => void;
}

/** Step 1: country, its pack, name, brand and template, then Create. */
export function StepOne(props: StepOneProps) {
  // A preset chosen for one country is let go when the country changes to one it is not for.
  createEffect(() => {
    if (props.template === PRESET_VN && props.country !== VN_PRESET.country) {
      props.onTemplate("");
    }
  });
  const chosen = () => props.countries.find((row) => row.code === props.country);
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
        <TemplateField value={props.template} onChange={props.onTemplate} stores={props.stores} country={props.country} />
        <div>
          <Button data-step="createStore" disabled={props.busy} onClick={() => props.onCreate()}>
            {t("wizard.create")}
          </Button>
        </div>
      </div>
    </Card>
  );
}
