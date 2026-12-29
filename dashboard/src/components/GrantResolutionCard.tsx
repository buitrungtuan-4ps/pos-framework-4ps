// "How grants combine" on People (ADR-0296): the rule the chain runs, the preview of who would hold
// less at which store under the other rule, and the explicit switch, both ways.
//
// UNION, the default, adds up every grant that reaches a store; MOST_SPECIFIC keeps each person's
// grants at the most specific scope only. The switch sends the preview's digest, so nobody switches
// on a list that changed since it was read: the cloud refuses a stale one `409`, and the card then
// reads the preview again. The preview names staff codes and stores, never a name (ADR-0070).

import { createEffect, createSignal, on, Show } from "solid-js";

import { api, ApiError } from "../api/client";
import {
  grantResolution,
  type GrantResolutionLoss,
  type GrantResolutionPreview,
  MOST_SPECIFIC,
  previewGrantResolution,
  setGrantResolution,
  UNION,
} from "../api/grant-resolution";
import type { PermissionsPublishReport } from "../api/schemas";
import { t, tFromServer, type MessageKey } from "../i18n";
import { apiMessage } from "../lib/errors";
import { CLIENT_PAGE_SIZE, type Column, ConfirmDialog, DataTable, EmptyState } from "./kit";
import { toast } from "./Toast";
import { Banner, Button, Card, Skeleton } from "./ui";
import { chainStores } from "../lib/registry";

const RULE_WORDS: Readonly<Record<string, MessageKey>> = {
  [UNION]: "grantRule.union",
  [MOST_SPECIFIC]: "grantRule.mostSpecific",
};

/** A rule's words, or its token for one this console does not know. An unset rule is UNION's. */
const ruleName = (rule: string) => {
  const key = RULE_WORDS[rule === "GRANT_RESOLUTION_UNSPECIFIED" ? UNION : rule];
  return key ? t(key) : rule;
};

const labels = (ids: readonly string[]) => ids.map((id) => tFromServer(`permission.${id}`, id)).join(", ");

const ceiling = (minor: number | undefined) => (minor === undefined ? t("grantRule.noCeiling") : String(minor));

interface Read {
  readonly rule: string;
  readonly preview: GrantResolutionPreview;
  readonly stores: ReadonlyMap<string, string>;
}

async function readAll(tenant: string): Promise<Read> {
  const rule = (await grantResolution(tenant)).grant_resolution;
  const target = rule === MOST_SPECIFIC ? UNION : MOST_SPECIFIC;
  const [preview, stores] = await Promise.all([previewGrantResolution(tenant, target), chainStores(api, tenant)]);
  return { rule, preview, stores: new Map(stores.map((store) => [store.store_id.toUpperCase(), store.name])) };
}

/** Who would lose what, at which store: one row per person and store. */
function Losses(props: { read: Read }) {
  const columns: Column<GrantResolutionLoss>[] = [
    { key: "code", header: t("grantRule.staffCode"), cell: (row) => <span>{row.employee_code}</span> },
    {
      key: "store",
      header: t("grantRule.store"),
      cell: (row) => <span>{props.read.stores.get(row.store_id.toUpperCase()) ?? row.store_id}</span>,
    },
    { key: "lost", header: t("grantRule.lost"), cell: (row) => <span>{labels(row.permissions_lost)}</span> },
    {
      key: "approval",
      header: t("grantRule.approvalLost"),
      cell: (row) => <span>{labels(row.permissions_with_approval_lost)}</span>,
    },
    {
      key: "ceiling",
      header: t("grantRule.ceiling"),
      cell: (row) => (
        <Show when={row.discount_ceiling_minor_before !== undefined || row.discount_ceiling_minor_after !== undefined}>
          <span>{`${ceiling(row.discount_ceiling_minor_before)} → ${ceiling(row.discount_ceiling_minor_after)}`}</span>
        </Show>
      ),
    },
  ];
  return (
    <DataTable
      columns={columns}
      rows={props.read.preview.losses}
      pageSize={CLIENT_PAGE_SIZE}
      empty={<EmptyState title={t("grantRule.nobodyLoses")} />}
    />
  );
}

