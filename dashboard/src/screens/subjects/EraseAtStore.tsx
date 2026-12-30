// Erasing what a till typed (ADR-0359): a delivery recipient, a tab's label or an invoice's buyer stays on
// its store and no event names it, so the contact names the store the order was made at.

import { createResource, createSignal } from "solid-js";

import { api } from "../../api/client";
import { t } from "../../i18n";
import { PlaceField } from "../../components/PlaceField";
import { Button, Card } from "../../components/ui";
import { chainStores } from "../../lib/registry";
import { tenantId } from "../../state/session";

export function EraseAtStore(props: { busy: boolean; onErase: (storeId: string) => void }) {
    const [stores] = createResource(tenantId, (tenant) => chainStores(api, tenant).catch(() => []));
    const [storeId, setStoreId] = createSignal("");
    return (
        <Card title={t("subjects.atOneStoreTitle")}>
            <div class="flex flex-col gap-4">
                <p class="text-sm text-ink-muted">{t("subjects.atOneStoreHelp")}</p>
                <PlaceField
                    label={t("subjects.store")}
                    value={storeId()}
                    options={(stores() ?? []).map((store) => ({ value: store.store_id, label: store.name }))}
                    placeholder={t("subjects.chooseStore")}
                    onChange={setStoreId}
                />
                <div>
                    <Button variant="danger-ghost" disabled={props.busy || storeId() === ""} onClick={() => props.onErase(storeId())}>
                        {t("subjects.eraseAtStore")}
                    </Button>
                </div>
            </div>
        </Card>
    );
}
