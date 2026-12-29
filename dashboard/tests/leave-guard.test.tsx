// A link, Back or closing the tab used to throw away whatever was typed and not saved, without a
// word. The guard asks, and only while there is something to lose.

import { A, createMemoryHistory, MemoryRouter, Route, type RouteSectionProps } from "@solidjs/router";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { LeaveGuard } from "../src/components/LeaveGuard";
import { createSeededForm } from "../src/lib/seeded-form";

function Form() {
  const form = createSeededForm(() => "");
  return (
    <>
      <input aria-label="Name" value={form.value()} onInput={(event) => form.set(event.currentTarget.value)} />
      <button type="button" onClick={form.saved}>
        Save
      </button>
    </>
  );
}

function Shell(props: RouteSectionProps) {
  return (
    <>
      <A href="/other">Other</A>
      {props.children}
      <LeaveGuard />
    </>
  );
}

function mount() {
  const history = createMemoryHistory();
  history.set({ value: "/form" });
  render(() => (
    <MemoryRouter history={history} root={Shell}>
      <Route path="/form" component={Form} />
      <Route path="/other" component={() => <p>The other page</p>} />
    </MemoryRouter>
  ));
}

const leave = () => fireEvent.click(screen.getByRole("link", { name: "Other" }));
const type = () => fireEvent.input(screen.getByLabelText("Name"), { target: { value: "Pizza Co. (demo)" } });

/** Whether closing the tab now would make the browser ask. */
function closingAsks(): boolean {
  const event = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

describe("leaving a page", () => {
  afterEach(cleanup);

  it("asks nothing with nothing typed", async () => {
    mount();
    expect(closingAsks()).toBe(false);
    leave();
    expect(await screen.findByText("The other page")).toBeTruthy();
  });

  it("asks once something is typed, and stays with it, or goes", async () => {
    mount();
    type();
    expect(closingAsks()).toBe(true);
    leave();
    fireEvent.click(await screen.findByRole("button", { name: "Keep editing" }));
    expect((screen.getByLabelText("Name") as HTMLInputElement).value).toBe("Pizza Co. (demo)");
    leave();
    fireEvent.click(await screen.findByRole("button", { name: "Leave without saving" }));
    expect(await screen.findByText("The other page")).toBeTruthy();
    expect(closingAsks()).toBe(false);
  });

  it("asks nothing once it is saved", async () => {
    mount();
    type();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    leave();
    expect(await screen.findByText("The other page")).toBeTruthy();
  });
});
