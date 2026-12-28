// Every locale apply fills its country's pack settings (ADR-0183; step 4.9). Before, only Store
// settings' own Publish did: a draft's Apply in the Settings area and the pending-changes bar, from a
// draft or from a body memory held, published Vietnam with no 20,000 ₫ over/short. Pinned here:
//
//   * the bar fills the pack after a body memory holds, and after a saved draft, reading the
//     draft's own country;
//   * a draft's Apply in the Store profile group fills it too, and says what it filled;
//   * each fill saves with `publish: false` and publishes the store once, whatever N is;
//   * a store whose country did not change is not filled again;
//   * a refused save does not stop the others, and what was saved is still published;
//   * the Store profile group offers "N country defaults not set — Fill" from what the store runs,
//     and after a partial failure offers only what is left.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Country, EffectiveSetting } from "../src/api/schemas";
import { setLocale } from "../src/i18n";
import { applyLocale, fillPackSettings, type PackFillApi, type PackOutcome } from "../src/lib/country-pack";
import { type PendingApi, publishPair } from "../src/lib/pending-calls";
import { clearStaged, stage } from "../src/lib/staged";
import { selectStore, selectTenant, setActingAdmin } from "../src/state/session";
import { CountryDefaultsOffer } from "../src/screens/settings-area/CountryDefaultsOffer";
import { DraftReview } from "../src/screens/settings-area/DraftReview";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";
const VARIANCE = "shift.variance_reason_minor";
const FLOAT = "shift.opening_float_minor";

/** A pack with two settings, so one call per setting would show as two publishes. */
const VIETNAM = {
  code: "VN",
  display_name: "Vietnam",
  currency_code: "VND",
  default_language: "vi",
  prices_include_tax: false,
  cash_rounding_increment: 1000,
  cash_denominations: [10000, 20000],
  cash_count_denominations: [1000, 2000],
  setting_defaults: [
    { setting_key: VARIANCE, value: 20000 },
    { setting_key: FLOAT, value: 500000 },
  ],
} as unknown as Country;

const LOCALE = { country_code: "VN", currency_code: "VND", timezone: "Asia/Ho_Chi_Minh", cutoff_hour: 4 };
const UNSET: EffectiveSetting[] = [
  { setting_key: VARIANCE, value: 0 } as EffectiveSetting,
  { setting_key: FLOAT, value: 0 } as EffectiveSetting,
];
const ALL_SET = UNSET.map((row) => ({ ...row, scope: "SETTING_SCOPE_STORE" }) as EffectiveSetting);

const toastOk = vi.fn();
const toastError = vi.fn();
vi.mock("../src/components/Toast", () => ({
  toast: { ok: (message: string) => toastOk(message), error: (message: string) => toastError(message) },
}));

// DraftReview calls the draft routes and the client's calls directly.
const publishConfigDraft = vi.fn();
const client = {
  listCountries: vi.fn(),
  effectiveConfig: vi.fn(),
  effectiveSettings: vi.fn(),
  publishSettings: vi.fn(),
};
const saveSetting = vi.fn();
vi.mock("../src/api/config-drafts", () => ({
  publishConfigDraft: (...args: unknown[]) => publishConfigDraft(...args),
  previewDraft: vi.fn(),
  discardConfigDraft: vi.fn(),
}));
vi.mock("../src/api/client", () => ({
  api: {
    listCountries: () => client.listCountries(),
    effectiveConfig: (...args: unknown[]) => client.effectiveConfig(...args),
    effectiveSettings: (...args: unknown[]) => client.effectiveSettings(...args),
    publishSettings: (...args: unknown[]) => client.publishSettings(...args),
  },
  ApiError: class ApiError extends Error {},
}));
vi.mock("../src/api/settings-save", () => ({ saveSetting: (...args: unknown[]) => saveSetting(...args) }));

