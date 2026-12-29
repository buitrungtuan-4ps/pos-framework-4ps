// Choosing a store's country fills in what its country pack knows (ADR-0105, pilot U2/M3).
//
// Store settings had two selects: **Country**, which records a fact and touched nothing else, and
// **Start from a country**, which overwrote six fields from the pack. The pilot chose Vietnam in
// the first and never saw the second, so a Vietnamese store was published with no 1,000 ₫ cash
// rounding and no quick-cash notes, although the Vietnam pack carries both.
//
// So choosing the country now fills the pack's values too, but only into fields nobody has set,
// because an airport store that rounds its own way must not lose that to a select. A field counts
// as set when it holds something and that something is not merely the framework's default on a
// store that has never published its locale. Whatever is filled and whatever is kept is named, so
// nothing changes silently. "Fill every field from this country", a button beside the one Country
// select, stays the deliberate way to take all of it.
//
// A pack also gives a new store some *settings* in its own units (ADR-0183): Vietnam's 20,000 ₫
// over/short past which a drawer close asks a reason. Those are written once the locale naming a
// new country is published, by the same rule — a setting no scope sets is filled at the store's
// own scope, one somebody set is kept, and the console says which. That happens however the locale
// is applied (`applyLocale`): from this form, from a draft's Apply, or from the pending-changes bar.
// The pack's settings are saved without publishing and the store is then published once. A store
// whose pack settings are still unset, after a refused fill or one never made, is offered them
// again in its Store profile group (`CountryDefaultsOffer`), counted from what it runs.

import { api, ApiError } from "../api/client";
import type { Country, EffectiveSetting, SettingPublishReport } from "../api/schemas";
import { saveSetting } from "../api/settings-save";
import type { Json, SettingScope } from "../api/types";
import { toast } from "../components/Toast";
import { type MessageKey, t, tFromServer } from "../i18n";
import { apiMessage } from "./errors";

/** The store-settings fields a country pack has a value for, as the form holds them. */
export interface PackFields {
  readonly currency: string;
  readonly displayLanguage: string;
  readonly pricesIncludeTax: boolean;
  /** The cash rounding increment as typed, in minor units; blank means "do not round". */
  readonly rounding: string;
  /** The quick-cash notes as typed, comma-separated minor units. */
  readonly notes: string;
  /** The notes and coins a drawer is counted by (ADR-0186), comma-separated minor units. */
  readonly countNotes: string;
  /** The store's IANA timezone, which fixes its business date. */
  readonly timezone: string;
  readonly registrationLabel: string;
}

export type PackField = keyof PackFields;

/**
 * What the form shows for a store with no locale published. The currency and the time zone are
 * blank: they are the country's, and starting them at one country's made a store in Tokyo look
 * like one in Vietnam until its country was chosen.
 */
export const FRAMEWORK_DEFAULTS: PackFields = {
  currency: "",
  displayLanguage: "",
  pricesIncludeTax: false,
  rounding: "",
  notes: "",
  countNotes: "",
  timezone: "",
  registrationLabel: "",
};

/** Each field's label on the form, so a message can name what changed in the reader's words. */
export const PACK_FIELD_LABEL: Readonly<Record<PackField, MessageKey>> = {
  currency: "storeSettings.currency",
  displayLanguage: "storeSettings.language",
  pricesIncludeTax: "storeSettings.pricesIncludeTax",
  rounding: "storeSettings.cashRounding",
  notes: "storeSettings.cashNotes",
  countNotes: "storeSettings.cashCountNotes",
  timezone: "storeSettings.timezone",
  registrationLabel: "storeSettings.registrationLabel",
};

/**
 * The fields where an empty pack value means "this pack has no suggestion", not "set it blank".
 * A blank rounding is an answer (do not round); a blank timezone or label is the absence of one.
 */
const SUGGESTION_ONLY: readonly PackField[] = ["timezone", "registrationLabel"];

/**
 * A country's pack in the form's shape. The tax-registration caption and the timezone are the
 * pack's own suggestions (ADR-0269), overwritable; a pack that names none leaves the field as it
 * is rather than guessing at a legal caption or a civil time.
 */
export function packOfCountry(country: Country): PackFields {
  return packFields(country, country.tax_registration_label ?? "", country.timezone ?? "");
}