/** The card. `onPublished` hears how a switch reached each open store. */
export function GrantResolutionCard(props: {
  tenant: string;
  canManage: boolean;
  onPublished: (report: PermissionsPublishReport) => void;
}) {
  const [read, setRead] = createSignal<Read | null>(null);
  const [error, setError] = createSignal("");
  const [confirming, setConfirming] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [reloads, setReloads] = createSignal(0);
  createEffect(
    on(
      () => [props.tenant, reloads()] as const,
      ([tenant]) => {
        setRead(null);
        if (!tenant) return;
        setError("");
        readAll(tenant).then(setRead, (caught: unknown) => setError(apiMessage(caught)));
      },
    ),
  );
  const impact = (preview: GrantResolutionPreview) =>
    t("grantRule.impact", { people: preview.people_affected, stores: preview.stores_affected });

  const doSwitch = async () => {
    const current = read();
    if (!current) return;
    setBusy(true);
    let refusal = "";
    try {
      const done = await setGrantResolution(props.tenant, current.preview.target, current.preview.preview_digest);
      props.onPublished(done);
      toast.ok(t("grantRule.switched", { rule: ruleName(done.grant_resolution) }));
    } catch (caught) {
      // A stale preview is "the list changed": read it again rather than retry on the old one.
      refusal = caught instanceof ApiError && caught.status === 409 ? t("grantRule.stale") : apiMessage(caught);
    }
    setBusy(false);
    setConfirming(false);
    // Read again either way, then say why the switch did not happen, over the fresh list.
    setReloads((count) => count + 1);
    setError(refusal);
  };

  return (
    <Card title={t("grantRule.title")}>
      <div class="flex flex-col gap-3">
        <p class="text-sm text-ink-muted">{t("grantRule.hint")}</p>
        <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <Show when={read()} fallback={<Show when={!error()}><Skeleton label={t("common.loading")} rows={2} /></Show>}>
          {(loaded) => (
            <>
              <p class="text-sm text-ink">{t("grantRule.current", { rule: ruleName(loaded().rule) })}</p>
              <p class="text-sm font-semibold text-ink">
                {t("grantRule.ifSwitched", { rule: ruleName(loaded().preview.target) })} {impact(loaded().preview)}
              </p>
              <Losses read={loaded()} />
              <Show when={loaded().preview.truncated}>
                <p class="text-sm text-ink-muted">{t("grantRule.truncated")}</p>
              </Show>
              <div class="flex flex-wrap gap-2">
                <Button variant="secondary" disabled={busy()} onClick={() => setReloads((count) => count + 1)}>
                  {t("grantRule.readAgain")}
                </Button>
                <Show when={props.canManage} fallback={<p class="text-sm text-ink-muted">{t("grantRule.readOnly")}</p>}>
                  <Button disabled={busy()} onClick={() => setConfirming(true)}>
                    {t("grantRule.switchTo", { rule: ruleName(loaded().preview.target) })}
                  </Button>
                </Show>
              </div>
              <ConfirmDialog
                open={confirming()}
                title={t("grantRule.confirmTitle", { rule: ruleName(loaded().preview.target) })}
                message={`${impact(loaded().preview)} ${t("grantRule.confirmMessage")}`}
                confirmLabel={t("grantRule.switchTo", { rule: ruleName(loaded().preview.target) })}
                cancelLabel={t("action.cancel")}
                closeLabel={t("action.close")}
                danger={loaded().preview.people_affected > 0}
                busy={busy()}
                onConfirm={() => void doSwitch()}
                onCancel={() => setConfirming(false)}
              />
            </>
          )}
        </Show>
      </div>
    </Card>
  );
}
