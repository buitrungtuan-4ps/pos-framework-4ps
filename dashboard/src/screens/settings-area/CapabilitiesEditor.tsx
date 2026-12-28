// The "Features" group's editor (step 4.3; ADR-0331 decision 8): the capability form, saved as the
// store's draft of `capabilities` with `publish: false`. It opens on the draft's switches where there
// is one and diffs them against the store's effective config, so the change list says what Apply
// will change.
//
// Both reads are for the store in context, and the form is drawn once they have landed (again on a
// store change, so a form is never shown over another store's baseline). Once someone has flipped
// a switch, a drafts re-read does not flip it back until they save (`CapabilityCard`).
//
// The draft is shared with the QR ordering switch (step 4.9), so a save merges the form's switches
// into the flags the draft holds rather than replacing them (`lib/capability-draft.ts`).

import { Show } from "solid-js";

import { api } from "../../api/client";
import type { ConfigDraft } from "../../api/schemas";
import { Banner } from "../../components/ui";
import { t } from "../../i18n";
import { draftFlags, saveCapabilityFlags } from "../../lib/capability-draft";
import { draftOf } from "../../lib/node-groups";
import { createAdminResource, failureOf } from "../../lib/resource";
import { storeId, storeName, tenantId } from "../../state/session";
import { CapabilityCard } from "../config/CapabilityCard";

export function CapabilitiesEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  const read = createAdminResource(async (tenant, store) => {
    const [catalogue, effective] = await Promise.all([api.capabilityCatalogue(), api.effectiveConfig(tenant, store)]);
    return { catalogue, effective };
  }, { scope: "store" });
  const save = async (flags: Record<string, boolean>): Promise<string> => {
    await saveCapabilityFlags(tenantId(), storeId(), flags);
    props.onSaved();
    return t("settings.nodes.saved", { store: storeName() });
  };
  return (
    <div data-node-editor="capabilities">
      {/* Never the framework's defaults over a store that could not be read: a save sends every switch. */}
      <Show when={failureOf(read)}>
        <Banner tone="danger" message={t("settings.nodes.unread")} />
      </Show>
      <Show when={read.loading() ? null : read.value()}>
        {(value) => (
          <CapabilityCard
            catalogue={value().catalogue}
            effective={value().effective}
            seed={draftFlags(draftOf(props.drafts, "capabilities"))}
            onSubmit={save}
          />
        )}
      </Show>
    </div>
  );
}
