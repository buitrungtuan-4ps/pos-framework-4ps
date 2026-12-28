// The Channels & payments screen (ADR-0080, Track M7): what is left of it since the Settings area
// took its four draft nodes (UI standard v2 step 4.9). The sales channels, the payment methods, the
// QR ordering limits and the delivery app policies are edited in Settings, where each is saved as a
// draft and applied (ADR-0331 decision 8); this screen links to each group and keeps the two cards
// that are not draft nodes.
//
// QR ordering is one switch (ADR-0160 decision 5), the capability flag `qr_ordering_enabled`. The
// cloud's guest intake and the edge read it, and the cloud makes `qr.enabled` and the QR sales
// channel follow it on every publish of the switch, the `qr` node or the channel list. So the
// Settings area's QR forms never offer `qr.enabled`, and its channel list shows the QR channel
// rather than offering it. The capability form leaves the switch out (`lib/capability-form.ts`), so
// it is published here.
//
// The other card is `origins` (ADR-0111): which other origins that store's edge answers. It is a
// *channel* question in every sense that matters — a native shell or a second front-end is a way
// orders reach the box. The serving origin is never listed and never needs to be: the edge compares
// it against the request's own Host, so a store that publishes nothing keeps serving its own UI.
//
// Each card is primed from its own read, and a read that fails, or answers a shape this screen does
// not author, takes down that card alone: it says so in plain words and will not publish, while the
// other card still shows what the store runs.

import { createEffect, createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { QR_ORDERING_SWITCH, type Json } from "../api/types";
import { type MessageKey, t } from "../i18n";
import { describePublish, previewNode } from "../lib/publish-copy";
import { usePublishedNodes } from "../lib/published";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, storeName, tenantId } from "../state/session";
import { Banner, Button, Card, PageHeader, SwitchField, TextField } from "../components/ui";
import { PublishBar } from "../components/kit";
import { toast } from "../components/Toast";
import { apiMessage } from "../lib/errors";
import { MovedGroups } from "./settings-area/NodeGroup";

/**
 * The most origins a store may publish, mirroring `pos_proto::origins::MAX_ORIGINS`.
 *
 * Enforced here only to stop an operator building a list the server will refuse whole; the server
 * refuses over-long and malformed lists regardless, and its refusal is the authority.
 */
const MAX_ORIGINS = 8;

/**
 * Whether a store's effective document has QR ordering on: its switch, or off when the document
 * does not set it, which is the switch's declared default (`GET /admin/capabilities`).
 */
function qrSwitchOf(document: Json | null): boolean {
  if (document !== null && typeof document === "object" && !Array.isArray(document)) {
    return (document as Record<string, Json>)[QR_ORDERING_SWITCH] === true;
  }
  return false;
}

/**
 * Whether the store's published menu prices anything for QR guests: a QR row with an item, or a
 * fallback catalog with one, which a channel without a row sells from. With neither, a guest's QR
 * order has nothing to buy, so switching QR on warns (O10).
 */
export function qrPriced(document: Json | null): boolean {
  const object = (value: Json | null | undefined): Record<string, Json> =>
    value !== null && value !== undefined && typeof value === "object" && !Array.isArray(value) ? value : {};
  const hasItems = (catalog: Json | undefined): boolean => {
    const items = object(catalog ?? null)["items"];
    return Array.isArray(items) && items.length > 0;
  };
  const menu = object(object(document)["menu"]);
  const rows = Array.isArray(menu["channels"]) ? menu["channels"] : [];
  const qrRow = rows.map((row) => object(row)).find((row) => row["sales_channel"] === "SALES_CHANNEL_QR");
  return qrRow ? hasItems(qrRow["catalog"]) : hasItems(menu["fallback"]);
}

/** The warning that QR is switched on with nothing priced for QR guests. */
function QrPriceWarning(props: { on: boolean; effective: Json | null }) {
  return (
    <Show when={props.on && !qrPriced(props.effective)}>
      <Banner tone="danger" message={t("channels.qrNoPrices")} />
    </Show>
  );
}

/** The cards this screen primes from a read of their own. */
type Card = "qrSwitch" | "origins";

/** One card's read: what it answered, `null` for a node the store does not run, or why it is unusable. */
export type CardRead<T> = { ok: true; value: T | null } | { ok: false; reason: MessageKey };

const UNREADABLE: CardRead<never> = { ok: false, reason: "channels.readFailed" };

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

