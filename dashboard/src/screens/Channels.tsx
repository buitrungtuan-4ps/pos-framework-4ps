// The Channels & payments screen (ADR-0080, Track M7). Four store-scoped settings, each published to
// one store's config node: which sales channels it accepts (`channels`), which payment methods
// (`tender`), its QR ordering guardrails (`qr`), and its per-marketplace vendor policies (`vendors`).
// Each is opt-in and never-blank — an unpublished node means "no restriction" — so publishing needs a
// store chosen in the top bar. The edge applies channels/tender as gates and qr as its staff-confirm
// source; the live marketplace loop for vendor policy is a flagged follow-up.
//
// QR ordering is one switch (ADR-0160 decision 5), the capability flag `qr_ordering_enabled`, and it
// sits here, above the guardrails it governs. The cloud's guest intake and the edge read it, and the
// cloud makes `qr.enabled` and the QR sales channel follow it on every publish of the switch, the
// `qr` node or the channel list. So this screen never offers `qr.enabled`, and the channels card's QR
// box shows the switch rather than being one: a channel list published here gets its QR channel
// from the switch.
//
// The fifth card is `origins` (ADR-0111): which other origins that store's edge answers. It sits here
// rather than on Store settings because it is the same publish-a-node-to-one-store shape as the four
// above, and because it is a *channel* question in every sense that matters — a native shell or a
// second front-end is a way orders reach the box. The serving origin is never listed and never needs
// to be: the edge compares it against the request's own Host, so a store that publishes nothing keeps
// serving its own UI.
//
// Each card is primed from its own read, and a read that fails, or answers a shape this screen does
// not author, takes down that card alone: it says so in plain words and will not publish, while the
// other cards still show what the store runs. One `Promise.all` and one effect used to prime them
// all, so a `vendors` node in ADR-0215's shape (`{vendors:[...]}`, written by Integrations) threw a
// raw TypeError and left every card after it on defaults a publish would then have pushed.

import { createEffect, createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import type { PublishedQr, QrGuardrails, VendorPolicy } from "../api/schemas";
import { VENDOR_AVAILABILITIES, type KnownVendorAvailability } from "../lib/vendors";
import { QR_ORDERING_SWITCH, type Json } from "../api/types";
import { type MessageKey, t } from "../i18n";
import { describePublish, previewNode } from "../lib/publish-copy";
import { usePublishedNodes } from "../lib/published";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, storeName, tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  PageHeader,
  SelectField,
  SwitchField,
  TextField,
} from "../components/ui";
import { PublishBar } from "../components/kit";
import { toast } from "../components/Toast";
import { apiMessage } from "../lib/errors";
import { CHANNEL_LABEL, SALES_CHANNELS, type KnownSalesChannel } from "../lib/channels";


/** The payment-method wire tokens the tender editor offers, with their labels. */
const PAYMENT_METHODS: readonly string[] = [
  "PAYMENT_METHOD_CASH",
  "PAYMENT_METHOD_CARD",
  "PAYMENT_METHOD_QR",
  "PAYMENT_METHOD_VOUCHER",
  "PAYMENT_METHOD_GIFT_CARD",
  "PAYMENT_METHOD_OTHER",
];

const TENDER_LABEL: Record<string, MessageKey> = {
  PAYMENT_METHOD_CASH: "channels.tender.cash",
  PAYMENT_METHOD_CARD: "channels.tender.card",
  PAYMENT_METHOD_QR: "channels.tender.qr",
  PAYMENT_METHOD_VOUCHER: "channels.tender.voucher",
  PAYMENT_METHOD_GIFT_CARD: "channels.tender.giftCard",
  PAYMENT_METHOD_OTHER: "channels.tender.other",
};

const AVAILABILITY_LABEL: Record<KnownVendorAvailability, MessageKey> = {
  VENDOR_AVAILABILITY_OPEN: "channels.vendor.open",
  VENDOR_AVAILABILITY_BUSY: "channels.vendor.busy",
  VENDOR_AVAILABILITY_CLOSED: "channels.vendor.closed",
};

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
type Card = "channels" | "tender" | "qrSwitch" | "qr" | "vendors" | "origins";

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

/**
 * The vendor policies `GET /admin/config/vendors` answered (ADR-0080, `{policies:[...]}`).
 *
 * The store's `vendors` node also carries ADR-0215's delivery connections (`{vendors:[...]}`),
 * which the Integrations screen writes and the store runs. A cloud from before the read route
 * answered only its own shape can hand that one over whole; it is not a policy list, and this card
 * must not offer to publish over it, so it says where those are set instead.
 */
