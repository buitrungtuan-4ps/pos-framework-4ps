// The context picker (ADR-0065): the top-bar control that replaces the old free-text Tenant ID /
// Store ID inputs. It reads the org registry and lets the operator pick a tenant, then one of its
// stores, by **name** — so a normal user never sees or types a ULID, and `tenant_id is not a ULID`
// is no longer reachable. The chosen ids are what every screen reads (state/session); the names are
// shown, and the ULID sits underneath, muted, for reference only.

import { createEffect, createSignal, For, Show } from "solid-js";
import { useLocation, useNavigate } from "@solidjs/router";

import { api, ApiError } from "../api/client";
import { locale, t } from "../i18n";
import { useClickOutside } from "../lib/dismiss";
import { useFocusEscape } from "../lib/escape";
import {
  selectStore,
  selectTenant,
  setStoreName,
  setTenantName,
  storeId,
  storeName,
  tenantId,
  tenantName,
} from "../state/session";
import {
  SCREENS,
  type ScreenId,
  screenAtPath,
  screenHref,
  screenPathOf,
  specOf,
} from "../state/screens";
import { Button, Skeleton } from "./ui";
import type { Store, Tenant } from "../api/schemas";
import { chainStores } from "../lib/registry";


// The org switcher's search: filter each list by name as the operator types.
const matchesSearch = (name: string, needle: string) =>
  name.toLowerCase().includes(needle.trim().toLowerCase());
const filterList = <T extends { name: string }>(all: T[], query: string) =>
  query.trim() ? all.filter((item) => matchesSearch(item.name, query)) : all;

/** What the button shows, and its name: the words on it first, then what it does. */
function PickerLabel() {
  return (
    <>
      <span class="text-ink-muted">{t("context.workingIn")}</span>
      <span class="font-medium">{tenantName() || t("context.chooseTenant")}</span>
      <span class="text-ink-muted" aria-hidden="true">·</span>
      <span class="font-medium">{storeName() || t("context.chooseStore")}</span>
      <span class="text-accent" aria-hidden="true">▾</span>
      {/* After the visible words, so a person who says what they read reaches the button (WCAG
          2.5.3), and a screen reader hears which chain and store are in use. */}
      <span class="sr-only">{t("context.change")}</span>
    </>
  );
}