/** The strings in `value` when it is an array of them, else `undefined`. */
function strings(value: unknown): string[] | undefined {
  return Array.isArray(value) && value.every((item) => typeof item === "string")
    ? [...value]
    : undefined;
}

/** A node read as `{ <field>: string[] }`, or unreadable. */
function listNode(value: unknown, field: string): CardRead<string[]> {
  if (value === null || value === undefined) {
    return { ok: true, value: null };
  }
  const list = isObject(value) ? strings(value[field]) : undefined;
  return list ? { ok: true, value: list } : UNREADABLE;
}

/** What a card's read answered, or `null` for a node the store does not run or a failed read. */
function valueOf<T>(read: CardRead<T> | undefined): T | null {
  return read?.ok ? read.value : null;
}

/** Why a card's read failed, or `null` when it did not. */
function reasonOf(read: CardRead<unknown> | undefined): MessageKey | null {
  return read && !read.ok ? read.reason : null;
}

/** Runs one card's read and shapes it; a refusal or a throw is that card's alone. */
async function settle<T>(
  read: () => Promise<unknown>,
  shape: (value: unknown) => CardRead<T>,
): Promise<CardRead<T>> {
  try {
    return shape(await read());
  } catch {
    return UNREADABLE;
  }
}

/** Every card's read for one store, each settled on its own. */
async function readCards(tenant: string, store: string) {
  const [origins, effective] = await Promise.all([
    settle(() => api.readOrigins(tenant, store), (value) => listNode(value, "allowed")),
    settle(
      () => api.effectiveConfig(tenant, store),
      (value): CardRead<Json> => ({ ok: true, value: (value ?? null) as Json | null }),
    ),
  ]);
  return { origins, qrSwitch: effective };
}

/** A card's own banner when its read failed: plain words, never the raw error. */
function UnreadBanner(props: { reason: MessageKey | null }) {
  return (
    <Show when={props.reason}>{(reason) => <Banner tone="danger" message={t(reason())} />}</Show>
  );
}