/**
 * A country pack's values in the form's shape. `registrationLabel` is the paper's and `timezone`
 * the country's civil time, both per country.
 */
export function packFields(country: Country, registrationLabel: string, timezone = ""): PackFields {
  return {
    currency: country.currency_code,
    displayLanguage: country.default_language,
    pricesIncludeTax: country.prices_include_tax,
    rounding: country.cash_rounding_increment === null ? "" : String(country.cash_rounding_increment),
    notes: country.cash_denominations.join(", "),
    countNotes: country.cash_count_denominations.join(", "),
    timezone,
    registrationLabel,
  };
}

/** What choosing a country does to the form: the new values, and which fields it filled or kept. */
export interface PackFill {
  readonly next: PackFields;
  /** Fields that took the pack's value, and now differ from before. */
  readonly filled: readonly PackField[];
  /** Fields someone had set to something other than the pack's value, left as they were. */
  readonly kept: readonly PackField[];
}

/**
 * Fills `pack` into the fields of `current` nobody has set.
 *
 * `localePublished` is whether the store has a published locale. Without one, a field still at
 * the framework default was not chosen by anybody, so the pack replaces it; with one, only a blank
 * field is open, because a published value is the store's answer even when it equals the default.
 *
 * `previous` is the pack of the country the form named before, if any. A field that still holds
 * that pack's value came from the pack, not from a person, so moving a store from Vietnam to Japan
 * replaces Vietnam's timezone and "MST" rather than keeping them as if somebody had typed them.
 */
export function fillFromPack(
  current: PackFields,
  pack: PackFields,
  localePublished: boolean,
  previous?: PackFields,
): PackFill {
  const next: Record<PackField, string | boolean> = { ...current };
  const filled: PackField[] = [];
  const kept: PackField[] = [];
  for (const field of Object.keys(PACK_FIELD_LABEL) as PackField[]) {
    const value = current[field];
    if (value === pack[field] || (SUGGESTION_ONLY.includes(field) && pack[field] === "")) {
      continue;
    }
    const blank = typeof value === "string" && value.trim() === "";
    const fromPreviousPack = previous !== undefined && value === previous[field];
    if (blank || fromPreviousPack || (!localePublished && value === FRAMEWORK_DEFAULTS[field])) {
      next[field] = pack[field];
      filled.push(field);
    } else {
      kept.push(field);
    }
  }
  return { next: next as unknown as PackFields, filled, kept };
}

/**
 * What to tell the operator about a fill: the fields it filled, then the ones it kept. Nothing when
 * the pack changed nothing and found nothing to disagree with.
 */
export function packFillMessages(country: string, fill: PackFill): string[] {
  const names = (fields: readonly PackField[]) =>
    fields.map((field) => t(PACK_FIELD_LABEL[field])).join(", ");
  const messages: string[] = [];
  if (fill.filled.length > 0) {
    messages.push(t("storeSettings.countryFilled", { country, fields: names(fill.filled) }));
  }
  if (fill.kept.length > 0) {
    messages.push(t("storeSettings.countryKept", { country, fields: names(fill.kept) }));
  }
  return messages;
}

/** A setting a country pack gives a new store (ADR-0183), as `GET /admin/countries` lists it. */
export type SettingDefault = Country["setting_defaults"][number];

/** Which of a pack's settings to write, and which the store already has set to something else. */
export interface SettingsFill {
  readonly filled: readonly SettingDefault[];
  readonly kept: readonly SettingDefault[];
}

/**
 * A pack's settings against what the store runs. A setting no scope sets — the store runs the
 * register's default — is filled; one the tenant, a brand, a group or the store sets to another
 * value is kept, because a tenant-wide 50,000 is somebody's answer just as a typed field is.
 */
export function fillSettings(
  defaults: readonly SettingDefault[],
  effective: readonly EffectiveSetting[],
): SettingsFill {
  const filled: SettingDefault[] = [];
  const kept: SettingDefault[] = [];
  for (const seeded of defaults) {
    const running = effective.find((setting) => setting.setting_key === seeded.setting_key);
    if (running?.scope === undefined) {
      filled.push(seeded);
    } else if (running.value !== seeded.value) {
      kept.push(seeded);
    }
  }
  return { filled, kept };
}

