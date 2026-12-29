// The two grids saved whole, the tax rates and the translations, keep what was typed when somebody
// else saves first. The refusal used to put their grid in place of everything typed here.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { t } from "../src/i18n";
import { TaxRates } from "../src/screens/TaxRates";
import { Translations } from "../src/screens/Translations";
import { selectTenant, setActingAdmin } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const FOOD = "01TAXCLASSFOODAAAAAAAAAAAA";

const answer = () => vi.fn<(...args: unknown[]) => Promise<unknown>>();
const answers: Record<string, ReturnType<typeof answer>> = {};

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: new Proxy({}, { get: (_, name: string) => (...args: unknown[]) => answers[name]?.(...args) ?? Promise.resolve([]) }),
}));

const { ApiError } = await import("../src/api/client");

describe("a grid somebody else saved first", () => {
  /** Presses Save once the last save has ended. */
  const press = async () => {
    const button = screen.getByRole("button", { name: t("action.save") }) as HTMLButtonElement;
    await waitFor(() => expect(button.disabled).toBe(false));
    fireEvent.click(button);
  };
  const stale = () => new ApiError(412, "version mismatch", "FAILED_PRECONDITION");

  beforeEach(() => {
    localStorage.clear();
    answers["configNodes"] = answer().mockResolvedValue({ current_version_id: null, nodes: [] });
    setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "admin@example.test", name: "Admin", role: "owner", status: "active" });
    selectTenant(TENANT, "Demo Pizza Vietnam");
  });
  afterEach(() => {
    cleanup();
    setActingAdmin(null);
  });

  it("keeps a typed tax rate and saves it at the version the grid has now", async () => {
    const rate = (sales_channel: string, rate_bps: number) => ({ tax_class_id: FOOD, sales_channel, rate_bps, components: [] });
    answers["listTaxClasses"] = answer().mockResolvedValue([{ tax_class_id: FOOD, tenant_id: TENANT, name: "Food", status: "active", etag: "1" }]);
    answers["listTaxRates"] = answer().mockResolvedValue({ value: [rate("SALES_CHANNEL_DINE_IN", 1000)], etag: "g1" });
    answers["setTaxRates"] = answer().mockRejectedValueOnce(stale()).mockResolvedValue(undefined);
    render(() => <TaxRates />);
    const dineIn = (await screen.findByLabelText(`Food ${t("channel.dineIn")}`)) as HTMLInputElement;
    fireEvent.input(dineIn, { target: { value: "8" } });

    answers["listTaxRates"]!.mockResolvedValue({ value: [rate("SALES_CHANNEL_DINE_IN", 500), rate("SALES_CHANNEL_TAKEAWAY", 700)], etag: "g2" });
    await press();
    const note = await screen.findByText(t("grid.theySaved", { value: "5" }));
    expect(dineIn.value).toBe("8");
    expect(dineIn.getAttribute("aria-describedby")).toBe(note.id);
    expect((screen.getByLabelText(`Food ${t("channel.takeaway")}`) as HTMLInputElement).value).toBe("7");

    await press();
    await waitFor(() => expect(answers["setTaxRates"]).toHaveBeenCalledTimes(2));
    const [, rows, version] = answers["setTaxRates"]!.mock.calls[1]!;
    expect(version).toBe("g2");
    expect((rows as { rate_bps: number }[]).map((row) => row.rate_bps)).toEqual([800, 700]);
  });

  it("keeps a typed translation, and says why the save was refused", async () => {
    answers["listLocales"] = answer().mockResolvedValue(["en", "vi"]);
    answers["getTranslations"] = answer().mockResolvedValue({ value: { pizza: { en: "Pizza", vi: "Bánh" } }, etag: "g1" });
    answers["putTranslations"] = answer().mockRejectedValueOnce(stale()).mockResolvedValue(undefined);
    render(() => <Translations />);
    fireEvent.input(await screen.findByLabelText("pizza vi"), { target: { value: "Pizza Ý" } });

    answers["getTranslations"]!.mockResolvedValue({ value: { pizza: { en: "Pizza", vi: "Pitsa" }, pasta: { en: "Pasta" } }, etag: "g2" });
    await press();
    await screen.findByText(t("grid.theySaved", { value: "Pitsa" }));
    expect(screen.getByRole("alert").textContent).toContain(t("translations.stale"));

    await press();
    await waitFor(() => expect(answers["putTranslations"]).toHaveBeenCalledTimes(2));
    expect(answers["putTranslations"]!.mock.calls[1]!.slice(1)).toEqual([{ pizza: { en: "Pizza", vi: "Pizza Ý" }, pasta: { en: "Pasta" } }, "g2"]);
  });
});