export function Channels() {
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  // The switch as the operator has set it here.
  const [qrOn, setQrOn] = createSignal(false);
  const [origins, setOrigins] = createSignal<string[]>([]);

  // The `origins` node and the effective document for QR ordering's switch, a top-level flag rather
  // than a node, read together.
  //
  // Without a store there is nothing to read: both are per-shop, so the read answers `null` rather
  // than refusing, and the forms below fall back to their defaults. That is a fact about the
  // context, not a failure, and the store gate already says so on screen.
  const nodes = createAdminResource(
    async (tenant, store) => {
      if (!store) {
        return null;
      }
      return readCards(tenant, store);
    },
    { scope: "tenant" },
  );
  const published = usePublishedNodes();

  const unread = (card: Card) => reasonOf(nodes.value()?.[card]);
  const effective = () => valueOf(nodes.value()?.qrSwitch);

  const fail = (caught: unknown) => {
    const message = apiMessage(caught);
    setError(message);
    toast.error(message);
  };

  // The editable forms, primed from the read: the resource holds what the store is running, these
  // hold what the operator has typed over it. A card whose read failed is left on its default, but
  // it shows why and will not publish.
  createEffect(() => {
    const read = nodes.value();
    setQrOn(read === null ? false : qrSwitchOf(effective()));
    // An absent node is *not* "no restriction" here: it means same-origin only, which is how every
    // store behaved before ADR-0111. So the empty list is the truth, and the card must not pre-fill
    // anything an operator did not publish.
    setOrigins(read === null ? [] : [...(valueOf(read.origins) ?? [])]);
  });

  // The switch is published as the capability flag it is. The cloud writes `qr.enabled` and the QR
  // channel with it, so the Settings area's channel list follows once this lands.
  const publishQrSwitch = async () => {
    const on = qrOn();
    setBusy(true);
    try {
      await api.publishCapabilities(tenantId(), storeId(), { [QR_ORDERING_SWITCH]: on });
      toast.ok(
        t(on ? "channels.qrSwitchPublishedOn" : "channels.qrSwitchPublishedOff", {
          store: storeName(),
        }),
      );
      await published.refresh();
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const publishOrigins = async () => {
    // Trimmed and de-blanked before the round trip: a row an operator left empty is a row they
    // abandoned, not an origin. Everything else — wildcards, `null`, a pasted URL with a path — is
    // the server's to refuse, against the very rule the edge applies, so the message the operator
    // reads is the one the edge would have logged.
    const allowed = origins()
      .map((origin) => origin.trim())
      .filter((origin) => origin.length > 0);
    setBusy(true);
    try {
      await api.publishOrigins(tenantId(), storeId(), allowed);
      setOrigins(allowed);
      toast.ok(t("channels.originsPublished", { store: storeName() }));
      await published.refresh();
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const storeGate = (body: () => unknown) => (
    <Show
      when={storeId()}
      fallback={<p class="text-sm text-ink-muted">{t("channels.needsStore")}</p>}
    >
      {body as never}
    </Show>
  );

  return (
    <div>
      <PageHeader title={t("channels.title")} description={t("channels.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          {/* Two failures, two banners: the read's refusal is not the operator's to correct. */}
      <Show when={failureOf(nodes)}>
        {(message) => <Banner tone="danger" message={message()} />}
      </Show>
      <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>

          {/* Where the other four went (UI standard v2 step 4.9) */}
          <MovedGroups groups={["channels", "qr", "vendors"]} />

          {/* QR ordering's one switch */}
          <Card title={t("channels.qrSwitchTitle")}>
            <p class="mb-3 text-sm text-ink-muted">{t("channels.qrSwitchHint")}</p>
            {storeGate(() => (
              <div class="flex flex-col gap-4">
                <UnreadBanner reason={unread("qrSwitch")} />
                <SwitchField
                  label={t("channels.qrSwitch")}
                  checked={qrOn()}
                  onChange={setQrOn}
                  onLabel={t("channels.qrSwitchOn")}
                  offLabel={t("channels.qrSwitchOff")}
                  disabled={busy()}
                /><QrPriceWarning on={qrOn()} effective={effective()} />
                <PublishBar
                  label={t("channels.publishTo", { store: storeName() })}
                  publishedAtMs={published.publishedAtMs(QR_ORDERING_SWITCH)}
                  describe={describePublish}
                  publishLabel={t("channels.publishQrSwitch")}
                  busy={busy()} disabled={unread("qrSwitch") !== null}
                  preview={previewNode("capabilities", tenantId(), storeId(), {
                    flags: { [QR_ORDERING_SWITCH]: qrOn() },
                  })}
                  onPublish={() => void publishQrSwitch()}
                />
              </div>
            ))}
          </Card>

          {/* Origins (ADR-0111) */}
          <Card
            title={t("channels.originsTitle")}
            actions={
              <Button
                variant="secondary"
                disabled={busy() || !storeId() || origins().length >= MAX_ORIGINS}
                onClick={() => setOrigins((prev) => [...prev, ""])}
              >
                {t("channels.originAdd")}
              </Button>
            }
          >
            <p class="mb-3 text-sm text-ink-muted">{t("channels.originsHint")}</p>
            {storeGate(() => (
              <div class="flex flex-col gap-3">
                <UnreadBanner reason={unread("origins")} />
                <Show
                  when={origins().length > 0}
                  fallback={<p class="text-sm text-ink-muted">{t("channels.originsEmpty")}</p>}
                >
                  <For each={origins()}>
                    {(origin, index) => (
                      <div class="flex flex-wrap items-end gap-2 rounded-token border border-line bg-surface-raised p-3">
                        <TextField
                          label={t("channels.originValue")}
                          value={origin}
                          placeholder={t("channels.originPlaceholder")}
                          onInput={(value) =>
                            setOrigins((prev) =>
                              prev.map((held, i) => (i === index() ? value : held)),
                            )
                          }
                        />
                        <Button
                          variant="secondary"
                          disabled={busy()}
                          onClick={() =>
                            setOrigins((prev) => prev.filter((_, i) => i !== index()))
                          }
                        >
                          {t("channels.originRemove")}
                        </Button>
                      </div>
                    )}
                  </For>
                </Show>
                {/* Publishing an empty list is deliberate and allowed: it withdraws every second
                    origin, which is distinct from never having published one. */}
                <PublishBar
                  label={t("channels.publishTo", { store: storeName() })}
                  publishedAtMs={published.publishedAtMs("origins")}
                  describe={describePublish}
                  publishLabel={t("channels.publishOrigins")}
                  busy={busy()} disabled={unread("origins") !== null}
                  onPublish={() => void publishOrigins()}
                />
              </div>
            ))}
          </Card>
        </div>
      </RequireContext>
    </div>
  );
}