/** A setting's title as Shared settings shows it, or its key when this console has none. */
export const settingName = (seeded: SettingDefault) =>
  tFromServer(`settings.item.${seeded.setting_key}.title`, seeded.setting_key);

/** The calls a pack fill makes, handed in so the rules are tested without a cloud. */
export type PackFillApi = {
  readonly listCountries: () => Promise<Country[]>;
  readonly effectiveConfig: (tenant: string, store: string) => Promise<Json | null>;
  readonly effectiveSettings: (tenant: string, store: string) => Promise<EffectiveSetting[]>;
  readonly saveSetting: (
    tenant: string, key: string, scope: SettingScope, scopeId: string, value: Json,
    noticeConfirmed?: true, packCountryCode?: string,
  ) => Promise<SettingPublishReport>;
  readonly publishSettings: (tenant: string, store: string) => Promise<SettingPublishReport>;
};

/** The client's calls for a fill. */
export const PACK_CALLS: PackFillApi = { ...api, saveSetting };

/** The country a locale body names, upper-cased, or `null` when it names none. */
export function localeCountry(body: unknown): string | null {
  const code = body !== null && typeof body === "object" ? (body as Record<string, unknown>)["country_code"] : undefined;
  return typeof code === "string" && code.trim() !== "" ? code.trim().toUpperCase() : null;
}

/**
 * Writes `country`'s settings into `store` by {@link fillSettings}: each saved at the store's own
 * scope with `publish: false`, then the store published once, so N settings cost one publish rather
 * than N. A refused save does not stop the others: what was saved is published, then the refusal is
 * thrown, and the unset rest stays offered (`CountryDefaultsOffer`).
 */
export async function fillPackSettings(
  calls: PackFillApi,
  tenant: string,
  store: string,
  country: Country,
): Promise<SettingsFill> {
  const fill = fillSettings(country.setting_defaults, await calls.effectiveSettings(tenant, store));
  let refused: unknown = null;
  let saved = 0;
  for (const seeded of fill.filled) {
    try {
      await calls.saveSetting(tenant, seeded.setting_key, "SETTING_SCOPE_STORE", store, seeded.value, undefined, country.code);
      saved += 1;
    } catch (caught) {
      refused ??= caught;
    }
  }
  if (saved > 0) {
    const report = await calls.publishSettings(tenant, store);
    if (report.stores.some((row) => row.outcome === "SETTING_PUBLISH_FAILED")) {
      throw new ApiError(200, t("pending.settingsFailed"), null, [], true);
    }
  }
  if (refused !== null) {
    throw refused;
  }
  return fill;
}

/** What a locale apply did to its country's pack settings: filled and kept, or why it could not. */
export type PackOutcome =
  | { readonly country: Country; readonly fill: SettingsFill }
  | { readonly country: Country; readonly failure: unknown };

/**
 * Applies a locale through `publish`, then fills the pack settings of the country `body` names
 * (ADR-0183) when the store ran another country, or none, before. Every locale apply goes through
 * here: Store settings, a draft's Apply in the Settings area, and the pending-changes bar, from a
 * draft or from a body held in memory. A refused publish throws; a refused fill does not, because
 * the locale is live: it is answered as the outcome, and `null` means there was nothing to fill.
 */
export async function applyLocale(
  calls: PackFillApi,
  tenant: string,
  store: string,
  body: unknown,
  publish: () => Promise<unknown>,
): Promise<PackOutcome | null> {
  const code = localeCountry(body);
  const country = code === null ? undefined : (await calls.listCountries().catch(() => [])).find((row) => row.code === code);
  if (country === undefined || country.setting_defaults.length === 0) {
    await publish();
    return null;
  }
  const running = await calls.effectiveConfig(tenant, store).catch(() => null);
  const locale = running !== null && typeof running === "object" && !Array.isArray(running) ? running["locale"] : null;
  const before = localeCountry(locale);
  await publish();
  if (before === code) {
    return null;
  }
  try {
    return { country, fill: await fillPackSettings(calls, tenant, store, country) };
  } catch (failure) {
    return { country, failure };
  }
}