export function ContextPicker() {
  const navigate = useNavigate();
  const location = useLocation();
  const [open, setOpen] = createSignal(false);

  // Pressing anywhere else closes it, the way the pickers in the kit already close.
  let container: HTMLDivElement | undefined;
  let trigger: HTMLButtonElement | undefined;
  useClickOutside(open, () => container, () => setOpen(false));
  useFocusEscape(open, () => container, () => trigger, () => setOpen(false));
  const [tenants, setTenants] = createSignal<Tenant[] | null>(null);
  const [stores, setStores] = createSignal<Store[] | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [failed, setFailed] = createSignal(false);
  const [newTenant, setNewTenant] = createSignal("");
  const [tenantSearch, setTenantSearch] = createSignal("");
  const [storeSearch, setStoreSearch] = createSignal("");

  // The cursor lands in the tenant search box when the panel opens, so an operator on a cell with
  // thirty tenants types the name instead of tabbing to the box first.
  //
  // The effect reads `tenants()` as well as `open()` on purpose. On the **first** open the list is
  // still in flight and the box is not in the DOM — the skeleton is — so an effect watching only
  // `open()` reaches for a ref that is still `undefined`, focuses nothing, and never runs again
  // because nothing it watched changed. The feature would then work from the second open onward and
  // never on the one that matters. Reading the list makes it run again when the box appears.
  //
  // `focused` latches it to once per opening. Creating a tenant refreshes the list while the panel
  // is open, and without the latch that would haul the cursor out of whatever the operator was
  // typing in and back to the top of the panel.
  //
  // `queueMicrotask` defers past the render `<Show>` is about to do: the effect can run before the
  // box is attached, and a microtask lands after it.
  let tenantSearchInput: HTMLInputElement | undefined;
  let focused = false;
  createEffect(() => {
    if (!open()) {
      focused = false;
      return;
    }
    if (focused || (tenants()?.length ?? 0) === 0) {
      return;
    }
    focused = true;
    queueMicrotask(() => tenantSearchInput?.focus());
  });

  const loadTenants = async () => {
    setFailed(false);
    setBusy(true);
    try {
      setTenants(await api.listTenants());
    } catch (caught) {
      setFailed(caught instanceof ApiError || caught instanceof Error);
    } finally {
      setBusy(false);
    }
  };

  // Names for a context that arrived by URL rather than by click (Wave 3 · D2).
  //
  // `selectTenant`/`selectStore` are handed a name because the operator picked a row that had one.
  // A shared link, a bookmark, or a second tab carries only ids, so `setTenantId`/`setStoreId` clear
  // the remembered name — correct, but it leaves the top bar reading its placeholder over real data.
  // This asks the registry for the missing name and fills it, so the header names the tenant and
  // store the screens are actually reading.
  //
  // It runs on the registry the picker already fetches and caches, so an operator who opens the
  // picker pays nothing extra; the untracked reads are the caches themselves, because this effect
  // must re-run when the *context* changes, not when a fetch lands.
  createEffect(() => {
    const tenant = tenantId();
    if (tenant && !tenantName()) {
      const known = tenants();
      const match = known?.find((candidate) => candidate.tenant_id === tenant);
      if (match) {
        setTenantName(match.name);
      } else if (known === null && !busy()) {
        void loadTenants();
      }
    }
    const store = storeId();
    if (tenant && store && !storeName()) {
      const known = stores();
      const match = known?.find((candidate) => candidate.store_id === store);
      if (match) {
        setStoreName(match.name);
      } else if (known === null && !busy()) {
        void loadStores(tenant);
      }
    }
  });

  const loadStores = async (forTenant: string) => {
    setFailed(false);
    setBusy(true);
    setStores(null);
    try {
      setStores(await chainStores(api, forTenant));
    } catch (caught) {
      setFailed(caught instanceof ApiError || caught instanceof Error);
    } finally {
      setBusy(false);
    }
  };

  const toggle = () => {
    const next = !open();
    setOpen(next);
    if (next) {
      // Cache across opens: fetch only what has not loaded yet. Choosing a tenant reloads its stores
      // and creating one refreshes the tenant list, so the cache never goes stale unnoticed.
      if (tenants() === null) {
        void loadTenants();
      }
      if (tenantId() && stores() === null) {
        void loadStores(tenantId());
      }
    }
  };

  // Moving the context moves the URL: the address bar is what a link is copied from, so it has to
  // say which tenant and store the screen is being read under. `selectTenant`/`selectStore` still
  // write the signals and the remembered context — the redirect for a bare path reads that memory —
  // and `TenantContext` re-affirms from the URL on arrival, so the two never disagree.
  const goToContext = (tenant: string, store: string) => {
    const screen = screenAtPath(screenPathOf(location.pathname));
    // A console-level screen (the audit trail, the admin roster) has no tenant in its URL, so
    // changing context there leaves the address bar alone rather than inventing a path.
    if (!screen?.tenantScoped) {
      return;
    }
    const id = (Object.keys(SCREENS) as ScreenId[]).find(
      (candidate) => specOf(candidate).path === screen.path,
    );
    if (id) {
      navigate(screenHref(id, tenant, store));
    }
  };

  const chooseTenant = (tenant: Tenant) => {
    selectTenant(tenant.tenant_id, tenant.name);
    // `selectTenant` clears the store, so the new URL carries the tenant alone.
    goToContext(tenant.tenant_id, "");
    void loadStores(tenant.tenant_id);
  };

  const close = () => {
    setOpen(false);
    queueMicrotask(() => trigger?.focus());
  };

  const chooseStore = (store: Store) => {
    selectStore(store.store_id, store.name);
    goToContext(tenantId(), store.store_id);
    close();
  };

  // Create a tenant right here (F0). Before this, an empty registry was a dead end: the picker read
  // "No tenants yet." with nowhere to go, so a fresh install could not start provisioning at all. A
  // newly created tenant is selected and its (empty) store list loaded, so the operator flows
  // straight on to adding the first store. The tenant starts with six roles, named in the language
  // this console is shown in (ADR-0158).
  const createTenant = async () => {
    const name = newTenant().trim();
    if (!name) {
      return;
    }
    setFailed(false);
    setBusy(true);
    try {
      const created = await api.createTenant(name, locale());
      setNewTenant("");
      await loadTenants();
      selectTenant(created.tenant_id, created.name);
      // The same `goToContext` `chooseTenant` calls. Without it the very first action on a fresh
      // install — creating the tenant — left the address bar on the pre-context landing while every
      // screen behaved as though a tenant was chosen: a URL that cannot be copied, bookmarked or
      // shared, which is the whole reason the tenant is a path segment (Wave 3 · D3).
      goToContext(created.tenant_id, "");
      void loadStores(created.tenant_id);
    } catch (caught) {
      setFailed(caught instanceof ApiError || caught instanceof Error);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="relative" ref={container}>
      <button
        ref={trigger}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open()}
        onClick={toggle}
        class="flex min-h-touch items-center gap-2 rounded-token border border-line bg-surface-raised px-3 text-sm text-ink"
      >
        <PickerLabel />
      </button>

      <Show when={open()}>
        {/* A dialog rather than an unnamed `div`: a screen reader otherwise announces the panel's
            contents with nothing to say what opened or what it is. Deliberately not `aria-modal` —
            the panel does not trap focus and the page behind it stays live — but Escape closes it
            (`useEscape`, above), which is what the role promises. */}
        <div
          role="dialog"
          aria-label={t("context.change")}
          class="absolute start-0 z-20 mt-1 w-80 rounded-token border border-line bg-surface shadow-overlay"
        >
          <div class="flex items-center justify-between border-b border-line px-3 py-2">
            <span class="text-sm font-semibold text-ink">{t("context.workingIn")}</span>
            <Button variant="secondary" onClick={close}>
              {t("context.close")}
            </Button>
          </div>

          <Show when={failed()}>
            <p role="alert" class="px-3 py-2 text-sm text-danger">
              {t("context.loadFailed")}
            </p>
          </Show>

          <div class="max-h-64 overflow-y-auto p-2">
            <p class="px-1 py-1 text-xs font-medium uppercase tracking-wide text-ink-muted">
              {t("context.tenant")}
            </p>
            <Show
              when={tenants()}
              fallback={<Skeleton label={t("common.loading")} rows={3} class="px-1 py-1" />}
            >
              {(loaded) => (
                <Show
                  when={loaded().length > 0}
                  fallback={
                    <p class="px-1 py-1 text-sm text-ink-muted">{t("context.noTenants")}</p>
                  }
                >
                  <input
                    ref={tenantSearchInput}
                    type="text"
                    aria-label={t("context.search")}
                    placeholder={t("context.search")}
                    value={tenantSearch()}
                    onInput={(event) => setTenantSearch(event.currentTarget.value)}
                    class="mb-1 min-h-touch w-full rounded-token border border-line bg-surface-raised px-2 text-sm text-ink"
                  />
                  <ul>
                    <For each={filterList(loaded(), tenantSearch())}>
                      {(tenant) => (
                        <li>
                          <button
                            type="button"
                            onClick={() => chooseTenant(tenant)}
                            class={`flex w-full flex-col rounded-token px-2 py-1 text-start transition-colors hover:bg-surface-raised ${
                              tenant.tenant_id === tenantId() ? "bg-surface-raised" : ""
                            }`}
                          >
                            <span class="text-sm text-ink">{tenant.name}</span>
                            <span class="font-mono text-xs text-ink-muted">{tenant.tenant_id}</span>
                          </button>
                        </li>
                      )}
                    </For>
                  </ul>
                  <Show when={filterList(loaded(), tenantSearch()).length === 0}>
                    <p class="px-1 py-1 text-sm text-ink-muted">{t("context.noMatch")}</p>
                  </Show>
                </Show>
              )}
            </Show>

            <div class="mt-2 flex gap-2">
              <input
                type="text"
                aria-label={t("context.newTenantLabel")}
                placeholder={t("context.newTenantLabel")}
                value={newTenant()}
                onInput={(event) => setNewTenant(event.currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    void createTenant();
                  }
                }}
                class="min-h-touch min-w-0 flex-1 rounded-token border border-line bg-surface-raised px-2 text-sm text-ink"
              />
              <Button
                variant="secondary"
                disabled={busy() || !newTenant().trim()}
                onClick={() => void createTenant()}
              >
                {t("action.create")}
              </Button>
            </div>

            <Show when={tenantId()}>
              <p class="mt-3 px-1 py-1 text-xs font-medium uppercase tracking-wide text-ink-muted">
                {t("context.store")}
              </p>
              <Show
                when={stores()}
                fallback={
                  <p class="px-1 py-1 text-sm text-ink-muted">
                    {busy() ? t("common.loading") : t("context.chooseTenantFirst")}
                  </p>
                }
              >
                {(loaded) => (
                  <Show
                    when={loaded().length > 0}
                    fallback={
                      <p class="px-1 py-1 text-sm text-ink-muted">{t("context.noStores")}</p>
                    }
                  >
                    <input
                      type="text"
                      aria-label={t("context.search")}
                      placeholder={t("context.search")}
                      value={storeSearch()}
                      onInput={(event) => setStoreSearch(event.currentTarget.value)}
                      class="mb-1 min-h-touch w-full rounded-token border border-line bg-surface-raised px-2 text-sm text-ink"
                    />
                    <ul>
                      <For each={filterList(loaded(), storeSearch())}>
                        {(store) => (
                          <li>
                            <button
                              type="button"
                              onClick={() => chooseStore(store)}
                              class={`flex w-full flex-col rounded-token px-2 py-1 text-start transition-colors hover:bg-surface-raised ${
                                store.store_id === storeId() ? "bg-surface-raised" : ""
                              }`}
                            >
                              <span class="text-sm text-ink">{store.name}</span>
                              <span class="font-mono text-xs text-ink-muted">{store.store_id}</span>
                            </button>
                          </li>
                        )}
                      </For>
                    </ul>
                    <Show when={filterList(loaded(), storeSearch()).length === 0}>
                      <p class="px-1 py-1 text-sm text-ink-muted">{t("context.noMatch")}</p>
                    </Show>
                  </Show>
                )}
              </Show>
            </Show>
          </div>
        </div>
      </Show>
    </div>
  );
}
