// HTTPS on the store LAN on the Devices screen (ADR-0281 decisions 3 and 5).
//
// The root's short fingerprint is the one a person reads off a till's "Trust this store" step and
// compares here before installing the certificate, so it leads the card, large. Below it, each
// store's `store_lan_tls` mode and how many of its devices still use HTTP: the number that says
// whether a store can move from `OFFERED` to `REQUIRED` without stranding a till. A store whose
// server has not reported counts says so rather than showing a zero it never sent.

import { Show } from "solid-js";

import { type StoreLanTlsMode, type StoreLanTlsStore, readStoreLanTls } from "../../api/store-lan-tls";
import { api } from "../../api/client";
import { type MessageKey, t } from "../../i18n";
import { formatCount, formatInstant } from "../../lib/format";
import { createAdminResource, failureOf } from "../../lib/resource";
import { Banner, Card, Skeleton, StatusBadge } from "../../components/ui";
import { type Column, DataTable, EmptyState } from "../../components/kit";
import { chainStores } from "../../lib/registry";

/** The words for each mode. An unknown or unspecified mode is `OFF`, as the store server reads it. */
export const MODE_LABEL: Record<StoreLanTlsMode, MessageKey> = {
    STORE_LAN_TLS_MODE_UNSPECIFIED: "devices.storeLan.mode.off",
    STORE_LAN_TLS_MODE_OFF: "devices.storeLan.mode.off",
    STORE_LAN_TLS_MODE_OFFERED: "devices.storeLan.mode.offered",
    STORE_LAN_TLS_MODE_REQUIRED: "devices.storeLan.mode.required",
};

export function modeLabel(mode: string): string {
    return t(MODE_LABEL[mode as StoreLanTlsMode] ?? "devices.storeLan.mode.off");
}

/** What the HTTP column says: a count once the store has reported, "not reported" before. */
export function httpDevicesLabel(row: StoreLanTlsStore): string {
    return row.device_counts_reported_time === null
        ? t("devices.storeLan.notReported")
        : formatCount(row.http_device_count);
}

type Row = StoreLanTlsStore & { store_name: string };

async function readAll(tenantId: string) {
    const [view, stores] = await Promise.all([readStoreLanTls(tenantId), chainStores(api, tenantId)]);
    const names = new Map(stores.map((store) => [store.store_id, store.name]));
    const rows: Row[] = view.stores.map((row) => ({
        ...row,
        store_name: names.get(row.store_id) ?? row.store_id,
    }));
    return { root: view.root, rows };
}

const columns = (): Column<Row>[] => [
    {
        key: "store",
        header: t("devices.storeLan.store"),
        sortValue: (row) => row.store_name,
        cell: (row) => <span>{row.store_name}</span>,
    },
    {
        key: "mode",
        header: t("devices.storeLan.modeHeader"),
        sortValue: (row) => modeLabel(row.mode),
        cell: (row) => (
            <StatusBadge
                tone={row.mode === "STORE_LAN_TLS_MODE_REQUIRED" ? "active" : "neutral"}
                label={modeLabel(row.mode)}
            />
        ),
    },
    {
        key: "http",
        header: t("devices.storeLan.httpDevices"),
        sortValue: (row) => (row.device_counts_reported_time === null ? -1 : row.http_device_count),
        cell: (row) => <span data-testid="store-lan-http">{httpDevicesLabel(row)}</span>,
    },
    {
        key: "intermediate",
        header: t("devices.storeLan.intermediate"),
        sortValue: (row) => row.intermediate_expiry_time ?? 0,
        cell: (row) => (
            <span>
                {row.intermediate_expiry_time === null
                    ? t("devices.storeLan.noIntermediate")
                    : formatInstant(row.intermediate_expiry_time)}
            </span>
        ),
    },
];

export function StoreLanCard() {
    const standing = createAdminResource((tenantId) => readAll(tenantId), { scope: "tenant" });
    return (
        <Card title={t("devices.storeLan.title")}>
            <Show when={failureOf(standing)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
            <Show when={standing.value()} fallback={<Skeleton label={t("common.loading")} rows={3} />}>
                {(loaded) => (
                    <>
                        <p class="text-sm text-ink-muted">{t("devices.storeLan.rootHint")}</p>
                        <Show
                            when={loaded().root}
                            fallback={<p class="mt-2 text-sm">{t("devices.storeLan.noRoot")}</p>}
                        >
                            {(root) => (
                                <div class="mt-2">
                                    <code id="store-lan-fingerprint" class="text-xl font-semibold tracking-wide">
                                        {root().fingerprint}
                                    </code>
                                    <details class="mt-1 text-xs text-ink-muted">
                                        <summary>{t("devices.storeLan.fullFingerprint")}</summary>
                                        <code class="break-all">{root().fingerprint_sha256}</code>
                                    </details>
                                </div>
                            )}
                        </Show>
                        <div class="mt-4">
                            <DataTable
                                columns={columns()}
                                rows={loaded().rows}
                                pageSize={12}
                                empty={<EmptyState title={t("devices.storeLan.noStores")} />}
                            />
                        </div>
                    </>
                )}
            </Show>
        </Card>
    );
}
