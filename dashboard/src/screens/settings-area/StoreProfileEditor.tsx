// The store's locale and profile (ADR-0074, Track M4): the store's currency, IANA timezone, and
// business-date cutoff, published as the `locale` config node the edge applies (ADR-0014). Currency
// and timezone offer the platform's known values as suggestions (from the country registry and a
// short list of common zones) but accept any value the server validates, so a fork's market works
// before its country module ships. A live preview shows the store's business date under the chosen
// timezone and cutoff, so the operator sees the effect before publishing. Store-scoped: publishing is
// per-store.
//
// It also carries the till's money (ADR-0105): whether prices are quoted with tax already in them,
// what the total rounds to in cash, and which notes the pay pad offers. Those are country facts, so
// **Fill every field from this country** fills all of them in from the compiled country pack — the affordance the
// whole country-pack idea exists for. Each stays editable afterwards, because a store in an airport
// may round differently from the country it is in.
//
// This form is the Settings area's "Store profile and language" group (step 4.3, ADR-0331
// decision 8): it opens on the store's saved drafts where it has them, and its buttons save the
// locale and the profile as drafts with `publish: false`, for the group's Apply to make live (a
// locale's Apply fills its country's pack settings, `lib/country-pack.ts`). It was the Store
// settings screen until step 4.9; that screen keeps only the event retention card, which is not a
// draft node, and links here.

import { type Accessor, createEffect, createMemo, createSignal, on, Show } from "solid-js";

import { api } from "../../api/client";
import type { Country } from "../../api/schemas";
import type { Json } from "../../api/types";
import { LOCALES, localeName, t } from "../../i18n";
import { formatInstant } from "../../lib/format";
import { RequireContext } from "../../lib/scoped";
import { createAdminResource, failureOf } from "../../lib/resource";
import { usePublishedNodes } from "../../lib/published";
import { useUnsaved } from "../../lib/unsaved";
import { storeId, storeName, tenantId } from "../../state/session";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  NumberField,
  SelectField,
  TextArea,
  TextField,
} from "../../components/ui";
import { FormSection, PublishBar, type PublishState, StickyActions } from "../../components/kit";
import { describePublish } from "../../lib/publish-copy";
import { toast } from "../../components/Toast";
import { apiMessage } from "../../lib/errors";
import { saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft } from "../../api/schemas";
import { CountryDefaultsOffer } from "./CountryDefaultsOffer";
import { countryHint } from "../../lib/cell-country";
import { FRAMEWORK_DEFAULTS, localeCountry, useCountryPack } from "../../lib/country-pack";
import { useCountryFromLink } from "../../lib/country-from-link";
import { minorUnitListRejected, parseMinorUnitList, readMinorUnitList } from "../../lib/minor-unit-list";

/**
 * The store's business date under `timezone` and `cutoffHour`, as `YYYY-MM-DD`, or `null` if the
 * timezone is not one the browser knows. Before the cutoff hour the trading day is still the previous
 * calendar day (ADR-0014), so this mirrors the edge's `derive_business_date` for the preview.
 */
function businessDatePreview(timezone: string, cutoffHour: number): string | null {
  try {
    const now = new Date();
    const parts = new Intl.DateTimeFormat("en-CA", {
      timeZone: timezone,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      hour12: false,
    }).formatToParts(now);
    const field = (type: string) => parts.find((part) => part.type === type)?.value ?? "";
    const year = Number(field("year"));
    const month = Number(field("month"));
    const day = Number(field("day"));
    // Intl renders midnight as "24" in some engines; normalise to 0 so the comparison holds.
    const hour = Number(field("hour")) % 24;
    if (!Number.isFinite(year) || !Number.isFinite(month) || !Number.isFinite(day)) {
      return null;
    }
    const date = new Date(Date.UTC(year, month - 1, day));
    if (hour < cutoffHour) {
      date.setUTCDate(date.getUTCDate() - 1);
    }
    return date.toISOString().slice(0, 10);
  } catch {
    return null;
  }
}

