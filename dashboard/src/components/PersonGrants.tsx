// "Roles at a scope" on a person in People (ADR-0294 decision 2, ADR-0296): the roles an employee
// holds at the chain, a country, a store group or a store, and the form that grants another or
// revokes one. A grant carries ids only (ADR-0070), so each is named from the chain's own lists.
//
// Reading needs console.people.read, which is what opens People at all; granting and revoking need
// console.people.manage, and without it the panel lists and offers nothing. The server re-checks
// both, and its refusal is shown in its own words, "You need: <label>" for a missing permission.

import { createSignal, Show } from "solid-js";

import { api } from "../api/client";
import { createGrant, type Grant, listGrants, type NewGrant, revokeGrant } from "../api/grants";
import type { Employee, PermissionsPublishReport, RoleTemplate, StoreGroup } from "../api/schemas";
import { t } from "../i18n";
import { apiMessage } from "../lib/errors";
import { namesBy, SCOPE_KINDS, scopeKindLabel, scopeName, type ScopeNames } from "../lib/grant-scope";
import { CLIENT_PAGE_SIZE, type Column, ConfirmDialog, DataTable, Drawer, EmptyState } from "./kit";
import { toast } from "./Toast";
import { PlaceField } from "./PlaceField";
import { Banner, Button, SelectField, Skeleton } from "./ui";
import { chainStores } from "../lib/registry";

interface Places {
  readonly names: ScopeNames;
  /** The choices for each scope kind that names a place. */
  readonly options: Readonly<Record<string, readonly { value: string; label: string }[]>>;
}

async function readPlaces(tenant: string, tenantLabel: string, groups: readonly StoreGroup[]): Promise<Places> {
  // The country list only labels a scope; a console that cannot read it still lists and grants.
  const [stores, countries] = await Promise.all([chainStores(api, tenant), api.listCountries().catch(() => [])]);
  const live = <T extends { status: string }>(rows: readonly T[]) => rows.filter((row) => row.status !== "archived");
  return {
    names: {
      tenant: tenantLabel,
      countries: namesBy(countries, (row) => row.code, (row) => row.display_name),
      groups: namesBy(groups, (row) => row.group_id, (row) => row.name),
      stores: namesBy(stores, (row) => row.store_id, (row) => row.name),
    },
    options: {
      GRANT_SCOPE_COUNTRY: countries.map((row) => ({ value: row.code, label: `${row.display_name} (${row.code})` })),
      GRANT_SCOPE_STORE_GROUP: live(groups).map((row) => ({ value: row.group_id, label: row.name })),
      GRANT_SCOPE_STORE: live(stores).map((row) => ({ value: row.store_id, label: row.name })),
    },
  };
}

/** The person's grants: role, scope kind and place, each with Revoke for someone who may. */
function GrantList(props: {
  grants: readonly Grant[];
  roleName: (id: string) => string;
  where: (grant: Grant) => string;
  canManage: boolean;
  busy: boolean;
  onRevoke: (grant: Grant) => void;
}) {
  const columns: Column<Grant>[] = [
    { key: "role", header: t("grants.role"), cell: (row) => <span>{props.roleName(row.role_template_id)}</span> },
    { key: "kind", header: t("grants.scopeKind"), cell: (row) => <span>{scopeKindLabel(row.scope_kind)}</span> },
    { key: "where", header: t("grants.where"), cell: (row) => <span>{props.where(row)}</span> },
  ];
  return (
    <DataTable
      columns={columns}
      rows={props.grants}
      pageSize={CLIENT_PAGE_SIZE}
      empty={<EmptyState title={t("grants.empty")} />}
      actionsHeader={t("common.actions")}
      actions={(row) => (
        <Show when={props.canManage}>
          <Button variant="danger-ghost" disabled={props.busy} onClick={() => props.onRevoke(row)}>
            {t("grants.revoke")}
          </Button>
        </Show>
      )}
    />
  );
}

