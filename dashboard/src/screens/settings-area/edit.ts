// What the Settings area needs to edit (UI standard v2, step 4.2; ADR-0323 decisions 1, 5 and 6):
// the place the pending-changes bar's "Áp dụng cho" names, the save and the revert, both without
// publishing. Only a role that sees the bar edits here: the bar is the area's one scope picker, and
// «Xem & áp dụng» in it is where a saved change is made live.
//
// While the area is open the bar offers only the levels the register's settings take, as Shared
// settings does. A save or a revert bumps `pendingRevision`, so the bar and the area read again.

import { createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";

import { api } from "../../api/client";
import { saveSetting, unsaveSetting } from "../../api/settings-save";
import type { SettingDefinition } from "../../api/schemas";
import type { SettingScope } from "../../api/types";
import type { ReviewNames } from "../../components/pending/SettingsReview";
import { toast } from "../../components/Toast";
import { t } from "../../i18n";
import {
  applyScope,
  mayApplyScope,
  notePendingChange,
  pendingRevision,
  setOfferedLevels,
} from "../../lib/apply-scope";
import { apiMessage } from "../../lib/errors";
import type { PendingSetting, SettingValue } from "../../lib/pending-settings";
import { createAdminResource } from "../../lib/resource";
import { countryName } from "../../lib/setting-source";
import { barLevels, placeOf, scopeLevels } from "../../lib/setting-scopes";
import { settingLabel } from "../../lib/settings-area";
import { type EditPlace, revertSetting } from "../../lib/settings-edit";
import { storeId, storeName, tenantId } from "../../state/session";

/** The area's editing, for a role that may: `null` for every other role. */
export type AreaEdit = {
  /** Where a save lands, or `null` until the bar names a place (a store, a brand, …). */
  readonly place: () => EditPlace | null;
  /** That place in words, for an editor's label. */
  readonly target: () => string;
  readonly busy: () => boolean;
  /** Saves without publishing, and answers whether it was saved. */
  readonly save: (setting: SettingDefinition, value: SettingValue, confirmed: readonly [] | readonly [true]) => Promise<boolean>;
  /** Makes the store in context resolve to what it runs again (`revertSetting`). */
  readonly revert: (change: PendingSetting) => void;
  /** The names a saved value's place is said by. */
  readonly names: ReviewNames;
};

/**
 * The area's editing. `catalogue` is the register the area read, `refetch` re-reads the area; it is
 * called when anything saved or applied may have changed what is pending.
 */
export function createAreaEdit(catalogue: () => readonly SettingDefinition[], refetch: () => Promise<void>): AreaEdit {
  const namesRead = createAdminResource(
    async (tenant) => {
      const [brands, groups] = await Promise.all([api.listBrands(tenant), api.listStoreGroups(tenant)]);
      return { brands, groups };
    },
    { scope: "tenant" },
  );
  const [busy, setBusy] = createSignal(false);
  const levels = createMemo(() => scopeLevels(catalogue()), [], { equals: (a, b) => a.join() === b.join() });
  createEffect(() => setOfferedLevels(mayApplyScope() && levels().length > 0 ? barLevels(levels()) : null));
  onCleanup(() => setOfferedLevels(null));
  let seen = untrack(pendingRevision);
  createEffect(() => {
    const now = pendingRevision();
    if (now !== seen) {
      seen = now;
      untrack(() => void refetch());
    }
  });

  const place = (): EditPlace | null => {
    const { kind, target } = placeOf(applyScope(), storeId());
    if (kind === "SETTING_SCOPE_TENANT") {
      return { scope: kind, scopeId: tenantId() };
    }
    return target ? { scope: kind, scopeId: target } : null;
  };
  const target = (): string => {
    const at = place();
    const named = (scope: SettingScope, id: string) => {
      switch (scope) {
        case "SETTING_SCOPE_TENANT":
          return t("settings.target.tenant");
        case "SETTING_SCOPE_BRAND":
          return nameOf("brand", id);
        case "SETTING_SCOPE_COUNTRY":
          return countryName(id);
        case "SETTING_SCOPE_STORE_GROUP":
          return nameOf("group", id);
        default:
          return storeName();
      }
    };
    return at === null ? "" : named(at.scope, at.scopeId);
  };
  const run = async (work: () => Promise<unknown>, done: string): Promise<boolean> => {
    setBusy(true);
    try {
      await work();
      toast.ok(done);
      return true;
    } catch (caught) {
      toast.error(apiMessage(caught));
      return false;
    } finally {
      setBusy(false);
      notePendingChange();
    }
  };
  const names: ReviewNames = {
    store: (id) => (id.toUpperCase() === storeId().toUpperCase() ? storeName() : id),
    brand: (id) => nameOf("brand", id),
    group: (id) => nameOf("group", id),
  };
  function nameOf(kind: "brand" | "group", id: string): string {
    const read = namesRead.value();
    return (kind === "brand" ? read?.brands.find((row) => row.brand_id === id)?.name : read?.groups.find((row) => row.group_id === id)?.name) ?? id;
  }
  return {
    names,
    place,
    target,
    busy,
    save: async (setting, value, confirmed) => {
      const at = place();
      if (at === null) {
        return false;
      }
      const tenant = tenantId();
      return run(
        () => saveSetting(tenant, setting.setting_key, at.scope, at.scopeId, value, ...confirmed),
        t("settings.area.savedNotApplied", { setting: settingLabel(setting) }),
      );
    },
    revert: (change) => {
      const at = place();
      const tenant = tenantId();
      const store = storeId();
      void run(
        () => revertSetting({ saveSetting, unsaveSetting, effectiveSettings: api.effectiveSettings }, tenant, store, change.setting, change.slot, at ?? { scope: "SETTING_SCOPE_STORE", scopeId: store }, change.before),
        t("settings.area.reverted", { setting: settingLabel(change.setting) }),
      );
    },
  };
}
