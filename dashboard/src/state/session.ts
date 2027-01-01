// The dashboard's small amount of client state: whether a super-admin session is live, and the
// tenant/store the operator is currently working within. Most `/admin` endpoints are tenant-scoped
// (ADR-0037) and many name a store, so the operator sets that context once and every screen reads
// it. The context is a per-browser convenience, remembered in localStorage; it is neither a secret
// nor authoritative — the server's session cookie is the only thing that authorises anything.

import { createSignal } from "solid-js";

import type { AdminIdentity } from "../api/schemas";
import { forgetStores } from "../lib/registry";

const TENANT_KEY = "pos.dashboard.tenant";
const STORE_KEY = "pos.dashboard.store";
const TENANT_NAME_KEY = "pos.dashboard.tenantName";
const STORE_NAME_KEY = "pos.dashboard.storeName";

function load(key: string): string {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    // Private windows and blocked site-data throw on access; an empty context is the safe default.
    return "";
  }
}

function save(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Persistence is a convenience; a failure to store is not an error worth surfacing.
  }
}

// Who is signed in on this page, counted: 0 for nobody, and another number for another person, so
// what was drawn for the last one goes with them.
const [session, setSession] = createSignal(0);
export { session };
export const authed = (): boolean => session() > 0;

// The session ran out while somebody was working. They are still who the page is for: it stays,
// covered, with what they typed, until they sign in again (`components/SignInAgain.tsx`).
const [expired, setExpired] = createSignal(false);
export { expired };

// How many times a session was taken up again: a read refused in between is asked once more.
const [resumes, setResumes] = createSignal(0);
export { resumes };

/** Says whether somebody is signed in. The next person may see other stores, so the list goes with the session. */
export function setAuthed(now: boolean): void {
  if (!now) {
    forgetStores();
  }
  setExpired(false);
  setSession((held) => (now ? held || 1 : 0));
}

/** The server refused a call for want of a session. With nobody signed in there is nothing to keep. */
export function sessionExpired(): void {
  setExpired(authed());
}

/**
 * Somebody signed in over an expired session. The same person carries on where they were. Anyone
 * else, or somebody the page never learned the name of, starts afresh: what was typed was not theirs.
 * Answers whether the page was kept.
 */
export function takeUpSession(who: AdminIdentity): boolean {
  const same = actingAdmin()?.id === who.id;
  if (!same) {
    forgetStores();
    setSession((held) => held + 1);
  }
  setActingAdmin(who);
  setExpired(false);
  setResumes((held) => held + 1);
  return same;
}

// The signed-in admin's own identity (id/email/name/role/status), fetched from `/admin/whoami` once
// the Shell mounts (ADR-0067, Track G1). It is a display and nav-gating convenience — `null` until it
// loads, and cleared on sign-out — never an authorisation; the server re-checks every route's role.
const [actingAdmin, setActingAdmin] = createSignal<AdminIdentity | null>(null);
export { actingAdmin, setActingAdmin };

// The names behind the ids in context, so the top bar shows "Bến Thành" rather than a raw ULID
// (ADR-0065). They are display convenience remembered per browser; the id is what every screen reads
// and what actually scopes a call.
const [tenantName, setTenantNameSignal] = createSignal(load(TENANT_NAME_KEY));
export { tenantName };

const [storeName, setStoreNameSignal] = createSignal(load(STORE_NAME_KEY));
export { storeName };

const [tenantId, setTenantIdSignal] = createSignal(load(TENANT_KEY));
export { tenantId };

const [storeId, setStoreIdSignal] = createSignal(load(STORE_KEY));
export { storeId };

export function setTenantId(next: string): void {
  const trimmed = next.trim();
  // A *different* tenant invalidates the remembered name **and the remembered store**. This is the
  // URL's way in — `TenantContext` calls it on navigation — and unlike `selectTenant` it is handed
  // an id with no name beside it.
  //
  // The name half is Wave 3 · D2: before it cleared, opening a link for one tenant while another was
  // remembered left the top bar reading the old tenant's name over the new tenant's data. An empty
  // name reads as the picker's placeholder, which is honest; a stale one is a lie, and the console
  // publishes configuration under it.
  //
  // The store half is [ADR-0120](../../../docs/adr/0120-navigation-preserves-the-working-context.md)
  // §3. A store belongs to a tenant, so a store chosen under the old one cannot apply to the new —
  // which is exactly why `selectTenant` has always cleared it. Until ADR-0120 this path did not, and
  // the omission was masked by `TenantContext` clearing the store on *every* navigation; now that an
  // absent `?store=` is silence rather than a denial, the invariant has to live here, where both ways
  // a tenant enters the context can honour it.
  if (trimmed !== tenantId()) {
    setTenantNameSignal("");
    save(TENANT_NAME_KEY, "");
    setStoreIdSignal("");
    save(STORE_KEY, "");
    setStoreNameSignal("");
    save(STORE_NAME_KEY, "");
  }
  setTenantIdSignal(trimmed);
  save(TENANT_KEY, trimmed);
}

export function setStoreId(next: string): void {
  const trimmed = next.trim();
  // Same reason as `setTenantId`, and this is the one that bites hardest: the store scopes the
  // configuration publish, the till retirement, the tax authoring and the revenue read, so a header
  // naming the wrong shop over any of those is worse than a header naming none (Wave 3 · D2).
  if (trimmed !== storeId()) {
    setStoreNameSignal("");
    save(STORE_NAME_KEY, "");
  }
  setStoreIdSignal(trimmed);
  save(STORE_KEY, trimmed);
}

/**
 * Fills in the display name for a context that arrived as a bare id — a shared link, a bookmark, a
 * second tab. The picker resolves it from the registry it already reads (Wave 3 · D2); nothing here
 * touches the id, because the id is what scopes every call and the URL is its only authority.
 */
export function setTenantName(name: string): void {
  setTenantNameSignal(name);
  save(TENANT_NAME_KEY, name);
}

/** The store's half of [`setTenantName`]. */
export function setStoreName(name: string): void {
  setStoreNameSignal(name);
  save(STORE_NAME_KEY, name);
}

/**
 * Selects the working tenant by id and name (from the registry picker), and clears any store in
 * context — a store belongs to a tenant, so a store chosen under the old tenant no longer applies.
 */
export function selectTenant(id: string, name: string): void {
  const trimmed = id.trim();
  setTenantIdSignal(trimmed);
  setTenantNameSignal(name);
  save(TENANT_KEY, trimmed);
  save(TENANT_NAME_KEY, name);
  setStoreIdSignal("");
  setStoreNameSignal("");
  save(STORE_KEY, "");
  save(STORE_NAME_KEY, "");
}

/** Selects the working store by id and name (from the registry picker), within the current tenant. */
export function selectStore(id: string, name: string): void {
  const trimmed = id.trim();
  setStoreIdSignal(trimmed);
  setStoreNameSignal(name);
  save(STORE_KEY, trimmed);
  save(STORE_NAME_KEY, name);
}
