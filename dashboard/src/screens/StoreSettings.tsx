// Store settings — locale (ADR-0074, Track M4): the store's currency, IANA timezone, and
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
// The same form is the Settings area's "Store profile and language" group (step 4.3, ADR-0331
// decision 8), given `draft`: there it opens on the store's saved drafts where it has them, and its
// buttons save the locale and the profile as drafts with `publish: false` instead of publishing, for
// the group's Apply to make live. The retention card stays here. Opened as this screen, it says where
// the group is.

import { type Accessor, createEffect, createMemo, createSignal, on, Show } from "solid-js";

import { api } from "../api/client";
import type { Country } from "../api/schemas";
import type { Json } from "../api/types";
import { LOCALES, localeName, t } from "../i18n";
import { formatInstant } from "../lib/format";
import { RequireContext } from "../lib/scoped";
import { createAdminResource, failureOf } from "../lib/resource";
import { usePublishedNodes } from "../lib/published";
import { storeId, storeName, tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  NumberField,
  PageHeader,
  SelectField,
  TextArea,
  TextField,
} from "../components/ui";
import { FormSection, PublishBar, type PublishState, StickyActions } from "../components/kit";
import { describePublish } from "../lib/publish-copy";
import { toast } from "../components/Toast";
import { apiMessage } from "../lib/errors";
import { saveNodeDraft } from "../api/config-drafts";
import type { ConfigDraft } from "../api/schemas";
import { MovedToSettings } from "./settings-area/NodeGroup";
import { CountryDefaultsOffer } from "./settings-area/CountryDefaultsOffer";
import { countryHint } from "../lib/cell-country";
import { applyLocale, localeCountry, PACK_CALLS, toastPackOutcome, useCountryPack } from "../lib/country-pack";
import { useCountryFromLink } from "../lib/country-from-link";
import { minorUnitListRejected, parseMinorUnitList, readMinorUnitList } from "../lib/minor-unit-list";

/** A short list of common IANA zones offered as suggestions; any valid zone is accepted server-side. */
const COMMON_TIMEZONES = [
  "Asia/Ho_Chi_Minh",
  "Asia/Bangkok",
  "Asia/Tokyo",
  "Asia/Singapore",
  "Asia/Seoul",
  "Asia/Jakarta",
  "UTC",
];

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
/** The edge's event retention bounds and default (ADR-0145), as the cloud enforces them. */
const MIN_EVENT_LOG_DAYS = 30;
const MAX_EVENT_LOG_DAYS = 3650;
const DEFAULT_EVENT_LOG_DAYS = 90;

function clampEventLogDays(days: number): number {
  return Math.max(MIN_EVENT_LOG_DAYS, Math.min(MAX_EVENT_LOG_DAYS, Math.trunc(days)));
}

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
    saved: () => void;
  },
) {
  return async (node: "locale" | "store_profile", body: object) => {
    form.setError("");
    form.setBusy(true);
    try {
      await saveNodeDraft(tenantId(), storeId(), node, body);
      toast.ok(t("settings.nodes.saved", { store: storeName() }));
      form.saved();
      mode.onSaved();
    } catch (caught) {
      form.fail(caught);
    } finally {
      form.setBusy(false);
    }
  };
}

/**
 * As this screen: publishes a node and re-reads the node dates. A locale fills its country's pack
 * settings as it applies (`applyLocale`), and says what it filled and kept.
 */
function nodePublisher(form: {
  setError: (message: string) => void; setBusy: (busy: boolean) => void; fail: (caught: unknown) => void;
  refresh: () => Promise<unknown>;
}) {
  return async (node: "locale" | "store_profile", body: object) => {
    form.setError("");
    form.setBusy(true);
    try {
      if (node === "locale") {
        const publish = () => api.publishLocale(tenantId(), storeId(), body as Parameters<typeof api.publishLocale>[2]);
        const filled = await applyLocale(PACK_CALLS, tenantId(), storeId(), body, publish);
        toast.ok(t("storeSettings.published", { store: storeName() }));
        toastPackOutcome(filled);
      } else {
        await api.publishStoreProfile(tenantId(), storeId(), body as Parameters<typeof api.publishStoreProfile>[2]);
        toast.ok(t("storeSettings.profilePublished", { store: storeName() }));
      }
      await form.refresh();
    } catch (caught) {
      form.fail(caught);
    } finally {
      form.setBusy(false);
    }
  };
}