/** The calls of a cloud whose store runs `effective` and has the settings `running`. */
function fakeCalls(effective: unknown, running: EffectiveSetting[] = UNSET) {
  return {
    listCountries: vi.fn(async () => [VIETNAM]),
    effectiveConfig: vi.fn(async () => effective),
    effectiveSettings: vi.fn(async () => running),
    saveSetting: vi.fn(async () => ({ stores: [{ store_id: STORE, outcome: "SETTING_PUBLISH_HELD" }] })),
    publishSettings: vi.fn(async () => ({ stores: [{ store_id: STORE, outcome: "SETTING_PUBLISH_APPLIED" }] })),
    publishLocale: vi.fn(async () => ({})),
    publishConfigDraft: vi.fn(async () => ({})),
    listConfigDrafts: vi.fn(async () => [{ node: "locale", body: LOCALE }]),
  };
}

beforeEach(() => {
  setLocale("en");
  vi.clearAllMocks();
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" });
  selectTenant(TENANT, "Demo chain");
  selectStore(STORE, "Demo store");
});
afterEach(() => {
  cleanup();
  clearStaged();
  setActingAdmin(null);
});

describe("the bar applying a locale", () => {
  it("fills the pack after a body memory holds: each setting saved unpublished, then one publish", async () => {
    const calls = fakeCalls(null);
    stage({ node: "locale", storeId: STORE, args: LOCALE });
    const heard: PackOutcome[] = [];
    await publishPair(calls as unknown as PendingApi, TENANT, "locale", STORE, (outcome) => heard.push(outcome));
    expect(calls.publishLocale).toHaveBeenCalledWith(TENANT, STORE, LOCALE);
    expect(calls.publishConfigDraft).not.toHaveBeenCalled();
    expect(calls.saveSetting).toHaveBeenCalledWith(TENANT, VARIANCE, "SETTING_SCOPE_STORE", STORE, 20000, undefined, "VN");
    expect(calls.saveSetting).toHaveBeenCalledWith(TENANT, FLOAT, "SETTING_SCOPE_STORE", STORE, 500000, undefined, "VN");
    expect(calls.publishSettings).toHaveBeenCalledTimes(1);
    expect(heard).toHaveLength(1);
  });

  it("fills the pack after a saved draft, reading the country from the draft's body", async () => {
    const calls = fakeCalls({ locale: { country_code: "JP" } });
    await publishPair(calls as unknown as PendingApi, TENANT, "locale", STORE);
    expect(calls.listConfigDrafts).toHaveBeenCalledWith(TENANT, STORE);
    expect(calls.publishConfigDraft).toHaveBeenCalledWith(TENANT, STORE, "locale");
    expect(calls.saveSetting).toHaveBeenCalledTimes(2);
    expect(calls.publishSettings).toHaveBeenCalledTimes(1);
  });

  it("fills nothing when the store already ran that country", async () => {
    const calls = fakeCalls({ locale: { country_code: "VN" } });
    await publishPair(calls as unknown as PendingApi, TENANT, "locale", STORE);
    expect(calls.publishConfigDraft).toHaveBeenCalled();
    expect(calls.effectiveSettings).not.toHaveBeenCalled();
    expect(calls.publishSettings).not.toHaveBeenCalled();
  });

  it("still applies the locale when the fill is refused, and answers why", async () => {
    const calls = fakeCalls(null);
    calls.publishSettings.mockResolvedValue({ stores: [{ store_id: STORE, outcome: "SETTING_PUBLISH_FAILED" }] });
    const outcome = await applyLocale(calls as unknown as PackFillApi, TENANT, STORE, LOCALE, calls.publishLocale);
    expect(calls.publishLocale).toHaveBeenCalled();
    expect(outcome !== null && "failure" in outcome).toBe(true);
  });
});

describe("a partial failure", () => {
  it("publishes what was saved, then throws the refusal, leaving the rest unset", async () => {
    const calls = fakeCalls(null);
    calls.saveSetting.mockRejectedValueOnce(new Error("refused")).mockResolvedValue({ stores: [] });
    await expect(fillPackSettings(calls as unknown as PackFillApi, TENANT, STORE, VIETNAM)).rejects.toThrow("refused");
    expect(calls.saveSetting).toHaveBeenCalledTimes(2);
    expect(calls.publishSettings).toHaveBeenCalledTimes(1);
  });

  it("publishes nothing when every save was refused", async () => {
    const calls = fakeCalls(null);
    calls.saveSetting.mockRejectedValue(new Error("refused"));
    await expect(fillPackSettings(calls as unknown as PackFillApi, TENANT, STORE, VIETNAM)).rejects.toThrow("refused");
    expect(calls.publishSettings).not.toHaveBeenCalled();
  });
});

