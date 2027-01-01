// A session that ran out took the page away with everything typed in it, and signing in again opened
// the front page. It is now asked for over the page, which stays covered and unchanged; the sign-in
// page itself goes back to the address it was reached from. And only the server saying so means
// nobody is signed in: a cloud that does not answer at the start says that instead.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { api } from "../src/api/client";
import { Guarded, Started } from "../src/App";
import { createAdminResource, failureOf } from "../src/lib/resource";
import { Login } from "../src/screens/Login";
import { actingAdmin, setActingAdmin, setAuthed } from "../src/state/session";

const ME = { id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" };
const OTHER = { ...ME, id: "01ADMINBBBBBBBBBBBBBBBBBBB", email: "b@example.test", name: "B" };

/** The cloud: whether a session is live, and who signs in next. */
let live = true;
let person = ME;

function answer(path: string): Response {
  if (path === "/admin/login") {
    live = true;
    return new Response(null, { status: 204 });
  }
  if (!live) {
    return new Response("no session", { status: 401 });
  }
  if (path === "/admin/session" || path === "/admin/logout") {
    return new Response(null, { status: 204 });
  }
  return Response.json(path === "/admin/whoami" ? person : []);
}

function Page() {
  const [typed, setTyped] = createSignal("");
  const list = createAdminResource(() => api.listAdmins());
  return (
    <>
      <input aria-label="Name" value={typed()} onInput={(event) => setTyped(event.currentTarget.value)} />
      <button type="button" onClick={() => void list.refetch()}>
        Read
      </button>
      <p data-list>{failureOf(list) || "read"}</p>
    </>
  );
}

function mount(at = "/page?tab=2") {
  const history = createMemoryHistory();
  history.set({ value: at });
  render(() => (
    <Started>
      <MemoryRouter history={history}>
        <Route path="/login" component={Login} />
        <Route path="/" component={Guarded}>
          <Route path="/" component={() => <p>The front page</p>} />
          <Route path="/page" component={Page} />
        </Route>
      </MemoryRouter>
    </Started>
  ));
  return history;
}

const dialog = () => document.querySelector<HTMLDialogElement>("[data-sign-in-again]");
const name = () => screen.getByLabelText("Name") as HTMLInputElement;
const signIn = () => fireEvent.submit(document.querySelector('input[type="password"]')!.closest("form")!);

/** Types in the page, then has a read refused because the session ran out. */
async function typeAndExpire() {
  await waitFor(() => expect(document.querySelector("[data-list]")?.textContent).toBe("read"));
  await waitFor(() => expect(actingAdmin()?.id).toBe(ME.id));
  fireEvent.input(name(), { target: { value: "Pizza Co. (demo)" } });
  live = false;
  fireEvent.click(screen.getByRole("button", { name: "Read" }));
  await waitFor(() => expect(dialog()).not.toBeNull());
}

describe("a session that runs out", () => {
  beforeEach(() => {
    live = true;
    person = ME;
    vi.stubGlobal("fetch", vi.fn((path: string) => Promise.resolve(answer(path))));
  });
  afterEach(() => {
    cleanup();
    setAuthed(false);
    setActingAdmin(null);
    vi.unstubAllGlobals();
  });

  it("is asked for over the page, which comes back with what was typed and what was refused", async () => {
    const history = mount();
    await typeAndExpire();
    expect(dialog()?.open).toBe(true);
    expect(name().value).toBe("Pizza Co. (demo)");
    signIn();
    await waitFor(() => expect(dialog()).toBeNull());
    expect(name().value).toBe("Pizza Co. (demo)");
    expect(history.get()).toBe("/page?tab=2");
    await waitFor(() => expect(document.querySelector("[data-list]")?.textContent).toBe("read"));
  });

  it("shows nothing typed by one person to the next who signs in", async () => {
    const history = mount();
    await typeAndExpire();
    person = OTHER;
    signIn();
    expect(await screen.findByText("The front page")).toBeTruthy();
    expect(dialog()).toBeNull();
    expect(history.get()).toBe("/");
  });

  it("can be left, for the sign-in page", async () => {
    const history = mount();
    await typeAndExpire();
    fireEvent.click(screen.getByRole("button", { name: "Leave without saving" }));
    await waitFor(() => expect(history.get()).toBe("/login"));
    expect(screen.queryByLabelText("Name")).toBeNull();
  });
});

describe("the sign-in page", () => {
  beforeEach(() => {
    live = false;
    person = ME;
    vi.stubGlobal("fetch", vi.fn((path: string) => Promise.resolve(answer(path))));
  });
  afterEach(() => {
    cleanup();
    setAuthed(false);
    setActingAdmin(null);
    vi.unstubAllGlobals();
  });

  it("goes back to the address it was reached from", async () => {
    const history = mount();
    await waitFor(() => expect(history.get()).toBe("/login"));
    signIn();
    await waitFor(() => expect(history.get()).toBe("/page?tab=2"));
  });

  it("goes to the front page after somebody signed out", async () => {
    live = true;
    const history = mount();
    await waitFor(() => expect(document.querySelector("[data-list]")).not.toBeNull());
    fireEvent.click(document.querySelector<HTMLElement>('header button[title="Your account"]')!);
    fireEvent.click(await screen.findByRole("button", { name: "Sign out" }));
    await waitFor(() => expect(history.get()).toBe("/login"));
    signIn();
    expect(await screen.findByText("The front page")).toBeTruthy();
  });

  it("is not shown when the cloud does not answer at the start", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(new Response("restarting", { status: 503 }))));
    const history = mount();
    fireEvent.click(await screen.findByRole("button", { name: "Try again" }));
    await screen.findByRole("button", { name: "Try again" });
    expect(history.get()).toBe("/page?tab=2");
    expect(document.querySelector('input[type="password"]')).toBeNull();
  });
});