/**
 * How many days the store's edge keeps a synced event before it may forget it (ADR-0145), primed
 * from what the store runs and published on its own. It is not a node a draft is kept for, so it
 * stays on this screen when the rest of the form is the Settings area's.
 */
function RetentionCard(props: { effective: Json | null; published: ReturnType<typeof usePublishedNodes> }) {
  const [eventLogDays, setEventLogDays] = createSignal(DEFAULT_EVENT_LOG_DAYS);
  const [busy, setBusy] = createSignal(false);
  createEffect(() => {
    const days = readNumber(node(props.effective, "retention"), "event_log_days");
    setEventLogDays(days === null ? DEFAULT_EVENT_LOG_DAYS : clampEventLogDays(days));
  });
  const publishRetention = async () => {
    setBusy(true);
    try {
      await api.publishRetention(tenantId(), storeId(), eventLogDays());
      toast.ok(t("storeSettings.retentionPublished", { store: storeName() }));
      await props.published.refresh();
    } catch (caught) {
      toast.error(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card title={t("storeSettings.retention")}>
      <p class="mb-4 max-w-2xl text-sm text-ink-muted">{t("storeSettings.retentionHint")}</p>
      <div class="grid max-w-xl gap-4">
        <NumberField
          label={t("storeSettings.eventLogDays")}
          value={eventLogDays()}
          // Clamped as the edge and the cloud clamp it: the spinner's bounds do not bound what
          // can be typed.
          onChange={(days) => setEventLogDays(clampEventLogDays(days ?? DEFAULT_EVENT_LOG_DAYS))}
          min={MIN_EVENT_LOG_DAYS}
          max={MAX_EVENT_LOG_DAYS}
          hint={t("storeSettings.eventLogDaysHint")}
        />
        <StickyActions>
          <PublishBar
            label={t("storeSettings.retention")}
            publishedAtMs={props.published.publishedAtMs("retention")}
            describe={describePublish}
            publishLabel={t("storeSettings.publishRetention")}
            busy={busy()}
            onPublish={() => void publishRetention()}
          />
        </StickyActions>
      </div>
    </Card>
  );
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
 * this store has never published means the form is showing VND, Asia/Ho_Chi_Minh and a 04:00
 * cutoff because those are the *framework's* defaults, not because the store chose them. An
 * operator who reads a plain "not published yet" and then edits one field would republish all
 * five from values nobody picked. The identity bar below has no such trap and uses the shared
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

export function StoreSettings(props: { draft?: StoreDraftMode } = {}) {
  const [currency, setCurrency] = createSignal("VND");
  const [timezone, setTimezone] = createSignal("Asia/Ho_Chi_Minh");
  const [cutoffHour, setCutoffHour] = createSignal(4);
  // The store's display language, which selects a compiled item's per-locale name at the edge
  // (ADR-0074). Blank means each item shows its default name.
  const [displayLanguage, setDisplayLanguage] = createSignal("");
  // The till's money (ADR-0105). `roundingText` and `notesText` are the raw fields rather than parsed
  // numbers, so a half-typed value is not silently reinterpreted while the operator is typing; both
  // are parsed once, on publish.
  const [pricesIncludeTax, setPricesIncludeTax] = createSignal(false);
  // Who this store legally is (ADR-0106). Held as raw text, published as a whole; the multi-line
  // fields are one printed line per input line, which is how an address is actually written.
  const [country, setCountry] = createSignal("");
  const [legalName, setLegalName] = createSignal("");
  const [tradingName, setTradingName] = createSignal("");
  const [addressText, setAddressText] = createSignal("");
  const [registrationNumber, setRegistrationNumber] = createSignal("");
  const [registrationLabel, setRegistrationLabel] = createSignal("");
  const [contactText, setContactText] = createSignal("");
  const [footerText, setFooterText] = createSignal("");
  const [roundingText, setRoundingText] = createSignal("");
  const [notesText, setNotesText] = createSignal("");
  // The notes and coins the till counts a drawer by (ADR-0186); blank publishes no counter.
  const [countNotesText, setCountNotesText] = createSignal("");
  // A write's refusal. The read's own refusal lives in the resource below; the two are kept apart
  // because a form that could not be read and a publish that was rejected want different words.
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  /**
   * The three reads this screen opens on: the country registry for the pickers, the effective tree
   * for the values, and the per-node publish dates for the two bars.
   *
   * One resource rather than three, because the form is primed from the tree and labelled from the
   * registry — a half-arrived read would show a country code where a country name belongs.
   */
  const read = createAdminResource(
    async (tenant, store) => {
      if (!store) {
        return null;
      }
      const [countryList, effective] = await Promise.all([
        api.listCountries(),
        api.effectiveConfig(tenant, store),
      ]);
      return { countries: countryList, effective };
    },
    { scope: "tenant" },
  );

  /**
   * When each of this screen's two nodes was last published.
   *
   * Replaces a read of the *tree* version this screen used to make. The tree moves whenever any
   * node is published, so publishing tax rates made this screen claim the store's locale had just
   * been published — a true date attached to the wrong fact.
   */
  const published = usePublishedNodes();

  const fail = (caught: unknown) => {
    const message = apiMessage(caught);
    setError(message);
    toast.error(message);
  };

  /**
   * Back to the framework's own defaults.
   *
   * Called before every hydration, and it is the half that makes switching stores safe: without it
   * a field the *previous* store published and this one does not would survive the switch, and this
   * screen publishes whatever the fields hold.
   */
  const resetToDefaults = () => {
    setCurrency("VND");
    setTimezone("Asia/Ho_Chi_Minh");
    setCutoffHour(4);
    setDisplayLanguage("");
    setPricesIncludeTax(false);
    setRoundingText("");
    setNotesText("");
    setCountNotesText("");
    setCountry("");
    setLegalName("");
    setTradingName("");
    setAddressText("");
    setRegistrationNumber("");
    setRegistrationLabel("");
    setContactText("");
    setFooterText("");
  };

  /**
   * Fill the form from what the store is running (V15).
   *
   * Until this existed the screen opened on framework defaults for every store — VND,
   * Asia/Ho_Chi_Minh, cutoff 04:00 — whatever that store had published. Two failures, and the
   * second is the serious one: the operator was told the wrong thing, and then a Save of any single
   * field republished the whole node from those defaults, so opening this screen to fix a typo in
   * the address could move a Tokyo store's currency to VND. A publish here rebuilds the node
   * wholesale (`admin_publish_locale`), so the form has to start from the node, not from nothing.
   *
   * Each field is read defensively: a node written by a fork, or by an older build, is a store this
   * console still has to draw. A value of the wrong type leaves the framework default in place
   * rather than throwing.
   */
  const hydrate = (effective: Json | null, countryList: readonly Country[]) => {
    const locale = node(effective, "locale");
    const profile = node(effective, "store_profile");

    const currencyCode = readString(locale, "currency_code");
    if (currencyCode !== null) {
      setCurrency(currencyCode.toUpperCase());
    }
    const zone = readString(locale, "timezone");
    if (zone !== null) {
      setTimezone(zone);
    }
    const cutoff = readNumber(locale, "cutoff_hour");
    if (cutoff !== null) {
      setCutoffHour(Math.max(0, Math.min(23, Math.trunc(cutoff))));
    }
    const language = readString(locale, "display_language");
    if (language !== null) {
      setDisplayLanguage(language);
    }
    const inclusive = readBoolean(locale, "prices_include_tax");
    if (inclusive !== null) {
      setPricesIncludeTax(inclusive);
    }
    // `cash_rounding_increment` is nullable *by design* — `null` means "do not round" — so an
    // explicit null is a published value and leaves the field blank, which is what blank means here.
    if (locale !== null && "cash_rounding_increment" in locale) {
      const increment = readNumber(locale, "cash_rounding_increment");
      setRoundingText(increment === null ? "" : String(increment));
    }
    setNotesText(readMinorUnitList(locale, "cash_denominations") ?? "");
    // The country is on both nodes and they can disagree — `store_profile` carries the country the
    // paper claims, `locale` the one the store trades under (ADR-0114). The picker edits the locale
    // one, so that is the one it shows; the profile's is the fallback for a store that published a
    // profile before `country_code` was required on the locale publish.
    const countryCode = readString(locale, "country_code") ?? readString(profile, "country_code");
    if (countryCode !== null) {
      setCountry(countryCode.toUpperCase());
    }
    // A locale published before the counting list existed counts by its country's (ADR-0186).
    const pack = countryList.find((known) => known.code === countryCode?.toUpperCase());
    setCountNotesText(readMinorUnitList(locale, "cash_count_denominations") ?? (locale && pack ? pack.cash_count_denominations.join(", ") : ""));

    setLegalName(readString(profile, "legal_name") ?? "");
    setTradingName(readString(profile, "trading_name") ?? "");
    setAddressText(readLines(profile, "address_lines"));
    setRegistrationNumber(readString(profile, "tax_registration_number") ?? "");
    setRegistrationLabel(readString(profile, "tax_registration_label") ?? "");
    setContactText(readLines(profile, "contact_lines"));
    setFooterText(readLines(profile, "footer_lines"));
  };

  /** The country registry, or an empty list while the read is in flight or after it failed. */
  const countries = () => read.value()?.countries ?? [];

  /**
   * Prime the form from what the store is running each time a read lands, until someone edits it
   * (`createEditedFlag`). The reset makes switching stores safe: without it a field the *previous*
   * store published and this one does not would survive the switch, and would be published.
   */
  const edited = createEditedFlag();
  createEffect(() => {
    const value = read.value();
    const drafts = props.draft?.drafts;
    if (value === null || edited.held()) {
      return;
    }
    resetToDefaults();
    hydrate(withDrafts(value.effective, drafts), value.countries);
  });

  // The currencies the platform's country modules declare, deduped, as datalist suggestions.
  const currencyOptions = createMemo(() => {
    const set = new Set(countries().map((country) => country.currency_code));
    return [...set].sort();
  });

  const preview = createMemo(() => businessDatePreview(timezone(), cutoffHour()));

  /** The rounding increment as the server wants it: a positive number, or `null` for no rounding. */
  const roundingValue = createMemo(() => {
    const text = roundingText().trim();
    if (text === "") {
      return null;
    }
    const value = Number(text);
    return Number.isFinite(value) && value > 0 ? value : null;
  });

  /** Whether what was typed into any till-money field is not what will be published. */
  const tillMoneyRejected = createMemo(
    () =>
      (roundingText().trim() !== "" && roundingValue() === null) ||
      minorUnitListRejected(notesText()) ||
      minorUnitListRejected(countNotesText()),
  );

  // Choosing the store's country fills its pack into the fields nobody has set, and says what it
  // filled and kept (pilot U2/M3); "Fill every field from this country" takes the whole pack
  // (ADR-0105).
  const pack = useCountryPack({
    fields: {
      currency: [currency, setCurrency],
      displayLanguage: [displayLanguage, setDisplayLanguage],
      pricesIncludeTax: [pricesIncludeTax, setPricesIncludeTax],
      rounding: [roundingText, setRoundingText],
      notes: [notesText, setNotesText],
      countNotes: [countNotesText, setCountNotesText],
      timezone: [timezone, setTimezone],
      registrationLabel: [registrationLabel, setRegistrationLabel],
    },
    countries,
    publishedLocale: () => node(read.value()?.effective ?? null, "locale"),
    country,
    setCountry,
  });
  useCountryFromLink(() => read.value() !== null, country, countries, edited.marked(pack.choose));

  // What the two Áp dụng buttons send, also offered to the pending-changes bar (ADR-0262).
  const localeBody = () =>
    localeArgs({ country, currency, timezone, cutoffHour, displayLanguage, pricesIncludeTax, roundingValue, notesText, countNotesText });
  const profileBody = () =>
    profileArgs({ legalName, tradingName, addressText, registrationNumber, registrationLabel, contactText, footerText, country });
  const form = { setError, setBusy, fail, saved: edited.clear, refresh: published.refresh };
  const send = props.draft ? draftSaver(props.draft, form) : nodePublisher(form);
  const publishProfile = () => send("store_profile", profileBody());
  const publish = () => send("locale", localeBody());

  return (
    <div onInput={edited.mark} onChange={edited.mark}>
      <Show when={!props.draft}>
        <PageHeader title={t("storeSettings.title")} description={t("storeSettings.description")} />
        <MovedToSettings group="store" />
      </Show>
      <RequireContext need="store">
        <Card title={t("storeSettings.locale")}>
          {/* Two banners, because they answer different questions: the read could not be made, or
              the publish was refused. A screen that shows one message for both leaves an operator
              guessing whether to press the button again. */}
          <Show when={failureOf(read)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={read.value() !== null}>
            <div class="grid max-w-xl gap-4">
              <FormSection title={t("storeSettings.sectionWhere")}>
              {/* Which country this store is in (ADR-0114). Required: the publish refuses without
                  it, because it is the value a hosted store's region is compared against — and a
                  store whose country nobody recorded reads as "country not recorded" on the fleet
                  console rather than silently as agreeing. Choosing it also fills the country
                  pack into the fields nobody has set, and names what it filled and what it kept,
                  so an airport store can keep rounding its own way (pilot U2/M3). The filler
                  below takes the whole pack. */}
              <SelectField
                label={t("storeSettings.country")}
                value={country()}
                options={choosable(countries(), country()).map((option) => ({
                  value: option.code,
                  label: option.display_name,
                }))}
                onChange={pack.choose}
                placeholder={t("storeSettings.countryNone")}
                hint={countryHint(country())}
              />

              {/* One select, then one deliberate button. There used to be a second select, "Start
                  from a country", beside this one: two country pickers in a row, which a reviewer
                  read as a duplicate and the pilot never found. The button takes the whole pack of
                  the country chosen above, timezone and registration label included. */}
              <div class="grid gap-1">
                <div>
                  <Button
                    variant="secondary"
                    disabled={country().trim() === ""}
                    onClick={() => pack.applyAll(country())}
                  >
                    {t("storeSettings.fromCountry")}
                  </Button>
                </div>
                <p class="text-sm text-ink-muted">{t("storeSettings.fromCountryHint")}</p>
              </div>
              <Show when={props.draft}>
                <PackOffer effective={read.value()?.effective ?? null} countries={countries()} />
              </Show>

              </FormSection>

              <FormSection title={t("storeSettings.sectionClock")}>
              {/* Upper-cased on the way in, not by CSS. The hand-rolled field had `class="uppercase"`,
                  which changes what an operator sees and not what gets sent: a typed `vnd` looked
                  right and published lower-case. */}
              <TextField
                label={t("storeSettings.currency")}
                value={currency()}
                onInput={(value) => setCurrency(value.toUpperCase())}
                suggestions={currencyOptions().map((code) => ({ value: code }))}
              />

              <TextField
                label={t("storeSettings.timezone")}
                value={timezone()}
                onInput={setTimezone}
                suggestions={COMMON_TIMEZONES.map((zone) => ({ value: zone }))}
              />

              <NumberField
                label={t("storeSettings.cutoff")}
                value={cutoffHour()}
                // Clamped here as well as advertised on the control: `min`/`max` bound the spinner
                // and not what can be typed, and an hour of 47 is a business date nobody can read.
                onChange={(hour) => setCutoffHour(Math.max(0, Math.min(23, hour ?? 0)))}
                min={0}
                max={23}
                hint={t("storeSettings.cutoffHint")}
              />

              <TextField
                label={t("storeSettings.language")}
                value={displayLanguage()}
                onInput={setDisplayLanguage}
                suggestions={LOCALES.map((code) => ({ value: code, label: localeName(code) }))}
                hint={t("storeSettings.languageHint")}
              />

              </FormSection>

              <FormSection title={t("storeSettings.sectionMoney")}>
              <CheckboxField
                label={t("storeSettings.pricesIncludeTaxLabel")}
                checked={pricesIncludeTax()}
                onChange={setPricesIncludeTax}
                hint={t("storeSettings.pricesIncludeTaxHint")}
              />

              <TextField
                label={t("storeSettings.cashRounding")}
                value={roundingText()}
                onInput={setRoundingText}
                hint={t("storeSettings.cashRoundingHint")}
              />

              <TextField
                label={t("storeSettings.cashNotes")}
                value={notesText()}
                onInput={setNotesText}
                hint={t("storeSettings.cashNotesHint")}
              />

              <TextField
                label={t("storeSettings.cashCountNotes")}
                value={countNotesText()}
                onInput={setCountNotesText}
                hint={t("storeSettings.cashCountNotesHint")}
              />

              <Show when={tillMoneyRejected()}>
                <Banner tone="danger" message={t("storeSettings.tillMoneyRejected")} />
              </Show>
              </FormSection>

              <div class="rounded-token border border-line bg-surface-raised p-3 text-sm">
                <span class="text-ink-muted">{t("storeSettings.businessDate")}</span>{" "}
                <Show when={preview()} fallback={<span class="text-danger">{t("storeSettings.badTimezone")}</span>}>
                  {(date) => <span class="font-medium text-ink">{date()}</span>}
                </Show>
              </div>

              {/* Whose values these are, and whether the store is running them. A form that
                  silently shows defaults for a store running something else is worse than an
                  empty one, because it reads as an answer. */}
              <StickyActions>
              <PublishBar
                label={t("storeSettings.locale")}
                staged={props.draft ? undefined : { node: "locale", args: localeBody }}
                publishedAtMs={published.publishedAtMs("locale")}
                describe={describeLocale}
                publishLabel={props.draft ? t("settings.nodes.saveDraft") : t("storeSettings.publish")}
                busy={busy()}
                disabled={country().trim() === ""}
                disabledReason={t("storeSettings.countryRequired")}
                onPublish={() => void publish()}
              />
              </StickyActions>
            </div>
          </Show>
        </Card>
        <Card title={t("storeSettings.identity")}>
          <p class="mb-4 max-w-2xl text-sm text-ink-muted">
            {t("storeSettings.identityHint")}
          </p>
          {/* Behind the read, as the locale card is: a name typed before what the store runs has
              landed would be overwritten by it, and published as an empty profile if it had not. */}
          <Show when={read.value() !== null}>
          <div class="grid max-w-xl gap-4">
            <FormSection title={t("storeSettings.sectionEntity")}>
            <TextField
              label={t("storeSettings.legalName")}
              value={legalName()}
              onInput={setLegalName}
            />

            <TextField
              label={t("storeSettings.tradingName")}
              value={tradingName()}
              onInput={setTradingName}
              hint={t("storeSettings.tradingNameHint")}
            />

            <TextArea
              label={t("storeSettings.address")}
              value={addressText()}
              onInput={setAddressText}
              rows={3}
              hint={t("storeSettings.linesHint")}
            />

            <TextField
              label={t("storeSettings.registrationLabel")}
              value={registrationLabel()}
              onInput={setRegistrationLabel}
            />

            <TextField
              label={t("storeSettings.registrationNumber")}
              value={registrationNumber()}
              onInput={setRegistrationNumber}
              hint={t("storeSettings.registrationHint")}
            />

            </FormSection>

            <FormSection title={t("storeSettings.sectionReceipt")}>
            <TextArea
              label={t("storeSettings.contact")}
              value={contactText()}
              onInput={setContactText}
              rows={2}
            />

            <TextArea
              label={t("storeSettings.footer")}
              value={footerText()}
              onInput={setFooterText}
              rows={2}
            />

            </FormSection>

            <StickyActions>
            <PublishBar
              label={t("storeSettings.identity")}
              staged={props.draft ? undefined : { node: "store_profile", args: profileBody }}
              publishedAtMs={published.publishedAtMs("store_profile")}
              describe={describePublish}
              publishLabel={props.draft ? t("settings.nodes.saveDraft") : t("storeSettings.publishProfile")}
              busy={busy()}
              onPublish={() => void publishProfile()}
            />
            </StickyActions>
          </div>
          </Show>
        </Card>
        <Show when={!props.draft}>
          <RetentionCard effective={read.value()?.effective ?? null} published={published} />
        </Show>
      </RequireContext>
    </div>
  );
}