export function vendorPoliciesOf(value: unknown): CardRead<VendorPolicy[]> {
  if (value === null || value === undefined) {
    return { ok: true, value: null };
  }
  if (isObject(value) && Array.isArray(value["policies"])) {
    const policies = value["policies"].filter(isObject);
    if (policies.length === value["policies"].length) {
      return { ok: true, value: policies.map((policy) => ({ ...(policy as unknown as VendorPolicy) })) };
    }
  }
  if (isObject(value) && Array.isArray(value["vendors"])) {
    return { ok: false, reason: "channels.vendorsFromIntegrations" };
  }
  return UNREADABLE;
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
  const [channels, tender, qr, vendors, origins, effective] = await Promise.all([
    settle(() => api.readChannels(tenant, store), (value) => listNode(value, "enabled")),
    settle(() => api.readTender(tenant, store), (value) => listNode(value, "accepted")),
    settle(
      () => api.readQrGuardrails(tenant, store),
      (value): CardRead<QrGuardrails> =>
        value === null || value === undefined
          ? { ok: true, value: null }
          : isObject(value)
            ? { ok: true, value: qrFormOf(value as PublishedQr) }
            : UNREADABLE,
    ),
    settle(() => api.readVendorPolicies(tenant, store), vendorPoliciesOf),
    settle(() => api.readOrigins(tenant, store), (value) => listNode(value, "allowed")),
    settle(
      () => api.effectiveConfig(tenant, store),
      (value): CardRead<Json> => ({ ok: true, value: (value ?? null) as Json | null }),
    ),
  ]);
  return { channels, tender, qr, vendors, origins, qrSwitch: effective };
}

/** A card's own banner when its read failed: plain words, never the raw error. */
function UnreadBanner(props: { reason: MessageKey | null }) {
  return (
    <Show when={props.reason}>{(reason) => <Banner tone="danger" message={t(reason())} />}</Show>
  );
}

/** The QR guardrail defaults, matching the server's `QrConfig::default` (ADR-0057). */
const QR_DEFAULTS: QrGuardrails = {
  staff_confirmation_required: true,
  per_table_limit: 10,
  rate_window_secs: 60,
  business_hours: null,
};

/**
 * The guardrails form for what the store's `qr` node carries. The node leaves out a guardrail it was
 * never given, and the form then shows the default the store runs: confirmation required (ADR-0057)
 * and the guest intake's limit and window.
 */
function qrFormOf(read: PublishedQr): QrGuardrails {
  return {
    staff_confirmation_required:
      read.staff_confirmation_required ?? QR_DEFAULTS.staff_confirmation_required,
    per_table_limit: read.per_table_limit ?? QR_DEFAULTS.per_table_limit,
    rate_window_secs: read.rate_window_secs ?? QR_DEFAULTS.rate_window_secs,
    business_hours: read.business_hours ?? null,
  };
}