describe("a locale draft's Apply in the Store profile group", () => {
  it("fills the pack and says what it set", async () => {
    client.listCountries.mockResolvedValue([VIETNAM]);
    client.effectiveConfig.mockResolvedValue(null);
    client.effectiveSettings.mockResolvedValue(UNSET);
    client.publishSettings.mockResolvedValue({ stores: [] });
    saveSetting.mockResolvedValue({ stores: [] });
    publishConfigDraft.mockResolvedValue({});
    const draft = { node: "locale", body: LOCALE, stale: false, saved_by: "01ADMIN", save_time: "2026-12-28T00:00:00Z", base_version_id: null, node_keys: [] };
    render(() => <DraftReview tenant={TENANT} store={STORE} node="locale" draft={draft} admins={[]} onChanged={() => undefined} />);
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(client.publishSettings).toHaveBeenCalledTimes(1));
    expect(publishConfigDraft).toHaveBeenCalledWith(TENANT, STORE, "locale", false);
    expect(saveSetting).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(toastOk).toHaveBeenCalledWith(expect.stringMatching(/^Set from Vietnam's pack/)));
  });
});

describe("the country defaults offer", () => {
  it("counts the unset settings, fills them, and goes once none is left", async () => {
    const calls = fakeCalls(null);
    render(() => <CountryDefaultsOffer tenant={TENANT} store={STORE} country={VIETNAM} calls={calls as unknown as PackFillApi} />);
    expect(await screen.findByText("2 country defaults not set")).toBeTruthy();
    calls.effectiveSettings.mockResolvedValueOnce(UNSET).mockResolvedValue(ALL_SET);
    fireEvent.click(screen.getByRole("button", { name: "Fill" }));
    await waitFor(() => expect(screen.queryByText(/country default/)).toBeNull());
    expect(calls.publishSettings).toHaveBeenCalledTimes(1);
  });

  it("after a partial failure offers only what is left, and Fill retries it", async () => {
    const calls = fakeCalls(null);
    render(() => <CountryDefaultsOffer tenant={TENANT} store={STORE} country={VIETNAM} calls={calls as unknown as PackFillApi} />);
    expect(await screen.findByText("2 country defaults not set")).toBeTruthy();
    calls.saveSetting.mockResolvedValueOnce({ stores: [] }).mockRejectedValueOnce(new Error("refused"));
    const half = [ALL_SET[0], UNSET[1]] as EffectiveSetting[];
    calls.effectiveSettings.mockResolvedValueOnce(UNSET).mockResolvedValue(half);
    fireEvent.click(screen.getByRole("button", { name: "Fill" }));
    expect(await screen.findByText("1 country default not set")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain("refused");
    calls.saveSetting.mockResolvedValue({ stores: [] });
    calls.effectiveSettings.mockResolvedValueOnce(half).mockResolvedValue(ALL_SET);
    fireEvent.click(screen.getByRole("button", { name: "Fill" }));
    await waitFor(() => expect(screen.queryByText(/country default/)).toBeNull());
    expect(calls.saveSetting).toHaveBeenLastCalledWith(TENANT, FLOAT, "SETTING_SCOPE_STORE", STORE, 500000, undefined, "VN");
  });

  it("is not offered to a role that cannot apply", async () => {
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "viewer", status: "active" });
    const calls = fakeCalls(null);
    render(() => <CountryDefaultsOffer tenant={TENANT} store={STORE} country={VIETNAM} calls={calls as unknown as PackFillApi} />);
    await Promise.resolve();
    expect(calls.effectiveSettings).not.toHaveBeenCalled();
    expect(screen.queryByText(/country default/)).toBeNull();
  });
});