/** The add form: a role, a scope kind and, unless it is the whole chain, the place. */
function AddGrant(props: {
  roles: readonly RoleTemplate[];
  places: Places | null;
  busy: boolean;
  onAdd: (grant: NewGrant) => Promise<boolean>;
  onInvalid: () => void;
}) {
  const [role, setRole] = createSignal("");
  const [kind, setKind] = createSignal<string>("GRANT_SCOPE_STORE");
  const [place, setPlace] = createSignal("");
  const roleOptions = () =>
    props.roles.filter((row) => row.status !== "archived").map((row) => ({ value: row.role_template_id, label: row.name }));
  const add = async () => {
    const tenantWide = kind() === "GRANT_SCOPE_TENANT";
    if (!role() || (!tenantWide && !place())) return props.onInvalid();
    const grant = { role_template_id: role(), scope_kind: kind() };
    if (await props.onAdd(tenantWide ? grant : { ...grant, scope_id: place() })) {
      setRole("");
      setPlace("");
    }
  };
  return (
    <div class="flex flex-col gap-3 border-t border-line pt-4">
      <p class="text-sm font-semibold text-ink">{t("grants.add")}</p>
      <Show when={roleOptions().length === 0}>
        <p class="text-sm text-ink-muted">{t("grants.noRoles")}</p>
      </Show>
      <SelectField label={t("grants.role")} value={role()} options={roleOptions()} placeholder={t("grants.pickRole")} onChange={setRole} />
      <SelectField
        label={t("grants.scopeKind")}
        value={kind()}
        options={SCOPE_KINDS.map((value) => ({ value, label: scopeKindLabel(value) }))}
        onChange={(value) => {
          setKind(value);
          setPlace("");
        }}
      />
      <Show when={kind() !== "GRANT_SCOPE_TENANT"}>
        <PlaceField
          label={t("grants.where")}
          value={place()}
          options={props.places?.options[kind()] ?? []}
          placeholder={t("grants.pickPlace")}
          onChange={setPlace}
        />
      </Show>
      <div>
        <Button disabled={props.busy} onClick={() => void add()}>
          {t("grants.add")}
        </Button>
      </div>
    </div>
  );
}

/** The row's button and the drawer it opens. `onPublished` hears how each write reached the stores. */
export function PersonGrants(props: {
  tenant: string;
  tenantLabel: string;
  employee: Employee;
  roles: readonly RoleTemplate[];
  groups: readonly StoreGroup[];
  canManage: boolean;
  onPublished: (report: PermissionsPublishReport) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [grants, setGrants] = createSignal<Grant[] | null>(null);
  const [places, setPlaces] = createSignal<Places | null>(null);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [pendingRevoke, setPendingRevoke] = createSignal<Grant | null>(null);

  const load = async () => {
    setError("");
    try {
      const [loaded, where] = await Promise.all([
        listGrants(props.tenant, props.employee.employee_id),
        readPlaces(props.tenant, props.tenantLabel, props.groups),
      ]);
      setGrants(loaded);
      setPlaces(where);
    } catch (caught) {
      setError(apiMessage(caught));
      setGrants([]);
    }
  };
  const openPanel = () => {
    setGrants(null);
    setOpen(true);
    void load();
  };

  const roleName = (id: string) => props.roles.find((row) => row.role_template_id === id)?.name ?? id;
  const where = (grant: Grant) => {
    const loaded = places();
    return loaded ? scopeName(grant, loaded.names) : (grant.scope_id ?? "");
  };

  /** Runs a write, reports how it reached the stores, and reads the grants again. */
  const write = async (run: () => Promise<PermissionsPublishReport>, done: string) => {
    setBusy(true);
    setError("");
    try {
      props.onPublished(await run());
      toast.ok(done);
      await load();
      return true;
    } catch (caught) {
      setError(apiMessage(caught));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const add = (grant: NewGrant) =>
    write(() => createGrant(props.tenant, props.employee.employee_id, grant), t("grants.added"));
  const revoke = async () => {
    const grant = pendingRevoke();
    if (grant && (await write(() => revokeGrant(props.tenant, grant.grant_id), t("grants.revoked")))) {
      setPendingRevoke(null);
    }
  };
  const revokeMessage = () => {
    const grant = pendingRevoke();
    return grant ? t("grants.revokeMessage", { role: roleName(grant.role_template_id), where: where(grant) }) : "";
  };

  return (
    <>
      <Button variant="secondary" onClick={openPanel}>
        {t("grants.open")}
      </Button>
      <Drawer open={open()} title={t("grants.title", { name: props.employee.name })} closeLabel={t("action.close")} onClose={() => setOpen(false)} asks={false}>
        <div class="flex flex-col gap-4">
          <p class="text-sm text-ink-muted">{t("grants.hint")}</p>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={grants()} fallback={<Skeleton label={t("common.loading")} rows={3} />}>
            {(loaded) => (
              <GrantList grants={loaded()} roleName={roleName} where={where} canManage={props.canManage} busy={busy()} onRevoke={setPendingRevoke} />
            )}
          </Show>
          <Show when={props.canManage} fallback={<p class="text-sm text-ink-muted">{t("grants.readOnly")}</p>}>
            <AddGrant roles={props.roles} places={places()} busy={busy()} onAdd={add} onInvalid={() => setError(t("grants.needBoth"))} />
          </Show>
        </div>
      </Drawer>
      <ConfirmDialog
        open={pendingRevoke() !== null}
        title={t("grants.revokeTitle")}
        message={revokeMessage()}
        confirmLabel={t("grants.revoke")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        danger
        busy={busy()}
        onConfirm={() => void revoke()}
        onCancel={() => setPendingRevoke(null)}
      />
    </>
  );
}