/** Says what a fill did at one store, or why it could not. */
export function toastPackOutcome(outcome: PackOutcome | null): void {
  if (outcome === null) {
    return;
  }
  const name = outcome.country.display_name;
  if ("failure" in outcome) {
    toast.error(t("storeSettings.countrySettingsFailed", { country: name, reason: apiMessage(outcome.failure) }));
    return;
  }
  const names = (seeds: readonly SettingDefault[], withValue: boolean) =>
    seeds
      .map((seeded) => (withValue ? `${settingName(seeded)} = ${String(seeded.value)}` : settingName(seeded)))
      .join(", ");
  if (outcome.fill.filled.length > 0) {
    toast.ok(t("storeSettings.countrySettingsFilled", { country: name, settings: names(outcome.fill.filled, true) }));
  }
  if (outcome.fill.kept.length > 0) {
    toast.ok(t("storeSettings.countrySettingsKept", { country: name, settings: names(outcome.fill.kept, false) }));
  }
}

/** One form field's signal pair. */
type FieldSignal<T> = readonly [() => T, (value: T) => void];

/** The form's signals for every field a pack fills. */
export type PackSignals = { readonly [K in PackField]: FieldSignal<PackFields[K]> };

/**
 * The two ways a country pack reaches the store-settings form.
 *
 * `choose` is the Country select: it records the country and fills the pack into the fields nobody
 * has set ([`fillFromPack`]), saying what it filled and kept. `applyAll` is "Fill every field from this country":
 * the whole pack over what the form holds, except a registration label someone typed.
 * The pack's *settings* follow the publish instead, by [`applyLocale`], whichever way the locale
 * is applied.
 */
export function useCountryPack(options: {
  readonly fields: PackSignals;
  readonly countries: () => readonly Country[];
  /** The store's published locale node as the screen read it, or `null` when it has none. */
  readonly publishedLocale: () => Readonly<Record<string, Json>> | null;
  /** The country the form names now, before a choice changes it. */
  readonly country: () => string;
  readonly setCountry: (code: string) => void;
}) {
  const { fields } = options;
  const read = (): PackFields => ({
    currency: fields.currency[0](),
    displayLanguage: fields.displayLanguage[0](),
    pricesIncludeTax: fields.pricesIncludeTax[0](),
    rounding: fields.rounding[0](),
    notes: fields.notes[0](),
    countNotes: fields.countNotes[0](),
    timezone: fields.timezone[0](),
    registrationLabel: fields.registrationLabel[0](),
  });
  const write = (values: PackFields) => {
    fields.currency[1](values.currency);
    fields.displayLanguage[1](values.displayLanguage);
    fields.pricesIncludeTax[1](values.pricesIncludeTax);
    fields.rounding[1](values.rounding);
    fields.notes[1](values.notes);
    fields.countNotes[1](values.countNotes);
    fields.timezone[1](values.timezone);
    fields.registrationLabel[1](values.registrationLabel);
  };
  // The label the paper uses is the country's, and the operator can overwrite it — a closed set
  // here would make the fourth country a code change (ADR-0106).
  const packOf = (code: string) => {
    const country = options.countries().find((candidate) => candidate.code === code);
    return country && { country, pack: packOfCountry(country) };
  };

  const choose = (code: string) => {
    const previous = packOf(options.country())?.pack;
    options.setCountry(code);
    const found = packOf(code);
    if (found) {
      const fill = fillFromPack(read(), found.pack, options.publishedLocale() !== null, previous);
      write(fill.next);
      packFillMessages(found.country.display_name, fill).forEach((message) => toast.ok(message));
    }
  };

  const applyAll = (code: string) => {
    const found = packOf(code);
    if (!found) {
      return;
    }
    // A label somebody typed survives; one that is merely another country's suggestion ("MST" on a
    // store moving to Japan) does not. A pack with no timezone suggestion leaves the field alone.
    const current = read();
    const label = current.registrationLabel.trim();
    const typed =
      label !== "" && !options.countries().some((country) => country.tax_registration_label === label);
    write({
      ...found.pack,
      timezone: found.pack.timezone || current.timezone,
      registrationLabel: typed || found.pack.registrationLabel === "" ? label : found.pack.registrationLabel,
    });
    options.setCountry(found.country.code);
    toast.ok(t("storeSettings.filledFrom", { country: found.country.display_name }));
  };

  return { choose, applyAll };
}
