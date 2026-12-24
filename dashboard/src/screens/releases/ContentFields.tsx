// What a release carries (UX Phase 5, ux-hq #9): the node kinds as toggles, the menu when the menu
// is chosen, and the store a copied setting is taken from (`lib/release-nodes.ts`). Shared by the
// new release and the schedule of a saved draft, so both say the same thing the same way.

import { For, Show } from "solid-js";

import { t } from "../../i18n";
import { chosenKinds, NODE_KINDS } from "../../lib/release-nodes";
import { ComboboxField } from "../../components/ui";

type Option = { value: string; label: string; keywords?: string[] };

export function ContentFields(props: {
  nodes: readonly string[];
  setNodes: (nodes: string[]) => void;
  menuId: string;
  setMenuId: (menuId: string) => void;
  sourceStore: string;
  setSourceStore: (store: string) => void;
  menus: readonly Option[];
  stores: readonly Option[];
}) {
  const toggleNode = (key: string) =>
    props.setNodes(
      props.nodes.includes(key)
        ? props.nodes.filter((node) => node !== key)
        : [...props.nodes, key],
    );
  const kinds = () => chosenKinds(props.nodes);
  return (
    <div class="flex flex-col gap-3">
      <div role="group" aria-label={t("releases.nodes")} class="flex flex-col gap-1">
        <span class="text-sm font-medium text-ink">{t("releases.nodes")}</span>
        <div class="flex flex-wrap gap-2">
          <For each={NODE_KINDS}>
            {(kind) => (
              <button
                type="button"
                role="checkbox"
                aria-checked={props.nodes.includes(kind.key)}
                data-step="toggleNode"
                data-step-value={kind.key}
                class={`min-h-touch rounded-token border px-3 text-sm ${
                  props.nodes.includes(kind.key)
                    ? "border-accent bg-accent text-on-accent"
                    : "border-line text-ink"
                }`}
                onClick={() => toggleNode(kind.key)}
              >
                {t(kind.label)}
              </button>
            )}
          </For>
        </div>
        <p class="text-sm text-ink-muted">{t("releases.nodesHint")}</p>
      </div>
      <Show when={kinds().some((kind) => kind.source === "menu")}>
        <ComboboxField
          data-step="setMenuId"
          label={t("releases.menu")}
          value={props.menuId}
          options={props.menus}
          onChange={(menuId) => props.setMenuId(menuId)}
          placeholder={t("releases.pickAMenu")}
          searchLabel={t("releases.searchMenus")}
          emptyLabel={t("picker.noMatch")}
          hint={t("releases.menuHint")}
        />
      </Show>
      <Show when={kinds().some((kind) => kind.source === "copy")}>
        <ComboboxField
          label={t("storeGroups.copyFrom")}
          value={props.sourceStore}
          options={props.stores}
          onChange={(store) => props.setSourceStore(store)}
          placeholder={t("storeGroups.pickASource")}
          searchLabel={t("storeGroups.searchStores")}
          emptyLabel={t("picker.noMatch")}
          hint={t("releases.copyFromHint")}
        />
      </Show>
      <For each={kinds().filter((kind) => kind.caution !== undefined)}>
        {(kind) => (
          // A notice, not a failure: the operator may well mean it.
          <div
            role="status"
            class="rounded-token border border-line bg-surface-raised px-3 py-2 text-sm text-ink"
          >
            {kind.caution ? t(kind.caution) : ""}
          </div>
        )}
      </For>
    </div>
  );
}
