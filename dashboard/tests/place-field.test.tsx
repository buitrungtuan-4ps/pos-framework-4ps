// A place in a chain of a thousand stores is searched for, not scrolled to.

import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { PlaceField } from "../src/components/PlaceField";
import { EraseAtStore } from "../src/screens/subjects/EraseAtStore";
import { selectTenant } from "../src/state/session";
import { openPlaces, pickPlace } from "./pick-place";

const STORES = Array.from({ length: 1000 }, (_, at) => ({ store_id: `S${at}`, name: `Store ${String(at).padStart(4, "0")}` }));

vi.mock("../src/api/client", async (original) => ({
  ...(await original<typeof import("../src/api/client")>()),
  api: { listStores: () => Promise.resolve(STORES) },
}));

afterEach(cleanup);

const search = (text: string) => fireEvent.input(screen.getByRole("combobox"), { target: { value: text } });
const offered = () => screen.queryAllByRole("option").map((option) => option.textContent?.trim());

describe("a place field", () => {
  it("narrows a thousand stores to the one searched for", async () => {
    selectTenant("T1", "Made-up chain");
    const erase = vi.fn();
    render(() => <EraseAtStore busy={false} onErase={erase} />);
    await screen.findByRole("button", { name: /^Store / });
    await Promise.resolve();
    openPlaces("Store");
    search("0777");
    expect(offered()).toEqual(["Store 0777"]);
    fireEvent.click(screen.getByRole("option", { name: "Store 0777" }));
    fireEvent.click(screen.getByRole("button", { name: /Erase/ }));
    expect(erase).toHaveBeenCalledWith("S777");
  });

  it("offers no place at all where that is a choice", () => {
    const [value, setValue] = createSignal("S1");
    render(() => (
      <PlaceField label="Where" value={value()} onChange={setValue} placeholder="Everywhere" optional options={[{ value: "S1", label: "Store 1" }]} />
    ));
    pickPlace("Where", "Everywhere");
    expect(value()).toBe("");
  });
});
