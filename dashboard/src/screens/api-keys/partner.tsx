// The partner half of the API keys screen (ADR-0287): who holds a key, where it may be used from,
// rotating it with an overlap, and the link to the partners' API reference. Its own module so the
// screen stays inside its size baseline, and because none of it is about scopes or stores.

import { createSignal } from "solid-js";

import { rotateApiKey } from "../../api/partner-keys";
import type { ApiKeySummary } from "../../api/schemas";
import { Button, SelectField, TextArea, TextField } from "../../components/ui";
import { type Column, Modal } from "../../components/kit";
import { toast } from "../../components/Toast";
import { t } from "../../i18n";
import { useEntityCrud } from "../../lib/entity-crud";

// How long a rotated key keeps working, offered as choices rather than a free number: none (a leak),
// an hour, a day (the default), three days, a week (the most the cloud accepts).
const OVERLAPS: readonly number[] = [0, 1, 24, 72, 168];

/** One network per line or comma; blank lines dropped. The cloud checks and canonicalises each. */
export function networksOf(text: string): string[] {
  return text
    .split(/[\n,]/)
    .map((entry) => entry.trim())
    .filter((entry) => entry !== "");
}

/** The partner and network inputs of the issue form. */
export function PartnerFields(props: {
  label: string;
  onLabel: (value: string) => void;
  networks: string;
  onNetworks: (value: string) => void;
}) {
  return (
    <>
      <TextField
        label={t("apiKeys.partnerLabel")}
        value={props.label}
        onInput={props.onLabel}
        hint={t("apiKeys.partnerHint")}
      />
      <TextArea
        label={t("apiKeys.networksLabel")}
        value={props.networks}
        onInput={props.onNetworks}
        rows={3}
        placeholder="203.0.113.0/24"
        hint={t("apiKeys.networksHint")}
      />
    </>
  );
}

/** The issue form's partner state: the two inputs, whether the partner is missing, and the value. */
export function usePartnerFields() {
  const [label, setLabel] = createSignal("");
  const [networks, setNetworks] = createSignal("");
  return {
    reset: () => {
      setLabel("");
      setNetworks("");
    },
    missing: () => label().trim() === "",
    dirty: () => label() !== "" || networks() !== "",
    value: () => ({ label: label().trim(), allowedNetworks: networksOf(networks()) }),
    fields: () => (
      <PartnerFields label={label()} onLabel={setLabel} networks={networks()} onNetworks={setNetworks} />
    ),
  };
}

/** The table column naming the partner, with the networks underneath. */
export function partnerColumn(): Column<ApiKeySummary> {
  const networks = (row: ApiKeySummary) =>
    row.allowed_networks.length === 0 ? t("apiKeys.anyAddress") : row.allowed_networks.join(", ");
  return {
    key: "partner",
    header: t("apiKeys.partner"),
    cell: (row) => (
      <span class="flex flex-col">
        <span class="text-ink">{row.label ?? t("apiKeys.noPartner")}</span>
        <span class="text-sm text-ink-muted">{networks(row)}</span>
      </span>
    ),
    sortValue: (row) => row.label ?? "",
  };
}

/** The partners' reference page, served by the cloud itself at `/v1/docs`. */
export function ReferenceLink() {
  return (
    <a class="text-sm text-accent underline" href="/v1/docs" target="_blank" rel="noopener noreferrer">
      {t("apiKeys.reference")}
    </a>
  );
}

/**
 * Rotation: a Rotate button per row and the dialog that picks the overlap. `onToken` receives the
 * replacement's token, which the screen shows once in the same dialog as a new key's.
 */
export function useRotation(onToken: (token: string) => void, onDone: () => void) {
  const rotation = useEntityCrud<ApiKeySummary>();
  const [overlap, setOverlap] = createSignal("24");

  const rotate = () => {
    const key = rotation.subject();
    if (!key) {
      return;
    }
    void rotation
      .run(async () => onToken((await rotateApiKey(key.id, Number(overlap()))).token))
      .then((rotated) => {
        if (rotated) {
          toast.ok(t("apiKeys.rotated"));
          onDone();
        } else {
          toast.error(rotation.error());
        }
      });
  };

  const openRotation = (row: ApiKeySummary) => {
    setOverlap("24");
    rotation.confirm(row);
  };

  const button = (row: ApiKeySummary) => (
    <Button
      variant="ghost"
      data-step="openRotation"
      disabled={rotation.saving()}
      onClick={() => openRotation(row)}
    >
      {t("apiKeys.rotate")}
    </Button>
  );

  const dialog = () => (
    <Modal
      open={rotation.mode() === "confirming"}
      title={t("apiKeys.rotateTitle")}
      closeLabel={t("action.close")}
      onClose={rotation.close}
      footer={
        <div class="flex justify-end gap-2">
          <Button variant="ghost" onClick={rotation.close}>
            {t("action.cancel")}
          </Button>
          <Button data-step="rotate" disabled={rotation.saving()} onClick={rotate}>
            {t("apiKeys.rotate")}
          </Button>
        </div>
      }
    >
      <p class="mb-3 text-sm text-ink">{t("apiKeys.rotateMessage")}</p>
      <SelectField
        label={t("apiKeys.overlapLabel")}
        value={overlap()}
        options={OVERLAPS.map((hours) => ({
          value: String(hours),
          label: hours === 0 ? t("apiKeys.overlapNone") : t("apiKeys.overlapHours", { hours }),
        }))}
        onChange={setOverlap}
      />
    </Modal>
  );

  return { button, dialog };
}