export function Channels() {
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const [channels, setChannels] = createSignal<KnownSalesChannel[]>([]);
  const [tender, setTender] = createSignal<string[]>([]);
  const [qr, setQr] = createSignal<QrGuardrails>({ ...QR_DEFAULTS });
  // The switch as the operator has set it here, and as the store last had it published.
  const [qrOn, setQrOn] = createSignal(false);
  const [qrPublished, setQrPublished] = createSignal(false);
  const [qrHoursOn, setQrHoursOn] = createSignal(false);
  const [qrOpen, setQrOpen] = createSignal("0");
  const [qrClose, setQrClose] = createSignal("0");
  const [qrOffset, setQrOffset] = createSignal("0");
  const [vendors, setVendors] = createSignal<VendorPolicy[]>([]);
  const [origins, setOrigins] = createSignal<string[]>([]);

  // The five store-scoped nodes this screen authors, read together, and the effective document for
  // QR ordering's switch, a top-level flag rather than a node.
  //
  // Without a store there is nothing to read: the nodes are per-shop, so the read answers `null`
  // for each rather than refusing, and the forms below fall back to their defaults. That is a fact
  // about the context, not a failure, and the store gate already says so on screen.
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

  // The editable forms, primed from the read.
  //
  // Two states, not one: the resource holds what the store is running, these hold what the operator
  // has typed over it. An absent node means "no restriction" for four of the five — show every
  // channel and method enabled — so the fallback is the permissive default, which is what a store
  // that has never published one of these actually behaves like.
  createEffect(() => {
    const read = nodes.value();
    if (read === null) {
      setChannels([...SALES_CHANNELS]);
      setTender([...PAYMENT_METHODS]);
      setQr({ ...QR_DEFAULTS });
      setQrOn(false);
      setQrPublished(false);
      setVendors([]);
      setOrigins([]);
      return;
    }
    // A card whose read failed is left on its defaults, but it shows why and will not publish.
    setChannels([...((valueOf(read.channels) as KnownSalesChannel[] | null) ?? SALES_CHANNELS)]);
    setTender([...(valueOf(read.tender) ?? PAYMENT_METHODS)]);
    const switchedOn = qrSwitchOf(effective());
    setQrOn(switchedOn);
    setQrPublished(switchedOn);
    const guardrails = valueOf(read.qr) ?? { ...QR_DEFAULTS };
    setQr(guardrails);
    setQrHoursOn(Boolean(guardrails.business_hours));
    setQrOpen(String(guardrails.business_hours?.open_hour ?? 0));
    setQrClose(String(guardrails.business_hours?.close_hour ?? 0));
    setQrOffset(String(guardrails.business_hours?.tz_offset_minutes ?? 0));
    setVendors(valueOf(read.vendors) ?? []);
    // An absent node is *not* "no restriction" here, unlike the four above: it means same-origin
    // only, which is how every store behaved before ADR-0111. So the empty list is the truth, and
    // the card must not pre-fill anything an operator did not publish.
    setOrigins([...(valueOf(read.origins) ?? [])]);
  });


  const toggleChannel = (channel: KnownSalesChannel) =>
    setChannels((prev) =>
      prev.includes(channel) ? prev.filter((c) => c !== channel) : [...prev, channel],
    );

  const toggleTender = (method: string) =>
    setTender((prev) =>
      prev.includes(method) ? prev.filter((m) => m !== method) : [...prev, method],
    );

  const publishChannels = async () => {
    setBusy(true);
    try {
      await api.publishChannels(tenantId(), storeId(), channels());
      toast.ok(t("channels.published", { store: storeName() }));
      await published.refresh();
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const publishTender = async () => {
    setBusy(true);
    try {
      await api.publishTender(tenantId(), storeId(), tender());
      toast.ok(t("channels.tenderPublished", { store: storeName() }));
      await published.refresh();
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  // Assemble the QR guardrails from the form, or set an error and return null.
  const buildQr = (): QrGuardrails | null => {
    const limit = Number(qr().per_table_limit);
    const window = Number(qr().rate_window_secs);
    if (!Number.isInteger(limit) || limit < 0 || !Number.isInteger(window) || window < 0) {
      setError(t("channels.qrNumbersInvalid"));
      return null;
    }
    let hours: QrGuardrails["business_hours"] = null;
    if (qrHoursOn()) {
      const open = Number(qrOpen());
      const close = Number(qrClose());
      const offset = Number(qrOffset());
      if (
        !Number.isInteger(open) ||
        !Number.isInteger(close) ||
        open < 0 ||
        open > 23 ||
        close < 0 ||
        close > 23 ||
        !Number.isInteger(offset)
      ) {
        setError(t("channels.qrHoursInvalid"));
        return null;
      }
      hours = { open_hour: open, close_hour: close, tz_offset_minutes: offset };
    }
    return {
      staff_confirmation_required: qr().staff_confirmation_required,
      per_table_limit: limit,
      rate_window_secs: window,
      business_hours: hours,
    };
  };

  const publishQr = async () => {
    const guardrails = buildQr();
    if (!guardrails) {
      return;
    }
    setBusy(true);
    try {
      await api.publishQrGuardrails(tenantId(), storeId(), guardrails);
      toast.ok(t("channels.qrPublished", { store: storeName() }));
      await published.refresh();
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  // The switch is published as the capability flag it is. The cloud writes `qr.enabled` and the QR
  // channel with it, so the channels card's QR box follows once this lands.
  const publishQrSwitch = async () => {
    const on = qrOn();
    setBusy(true);
    try {
      await api.publishCapabilities(tenantId(), storeId(), { [QR_ORDERING_SWITCH]: on });
      setQrPublished(on);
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

  const publishVendors = async () => {
    for (const policy of vendors()) {
      if (!policy.vendor.trim()) {
        setError(t("channels.vendorNameRequired"));
        return;
      }
      if (!Number.isInteger(Number(policy.prep_minutes)) || Number(policy.prep_minutes) < 0) {
        setError(t("channels.vendorPrepInvalid"));
        return;
      }
    }
    setBusy(true);
    try {
      await api.publishVendorPolicies(
        tenantId(),
        storeId(),
        vendors().map((policy) => ({ ...policy, prep_minutes: Number(policy.prep_minutes) })),
      );
      toast.ok(t("channels.vendorsPublished", { store: storeName() }));
      await published.refresh();
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const updateVendor = (index: number, patch: Partial<VendorPolicy>) =>
    setVendors((prev) => prev.map((policy, i) => (i === index ? { ...policy, ...patch } : policy)));

  const addVendor = () =>
    setVendors((prev) => [
      ...prev,
      {
        vendor: "",
        enabled: true,
        availability: "VENDOR_AVAILABILITY_OPEN",
        prep_minutes: 0,
        suppressed_items: [],
      },
    ]);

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

          {/* Channels */}
          <Card title={t("channels.channelsTitle")}>
            <p class="mb-3 text-sm text-ink-muted">{t("channels.channelsHint")}</p>
            {storeGate(() => (
              <div class="flex flex-col gap-4">
                <UnreadBanner reason={unread("channels")} />
                <div class="flex flex-wrap gap-3">
                  <For each={SALES_CHANNELS}>
                    {(channel) => (
                      <Show
                        when={channel !== "SALES_CHANNEL_QR"}
                        fallback={
                          <CheckboxField
                            label={t(CHANNEL_LABEL[channel])}
                            checked={qrPublished()}
                            disabled
                            onChange={() => undefined}
                          />
                        }
                      >
                        <CheckboxField
                          label={t(CHANNEL_LABEL[channel])}
                          checked={channels().includes(channel)}
                          onChange={() => toggleChannel(channel)}
                        />
                      </Show>
                    )}
                  </For>
                </div>
                <p class="text-xs text-ink-muted">{t("channels.qrChannelFollows")}</p>
                <PublishBar
                  label={t("channels.publishTo", { store: storeName() })}
                  publishedAtMs={published.publishedAtMs("channels")}
                  describe={describePublish}
                  publishLabel={t("channels.publishChannels")}
                  busy={busy()} disabled={unread("channels") !== null}
                  preview={previewNode("channels", tenantId(), storeId(), { enabled: channels() })}
                  onPublish={() => void publishChannels()}
                />
              </div>
            ))}
          </Card>

          {/* Tender */}
          <Card title={t("channels.tenderTitle")}>
            <p class="mb-3 text-sm text-ink-muted">{t("channels.tenderHint")}</p>
            {storeGate(() => (
              <div class="flex flex-col gap-4">
                <UnreadBanner reason={unread("tender")} />
                <div class="flex flex-wrap gap-3">
                  <For each={PAYMENT_METHODS}>
                    {(method) => (
                      <CheckboxField
                        label={t(TENDER_LABEL[method] ?? "channels.tender.other")}
                        checked={tender().includes(method)}
                        onChange={() => toggleTender(method)}
                      />
                    )}
                  </For>
                </div>
                <PublishBar
                  label={t("channels.publishTo", { store: storeName() })}
                  publishedAtMs={published.publishedAtMs("tender")}
                  describe={describePublish}
                  publishLabel={t("channels.publishTender")}
                  busy={busy()} disabled={unread("tender") !== null}
                  preview={previewNode("tender", tenantId(), storeId(), { accepted: tender() })}
                  onPublish={() => void publishTender()}
                />
              </div>
            ))}
          </Card>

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

          {/* QR guardrails */}
          <Card title={t("channels.qrTitle")}>
            <p class="mb-3 text-sm text-ink-muted">{t("channels.qrHint")}</p>
            {storeGate(() => (
              <div class="flex flex-col gap-3">
                <UnreadBanner reason={unread("qr")} />
                <CheckboxField
                  label={t("channels.qrStaffConfirm")}
                  checked={qr().staff_confirmation_required}
                  onChange={(on) => setQr({ ...qr(), staff_confirmation_required: on })}
                />
                <div class="grid gap-4 sm:grid-cols-2">
                  <TextField
                    label={t("channels.qrPerTableLimit")}
                    type="number"
                    value={String(qr().per_table_limit)}
                    onInput={(value) => setQr({ ...qr(), per_table_limit: Number(value) })}
                  />
                  <TextField
                    label={t("channels.qrRateWindow")}
                    type="number"
                    value={String(qr().rate_window_secs)}
                    onInput={(value) => setQr({ ...qr(), rate_window_secs: Number(value) })}
                  />
                </div>
                <CheckboxField
                  label={t("channels.qrHoursOn")}
                  checked={qrHoursOn()}
                  onChange={setQrHoursOn}
                />
                <Show when={qrHoursOn()}>
                  <div class="grid gap-4 sm:grid-cols-3">
                    <TextField
                      label={t("channels.qrOpenHour")}
                      type="number"
                      value={qrOpen()}
                      onInput={setQrOpen}
                    />
                    <TextField
                      label={t("channels.qrCloseHour")}
                      type="number"
                      value={qrClose()}
                      onInput={setQrClose}
                    />
                    <TextField
                      label={t("channels.qrOffset")}
                      type="number"
                      value={qrOffset()}
                      onInput={setQrOffset}
                    />
                  </div>
                </Show>
                <PublishBar
                  label={t("channels.publishTo", { store: storeName() })}
                  publishedAtMs={published.publishedAtMs("qr")}
                  describe={describePublish}
                  publishLabel={t("channels.publishQr")}
                  busy={busy()} disabled={unread("qr") !== null}
                  preview={previewNode("qr", tenantId(), storeId(), buildQr() ?? {})}
                  onPublish={() => void publishQr()}
                />
              </div>
            ))}
          </Card>

          {/* Vendor policies */}
          <Card
            title={t("channels.vendorsTitle")}
            actions={
              <Button variant="secondary" disabled={busy() || !storeId() || unread("vendors") !== null} onClick={addVendor}>
                {t("channels.vendorAdd")}
              </Button>
            }
          >
            <p class="mb-3 text-sm text-ink-muted">{t("channels.vendorsHint")}</p>
            {storeGate(() => (
              <div class="flex flex-col gap-3">
                <UnreadBanner reason={unread("vendors")} />
                <Show
                  when={vendors().length > 0}
                  fallback={<p class="text-sm text-ink-muted">{t("channels.vendorsEmpty")}</p>}
                >
                  <For each={vendors()}>
                    {(policy, index) => (
                      <div class="flex flex-wrap items-end gap-2 rounded-token border border-line bg-surface-raised p-3">
                        <TextField
                          label={t("channels.vendorName")}
                          value={policy.vendor}
                          onInput={(value) => updateVendor(index(), { vendor: value })}
                        />
                        <SelectField
                          label={t("channels.vendorAvailability")}
                          value={policy.availability ?? ""}
                          options={VENDOR_AVAILABILITIES.map((value) => ({
                            value,
                            label: t(AVAILABILITY_LABEL[value]),
                          }))}
                          onChange={(value) =>
                            updateVendor(index(), {
                              availability: value,
                            })
                          }
                        />
                        <TextField
                          label={t("channels.vendorPrepMinutes")}
                          type="number"
                          value={String(policy.prep_minutes)}
                          onInput={(value) => updateVendor(index(), { prep_minutes: Number(value) })}
                        />
                        <CheckboxField
                          label={t("channels.vendorEnabled")}
                          checked={policy.enabled ?? false}
                          onChange={(on) => updateVendor(index(), { enabled: on })}
                        />
                        <Button
                          variant="secondary"
                          disabled={busy()}
                          onClick={() =>
                            setVendors((prev) => prev.filter((_, i) => i !== index()))
                          }
                        >
                          {t("channels.vendorRemove")}
                        </Button>
                      </div>
                    )}
                  </For>
                </Show>
                <PublishBar
                  label={t("channels.publishTo", { store: storeName() })}
                  publishedAtMs={published.publishedAtMs("vendors")}
                  describe={describePublish}
                  publishLabel={t("channels.publishVendors")}
                  busy={busy()} disabled={unread("vendors") !== null}
                  preview={previewNode("vendor_policies", tenantId(), storeId(), {
                    policies: vendors().map((policy) => ({
                      ...policy,
                      prep_minutes: Number(policy.prep_minutes),
                    })),
                  })}
                  onPublish={() => void publishVendors()}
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