/** One node of the store's effective config tree, or `null` when the tree does not carry it. */
function node(effective: Json | null, key: string): Record<string, Json> | null {
  if (effective === null || typeof effective !== "object" || Array.isArray(effective)) {
    return null;
  }
  const value = (effective as Record<string, Json>)[key];
  if (value === undefined || value === null || typeof value !== "object" || Array.isArray(value)) {
    return null;
  }
  return value as Record<string, Json>;
}

/** A string field of a published node, or `null` — a node written by a fork may hold anything. */
function readString(from: Record<string, Json> | null, key: string): string | null {
  const value = from?.[key];
  return typeof value === "string" ? value : null;
}

/** A finite-number field of a published node, or `null`. */
function readNumber(from: Record<string, Json> | null, key: string): number | null {
  const value = from?.[key];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

/** A boolean field of a published node, or `null`. */
function readBoolean(from: Record<string, Json> | null, key: string): boolean | null {
  const value = from?.[key];
  return typeof value === "boolean" ? value : null;
}

/** A string-array field of a published node as textarea lines; missing or malformed reads as "". */
function readLines(from: Record<string, Json> | null, key: string): string {
  const value = from?.[key];
  if (!Array.isArray(value)) {
    return "";
  }
  return value.filter((entry): entry is string => typeof entry === "string").join("\n");
}

/** A textarea's lines as printed lines, trimmed, with the blanks dropped. */
function printedLines(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
}

/**
 * The countries the picker offers. The reference country (`ZZ`, CLDR's unknown region) is a
 * template for people writing a country pack, not a place a store trades in, so it is offered only
 * on a development build, or when the store already names it.
 */
function choosable(countries: readonly Country[], current: string): readonly Country[] {
  return countries.filter((option) => option.code !== "ZZ" || import.meta.env.DEV || option.code === current);
}

type Text = Accessor<string>;

/** The locale publish body the form holds (ADR-0074, ADR-0105). */
function localeArgs(f: {
  country: Text; currency: Text; timezone: Text; cutoffHour: Accessor<number>; displayLanguage: Text;
  pricesIncludeTax: Accessor<boolean>; roundingValue: Accessor<number | null>; notesText: Text; countNotesText: Text;
}) {
  return {
    country_code: f.country().trim().toUpperCase(),
    currency_code: f.currency().trim().toUpperCase(),
    timezone: f.timezone().trim(),
    cutoff_hour: f.cutoffHour(),
    display_language: f.displayLanguage().trim() || undefined,
    prices_include_tax: f.pricesIncludeTax(),
    cash_rounding_increment: f.roundingValue(),
    cash_denominations: parseMinorUnitList(f.notesText()),
    cash_count_denominations: parseMinorUnitList(f.countNotesText()),
  };
}

/** The store profile publish body the form holds (ADR-0106). */
function profileArgs(f: {
  legalName: Text; tradingName: Text; addressText: Text; registrationNumber: Text; registrationLabel: Text;
  contactText: Text; footerText: Text; country: Text;
}) {
  return {
    legal_name: f.legalName().trim(),
    trading_name: f.tradingName().trim() || undefined,
    address_lines: printedLines(f.addressText()),
    tax_registration_number: f.registrationNumber().trim() || undefined,
    tax_registration_label: f.registrationLabel().trim() || undefined,
    contact_lines: printedLines(f.contactText()),
    footer_lines: printedLines(f.footerText()),
    country_code: f.country().trim() || undefined,
  };
}

/** The Settings area's way in: the store's drafts, and what to do once one is saved. */
export type StoreDraftMode = { readonly drafts: readonly ConfigDraft[]; readonly onSaved: () => void };

/** What the store runs, with its saved drafts' bodies in place of the nodes they would publish. */
function withDrafts(effective: Json | null, drafts: readonly ConfigDraft[] | undefined): Json | null {
  if (drafts === undefined || drafts.length === 0) {
    return effective;
  }
  const base = effective !== null && typeof effective === "object" && !Array.isArray(effective) ? effective : {};
  const held = drafts.filter((draft) => draft.node === "locale" || draft.node === "store_profile");
  return { ...base, ...Object.fromEntries(held.map((draft) => [draft.node, draft.body as Json])) };
}

/**
 * In the Settings area: saves a node's body as the store's draft, and publishes nothing. Takes the
 * form's own error and busy setters, so a refused save reads as a refused publish does.
 */
function draftSaver(
  mode: StoreDraftMode,
  form: {
    setError: (message: string) => void;
    setBusy: (busy: boolean) => void;
    fail: (caught: unknown) => void;
    saved: (node: "locale" | "store_profile") => void;
  },
) {
  return async (node: "locale" | "store_profile", body: object) => {
    form.setError("");
    form.setBusy(true);
    try {
      await saveNodeDraft(tenantId(), storeId(), node, body);
      toast.ok(t("settings.nodes.saved", { store: storeName() }));
      form.saved(node);
      mode.onSaved();
    } catch (caught) {
      form.fail(caught);
    } finally {
      form.setBusy(false);
    }
  };
}

/**
 * In the Store profile group: the settings the pack of the country the store runs gives it and no
 * scope sets, offered as one Fill (`CountryDefaultsOffer`).
 */
function PackOffer(props: { effective: Json | null; countries: readonly Country[] }) {
  const country = () => props.countries.find((row) => row.code === localeCountry(node(props.effective, "locale")));
  return <CountryDefaultsOffer tenant={tenantId()} store={storeId()} country={country()} />;
}

/**
 * How the locale bar describes where its node stands — this screen's words, not the shared ones.
 *
 * "Never published" is the important one, and it is why the shared copy will not do: a locale
 * this store has never published means the 04:00 cutoff and the unticked boxes are the
 * *framework's* defaults, not the store's choice, and that its country comes first, because the
 * country fills the rest. The identity bar below has no such trap and uses the shared
 * wording.
 */
function describeLocale(state: PublishState, at: number | null): string {
  if (state === "never") {
    return t("storeSettings.nothingPublished");
  }
  return at === null
    ? t("storeSettings.runningNow")
    : t("storeSettings.runningNowAt", {
        when: formatInstant(at),
      });
}

/**
 * Whether the form has been changed since it was last seeded or saved (the rule
 * `lib/seeded-form.ts` states for the other node editors). In the Settings area the drafts are a
 * second read that lands when it lands, and is read again after every save: a read landing after
 * someone had typed put the old values back, and Save draft sent them (the console replay saved a
 * typed legal name as ""). So once the form is edited it is theirs until it is saved or the store
 * changes; what was typed for one store is not another's.
 *
 * `mark` goes on the form's root, where every field's input and change event bubbles: a typed
 * field, a picked country, a ticked box. The profile card is drawn only once the read has landed,
 * as the locale card is, so nothing can be typed over values about to arrive.
 */
function createEditedFlag() {
  let edited = false;
  createEffect(on(storeId, () => (edited = false), { defer: true }));
  useUnsaved(() => edited);
  return {
    held: () => edited,
    mark: () => {
      edited = true;
    },
    clear: () => {
      edited = false;
    },
    /** `act`, counted as an edit: what fills the form without an event (a wizard's linked country). */
    marked:
      <A extends unknown[]>(act: (...args: A) => void) =>
      (...args: A) => {
        edited = true;
        act(...args);
      },
  };
}

/** One form field's value and its setter. */
type Sig<T> = readonly [Accessor<T>, (value: T) => void];

function sig<T extends string | number | boolean>(initial: T): Sig<T> {
  const [get, set] = createSignal<T>(initial);
  return [get, (value: T) => set(() => value)];
}

/**
 * The `locale` node's fields as the form holds them (ADR-0074, ADR-0105). The till's money
 * (`roundingText`, `notesText`, `countNotesText`) is kept as typed rather than as parsed numbers,
 * so a half-typed value is not silently reinterpreted; it is parsed once, on save. The notes and
 * coins the till counts a drawer by (ADR-0186): blank publishes no counter.
 */
function createLocaleFields() {
  const f = {
    country: sig<string>(""),
    // Blank until the country is chosen, which fills both from its pack: no country is the default one.
    currency: sig<string>(FRAMEWORK_DEFAULTS.currency),
    timezone: sig<string>(FRAMEWORK_DEFAULTS.timezone),
    cutoffHour: sig<number>(4),
    // The store's display language, which selects a compiled item's per-locale name at the edge
    // (ADR-0074). Blank means each item shows its default name.
    displayLanguage: sig<string>(""),
    pricesIncludeTax: sig<boolean>(false),
    roundingText: sig<string>(""),
    notesText: sig<string>(""),
    countNotesText: sig<string>(""),
  };
  /** The rounding increment as the server wants it: a positive number, or `null` for no rounding. */
  const roundingValue = createMemo(() => {
    const text = f.roundingText[0]().trim();
    if (text === "") {
      return null;
    }
    const value = Number(text);
    return Number.isFinite(value) && value > 0 ? value : null;
  });
  /** Whether what was typed into any till-money field is not what will be published. */
  const tillMoneyRejected = createMemo(
    () =>
      (f.roundingText[0]().trim() !== "" && roundingValue() === null) ||
      minorUnitListRejected(f.notesText[0]()) ||
      minorUnitListRejected(f.countNotesText[0]()),
  );
  /** Back to the framework's own defaults, before every hydration (see `StoreProfileEditor`). */
  const reset = () => {
    f.country[1]("");
    f.currency[1](FRAMEWORK_DEFAULTS.currency);
    f.timezone[1](FRAMEWORK_DEFAULTS.timezone);
    f.cutoffHour[1](4);
    f.displayLanguage[1]("");
    f.pricesIncludeTax[1](false);
    f.roundingText[1]("");
    f.notesText[1]("");
    f.countNotesText[1]("");
  };
  const body = () =>
    localeArgs({
      country: f.country[0], currency: f.currency[0], timezone: f.timezone[0], cutoffHour: f.cutoffHour[0],
      displayLanguage: f.displayLanguage[0], pricesIncludeTax: f.pricesIncludeTax[0], roundingValue,
      notesText: f.notesText[0], countNotesText: f.countNotesText[0],
    });
  return { f, roundingValue, tillMoneyRejected, reset, hydrate: (effective: Json | null, countries: readonly Country[]) => hydrateLocale(f, effective, countries), body };
}

type LocaleFields = ReturnType<typeof createLocaleFields>;

/**
 * Fill the locale fields from what the store is running (V15).
 *
 * Until this existed the screen opened on framework defaults for every store — VND,
 * Asia/Ho_Chi_Minh, cutoff 04:00 — whatever that store had published. Two failures, and the second
 * is the serious one: the operator was told the wrong thing, and then a save of any single field
 * rebuilt the whole node from those defaults (`admin_publish_locale` rebuilds it wholesale), so
 * fixing a typo in the address could move a Tokyo store's currency to VND.
 *
 * Each field is read defensively: a node written by a fork, or by an older build, is a store this
 * console still has to draw. A value of the wrong type leaves what the reset put there.
 */
function hydrateLocale(f: LocaleFields["f"], effective: Json | null, countries: readonly Country[]) {
  const locale = node(effective, "locale");
  const profile = node(effective, "store_profile");
  const currencyCode = readString(locale, "currency_code");
  if (currencyCode !== null) {
    f.currency[1](currencyCode.toUpperCase());
  }
  const zone = readString(locale, "timezone");
  if (zone !== null) {
    f.timezone[1](zone);
  }
  const cutoff = readNumber(locale, "cutoff_hour");
  if (cutoff !== null) {
    f.cutoffHour[1](Math.max(0, Math.min(23, Math.trunc(cutoff))));
  }
  const language = readString(locale, "display_language");
  if (language !== null) {
    f.displayLanguage[1](language);
  }
  const inclusive = readBoolean(locale, "prices_include_tax");
  if (inclusive !== null) {
    f.pricesIncludeTax[1](inclusive);
  }
  // `cash_rounding_increment` is nullable *by design* — `null` means "do not round" — so an
  // explicit null is a published value and leaves the field blank, which is what blank means here.
  if (locale !== null && "cash_rounding_increment" in locale) {
    const increment = readNumber(locale, "cash_rounding_increment");
    f.roundingText[1](increment === null ? "" : String(increment));
  }
  f.notesText[1](readMinorUnitList(locale, "cash_denominations") ?? "");
  // The country is on both nodes and they can disagree — `store_profile` carries the country the
  // paper claims, `locale` the one the store trades under (ADR-0114). The picker edits the locale
  // one; the profile's is the fallback for a store that published a profile before `country_code`
  // was required on the locale publish.
  const countryCode = readString(locale, "country_code") ?? readString(profile, "country_code");
  if (countryCode !== null) {
    f.country[1](countryCode.toUpperCase());
  }
  // A locale published before the counting list existed counts by its country's (ADR-0186).
  const pack = countries.find((known) => known.code === countryCode?.toUpperCase());
  f.countNotesText[1](
    readMinorUnitList(locale, "cash_count_denominations") ?? (locale && pack ? pack.cash_count_denominations.join(", ") : ""),
  );
}

/**
 * Who this store legally is (ADR-0106). Held as raw text, saved as a whole; the multi-line fields
 * are one printed line per input line, which is how an address is actually written.
 */
function createIdentityFields() {
  const f = {
    legalName: sig<string>(""),
    tradingName: sig<string>(""),
    addressText: sig<string>(""),
    registrationNumber: sig<string>(""),
    registrationLabel: sig<string>(""),
    contactText: sig<string>(""),
    footerText: sig<string>(""),
  };
  const hydrate = (effective: Json | null) => {
    const profile = node(effective, "store_profile");
    f.legalName[1](readString(profile, "legal_name") ?? "");
    f.tradingName[1](readString(profile, "trading_name") ?? "");
    f.addressText[1](readLines(profile, "address_lines"));
    f.registrationNumber[1](readString(profile, "tax_registration_number") ?? "");
    f.registrationLabel[1](readString(profile, "tax_registration_label") ?? "");
    f.contactText[1](readLines(profile, "contact_lines"));
    f.footerText[1](readLines(profile, "footer_lines"));
  };
  const body = (country: Accessor<string>) =>
    profileArgs({
      legalName: f.legalName[0], tradingName: f.tradingName[0], addressText: f.addressText[0],
      registrationNumber: f.registrationNumber[0], registrationLabel: f.registrationLabel[0],
      contactText: f.contactText[0], footerText: f.footerText[0], country,
    });
  // Reading nothing resets every field: a field the previous store had would otherwise survive.
  return { f, reset: () => hydrate(null), hydrate, body };
}

type IdentityFields = ReturnType<typeof createIdentityFields>;

type Pack = ReturnType<typeof useCountryPack>;

/** Which country, and the pack it brings (ADR-0114, ADR-0105, pilot U2/M3). */
function WhereSection(props: { locale: LocaleFields; countries: readonly Country[]; pack: Pack; effective: Json | null }) {
  const country = () => props.locale.f.country[0]();
  return (
    <FormSection title={t("storeSettings.sectionWhere")}>
      {/* Which country this store is in (ADR-0114). Required: the publish refuses without it,
          because it is the value a hosted store's region is compared against. Choosing it also
          fills the country pack into the fields nobody has set, and names what it filled and what
          it kept, so an airport store can keep rounding its own way (pilot U2/M3). */}
      <SelectField
        label={t("storeSettings.country")}
        value={country()}
        options={choosable(props.countries, country()).map((option) => ({ value: option.code, label: option.display_name }))}
        onChange={props.pack.choose}
        placeholder={t("storeSettings.countryNone")}
        hint={countryHint(country())}
      />
      {/* One select, then one deliberate button that takes the whole pack of the country chosen
          above, timezone and registration label included. A second "Start from a country" select
          read as a duplicate and the pilot never found it. */}
      <div class="grid gap-1">
        <div>
          <Button variant="secondary" disabled={country().trim() === ""} onClick={() => props.pack.applyAll(country())}>
            {t("storeSettings.fromCountry")}
          </Button>
        </div>
        <p class="text-sm text-ink-muted">{t("storeSettings.fromCountryHint")}</p>
      </div>
      <PackOffer effective={props.effective} countries={props.countries} />
    </FormSection>
  );
}

/** Currency, timezone, cutoff and display language. */
function ClockSection(props: { locale: LocaleFields; countries: readonly Country[] }) {
  const f = props.locale.f;
  // The currencies the platform's country modules declare, deduped, as datalist suggestions.
  const currencyOptions = createMemo(() => [...new Set(props.countries.map((row) => row.currency_code))].sort());
  // The packs' own civil times. Any zone the browser knows may be typed; the cloud checks it.
  const timezones = createMemo(() => [...new Set(props.countries.flatMap((row) => row.timezone ?? []))].sort());
  return (
    <FormSection title={t("storeSettings.sectionClock")}>
      {/* Upper-cased on the way in, not by CSS: `class="uppercase"` changed what an operator saw and
          not what was sent, so a typed `vnd` looked right and published lower-case. */}
      <TextField
        label={t("storeSettings.currency")}
        value={f.currency[0]()}
        onInput={(value) => f.currency[1](value.toUpperCase())}
        suggestions={currencyOptions().map((code) => ({ value: code }))}
      />
      <TextField
        label={t("storeSettings.timezone")}
        value={f.timezone[0]()}
        onInput={f.timezone[1]}
        suggestions={timezones().map((zone) => ({ value: zone }))}
      />
      <NumberField
        label={t("storeSettings.cutoff")}
        value={f.cutoffHour[0]()}
        // Clamped here as well as advertised on the control: `min`/`max` bound the spinner and not
        // what can be typed, and an hour of 47 is a business date nobody can read.
        onChange={(hour) => f.cutoffHour[1](Math.max(0, Math.min(23, hour ?? 0)))}
        min={0}
        max={23}
        hint={t("storeSettings.cutoffHint")}
      />
      <TextField
        label={t("storeSettings.language")}
        value={f.displayLanguage[0]()}
        onInput={f.displayLanguage[1]}
        suggestions={LOCALES.map((code) => ({ value: code, label: localeName(code) }))}
        hint={t("storeSettings.languageHint")}
      />
    </FormSection>
  );
}

/** The till's money (ADR-0105, ADR-0186). */
function MoneySection(props: { locale: LocaleFields }) {
  const f = props.locale.f;
  return (
    <FormSection title={t("storeSettings.sectionMoney")}>
      <CheckboxField
        label={t("storeSettings.pricesIncludeTaxLabel")}
        checked={f.pricesIncludeTax[0]()}
        onChange={f.pricesIncludeTax[1]}
        hint={t("storeSettings.pricesIncludeTaxHint")}
      />
      <TextField label={t("storeSettings.cashRounding")} value={f.roundingText[0]()} onInput={f.roundingText[1]} hint={t("storeSettings.cashRoundingHint")} />
      <TextField label={t("storeSettings.cashNotes")} value={f.notesText[0]()} onInput={f.notesText[1]} hint={t("storeSettings.cashNotesHint")} />
      <TextField
        label={t("storeSettings.cashCountNotes")}
        value={f.countNotesText[0]()}
        onInput={f.countNotesText[1]}
        hint={t("storeSettings.cashCountNotesHint")}
      />
      <Show when={props.locale.tillMoneyRejected()}>
        <Banner tone="danger" message={t("storeSettings.tillMoneyRejected")} />
      </Show>
    </FormSection>
  );
}

/** The locale card's form, once the store's read has landed, and its save bar. */
function LocaleForm(props: {
  locale: LocaleFields;
  countries: readonly Country[];
  pack: Pack;
  effective: Json | null;
  busy: boolean;
  publishedAtMs: number | null;
  onSave: () => void;
}) {
  const f = props.locale.f;
  const preview = createMemo(() => businessDatePreview(f.timezone[0](), f.cutoffHour[0]()));
  return (
    <div class="grid max-w-xl gap-4">
      <WhereSection locale={props.locale} countries={props.countries} pack={props.pack} effective={props.effective} />
      <ClockSection locale={props.locale} countries={props.countries} />
      <MoneySection locale={props.locale} />
      <Show when={f.timezone[0]().trim()}>
        <div class="rounded-token border border-line bg-surface-raised p-3 text-sm">
          <span class="text-ink-muted">{t("storeSettings.businessDate")}</span>{" "}
          <Show when={preview()} fallback={<span class="text-danger">{t("storeSettings.badTimezone")}</span>}>
            {(date) => <span class="font-medium text-ink">{date()}</span>}
          </Show>
        </div>
      </Show>
      {/* Whose values these are, and whether the store is running them. A form that silently shows
          defaults for a store running something else is worse than an empty one. */}
      <StickyActions>
        <PublishBar
          label={t("storeSettings.locale")}
          publishedAtMs={props.publishedAtMs}
          describe={describeLocale}
          publishLabel={t("settings.nodes.saveDraft")}
          busy={props.busy}
          disabled={f.country[0]().trim() === ""}
          disabledReason={t("storeSettings.countryRequired")}
          onPublish={props.onSave}
        />
      </StickyActions>
    </div>
  );
}

/** The legal identity on receipts (ADR-0106), drawn once the store's read has landed. */
function IdentityCard(props: { identity: IdentityFields; ready: boolean; busy: boolean; publishedAtMs: number | null; onSave: () => void }) {
  const f = props.identity.f;
  return (
    <Card title={t("storeSettings.identity")}>
      <p class="mb-4 max-w-2xl text-sm text-ink-muted">{t("storeSettings.identityHint")}</p>
      {/* Behind the read, as the locale card is: a name typed before what the store runs has landed
          would be overwritten by it, and saved as an empty profile if it had not. */}
      <Show when={props.ready}>
        <div class="grid max-w-xl gap-4">
          <FormSection title={t("storeSettings.sectionEntity")}>
            <TextField label={t("storeSettings.legalName")} value={f.legalName[0]()} onInput={f.legalName[1]} />
            <TextField
              label={t("storeSettings.tradingName")}
              value={f.tradingName[0]()}
              onInput={f.tradingName[1]}
              hint={t("storeSettings.tradingNameHint")}
            />
            <TextArea
              label={t("storeSettings.address")}
              value={f.addressText[0]()}
              onInput={f.addressText[1]}
              rows={3}
              hint={t("storeSettings.linesHint")}
            />
            <TextField label={t("storeSettings.registrationLabel")} value={f.registrationLabel[0]()} onInput={f.registrationLabel[1]} />
            <TextField
              label={t("storeSettings.registrationNumber")}
              value={f.registrationNumber[0]()}
              onInput={f.registrationNumber[1]}
              hint={t("storeSettings.registrationHint")}
            />
          </FormSection>
          <FormSection title={t("storeSettings.sectionReceipt")}>
            <TextArea label={t("storeSettings.contact")} value={f.contactText[0]()} onInput={f.contactText[1]} rows={2} />
            <TextArea label={t("storeSettings.footer")} value={f.footerText[0]()} onInput={f.footerText[1]} rows={2} />
          </FormSection>
          <StickyActions>
            <PublishBar
              label={t("storeSettings.identity")}
              publishedAtMs={props.publishedAtMs}
              describe={describePublish}
              publishLabel={t("settings.nodes.saveDraft")}
              busy={props.busy}
              onPublish={props.onSave}
            />
          </StickyActions>
        </div>
      </Show>
    </Card>
  );
}

export function StoreProfileEditor(props: StoreDraftMode) {
  const locale = createLocaleFields();
  const identity = createIdentityFields();
  // A write's refusal. The read's own refusal lives in the resource below; the two are kept apart
  // because a form that could not be read and a save that was refused want different words.
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  /**
   * The two reads this form opens on: the country registry for the pickers and the effective tree
   * for the values. One resource, because the form is primed from the tree and labelled from the
   * registry — a half-arrived read would show a country code where a country name belongs.
   */
  const read = createAdminResource(
    async (tenant, store) => {
      if (!store) {
        return null;
      }
      const [countries, effective] = await Promise.all([api.listCountries(), api.effectiveConfig(tenant, store)]);
      return { countries, effective };
    },
    { scope: "tenant" },
  );
  // When each of the two nodes was last published: the node's own date, not the tree's, which moves
  // whenever any node is published.
  const published = usePublishedNodes();
  const fail = (caught: unknown) => {
    const message = apiMessage(caught);
    setError(message);
    toast.error(message);
  };
  const countries = () => read.value()?.countries ?? [];
  /**
   * Prime the form from what the store is running each time a read lands, until someone edits it
   * (`createEditedFlag`). Each card has its own flag, so saving one keeps what is typed in the other.
   * The reset makes switching stores safe: without it a field the *previous*
   * store published and this one does not would survive the switch, and would be saved.
   */
  const edited = { locale: createEditedFlag(), store_profile: createEditedFlag() };
  createEffect(() => {
    const value = read.value();
    const drafts = props.drafts;
    if (value === null) {
      return;
    }
    const effective = withDrafts(value.effective, drafts);
    if (!edited.locale.held()) {
      locale.reset();
      locale.hydrate(effective, value.countries);
    }
    if (!edited.store_profile.held()) {
      identity.reset();
      identity.hydrate(effective);
    }
  });
  // A country's pack fills fields of both cards, from a press that raises no input event.
  const filling = <A extends unknown[]>(act: (...args: A) => void) => edited.locale.marked(edited.store_profile.marked(act));
  // Choosing the store's country fills its pack into the fields nobody has set, and says what it
  // filled and kept (pilot U2/M3); "Fill every field from this country" takes the whole pack.
  const f = locale.f;
  const countryPack = useCountryPack({
    fields: {
      currency: f.currency, displayLanguage: f.displayLanguage, pricesIncludeTax: f.pricesIncludeTax,
      rounding: f.roundingText, notes: f.notesText, countNotes: f.countNotesText, timezone: f.timezone,
      registrationLabel: identity.f.registrationLabel,
    },
    countries,
    publishedLocale: () => node(read.value()?.effective ?? null, "locale"),
    country: f.country[0],
    setCountry: f.country[1],
  });
  const pack = { ...countryPack, choose: filling(countryPack.choose), applyAll: filling(countryPack.applyAll) };
  useCountryFromLink(() => read.value() !== null, f.country[0], countries, pack.choose);
  const send = draftSaver(props, { setError, setBusy, fail, saved: (node) => edited[node].clear() });

  return (
    <RequireContext need="store">
      <div onInput={edited.locale.mark} onChange={edited.locale.mark}>
        <Card title={t("storeSettings.locale")}>
          {/* Two banners: the read could not be made, or the save was refused. One message for both
              leaves an operator guessing whether to press the button again. */}
          <Show when={failureOf(read)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={read.value() !== null}>
            <LocaleForm
              locale={locale}
              countries={countries()}
              pack={pack}
              effective={read.value()?.effective ?? null}
              busy={busy()}
              publishedAtMs={published.publishedAtMs("locale")}
              onSave={() => void send("locale", locale.body())}
            />
          </Show>
        </Card>
      </div>
      <div onInput={edited.store_profile.mark} onChange={edited.store_profile.mark}>
        <IdentityCard
          identity={identity}
          ready={read.value() !== null}
          busy={busy()}
          publishedAtMs={published.publishedAtMs("store_profile")}
          onSave={() => void send("store_profile", identity.body(f.country[0]))}
        />
      </div>
    </RequireContext>
  );
}
