// Keys (ADR-0280): the Owner sees the deployment's own keys by fingerprint, how each is kept and how
// it is rotated. Never a value: the server lists fingerprints only. Every key was generated on the
// deployer's own host; this screen is where the Owner checks them and finds the rotation command.

import { Show } from "solid-js";

import { type KeyView, listKeys } from "../api/keys";
import { type MessageKey, t } from "../i18n";
import {
    Banner,
    Card,
    PageHeader,
    Skeleton,
    StatusBadge,
} from "../components/ui";
import {
    type Column,
    CLIENT_PAGE_SIZE,
    DataTable,
    EmptyState,
} from "../components/kit";
import { createAdminResource, failureOf } from "../lib/resource";

/** The words for how a key is kept, by the server's enum value. */
export const KEPT_IN_LABEL: Record<KeyView["kept_in"], MessageKey> = {
    KEY_KEPT_IN_BUNDLE: "keys.keptIn.bundle",
    KEY_KEPT_IN_BUNDLE_AND_RECEIVER: "keys.keptIn.bundleAndReceiver",
    KEY_KEPT_IN_SINGLE_USE: "keys.keptIn.singleUse",
};

/**
 * What a key's row adds beyond its command, by register number. K21, the store-LAN root
 * (ADR-0281 decision 7), has no rotation command yet: rotating it means a second root trusted beside
 * the first until every device has the new one, which is a follow-up.
 */
export const ROTATION_NOTE: Partial<Record<string, MessageKey>> = {
    K21: "keys.rotation.storeLanRoot",
};

/** "Every N days" or "When needed", for a key's rotation period. */
export function rotationLabel(days: number | null): string {
    return days === null
        ? t("keys.rotation.onNeed")
        : t("keys.rotation.every", { days });
}

export function Keys() {
    const keys = createAdminResource(() => listKeys());

    const columns = (): Column<KeyView>[] => [
        {
            key: "key",
            header: t("keys.key"),
            sortValue: (row) => row.register_id,
            cell: (row) => (
                <div class="flex flex-col">
                    <span class="font-medium">{row.register_id}</span>
                    <code class="text-xs text-ink-muted">{row.name}</code>
                </div>
            ),
        },
        {
            key: "fingerprint",
            header: t("keys.fingerprint"),
            cell: (row) => (
                <Show
                    when={row.fingerprint}
                    fallback={
                        <StatusBadge tone="neutral" label={t("keys.notSet")} />
                    }
                >
                    {(fingerprint) => (
                        <code class="text-sm">{fingerprint()}</code>
                    )}
                </Show>
            ),
        },
        {
            key: "keptIn",
            header: t("keys.keptInHeader"),
            cell: (row) => <span>{t(KEPT_IN_LABEL[row.kept_in])}</span>,
        },
        {
            key: "rotation",
            header: t("keys.rotationHeader"),
            cell: (row) => (
                <div class="flex flex-col">
                    <span>{rotationLabel(row.rotation_days)}</span>
                    <Show when={row.rotation_command}>
                        {(command) => (
                            <code class="text-xs text-ink-muted">
                                {command()}
                            </code>
                        )}
                    </Show>
                    <Show when={ROTATION_NOTE[row.register_id]}>
                        {(note) => (
                            <span class="text-xs text-ink-muted">
                                {t(note())}
                            </span>
                        )}
                    </Show>
                </div>
            ),
        },
    ];

    return (
        <div>
            <PageHeader
                title={t("keys.title")}
                description={t("keys.description")}
            />
            <p class="mb-4 text-sm text-ink-muted">{t("keys.bundleHint")}</p>
            <Card title={t("keys.list")}>
                <Show when={failureOf(keys)}>
                    {(message) => <Banner tone="danger" message={message()} />}
                </Show>
                <Show
                    when={keys.value()}
                    fallback={<Skeleton label={t("common.loading")} rows={6} />}
                >
                    {(view) => (
                        <DataTable
                            columns={columns()}
                            rows={view().keys}
                            pageSize={CLIENT_PAGE_SIZE}
                            empty={<EmptyState title={t("keys.notSet")} />}
                        />
                    )}
                </Show>
            </Card>
        </div>
    );
}
