// What is left of the Channels & payments screen (ADR-0080, Track M7) since the Settings area took
// its draft nodes and QR ordering's switch (UI standard v2 step 4.9): the `origins` node
// (ADR-0111), which other origins that store's edge answers. It is titled for what it holds,
// "Allowed origins". The Settings area edits it as a draft since ADR-0343 (the Allowed origins
// group); this card still publishes directly until the screen goes, and links there with the rest.
//
// The serving origin is never listed and never needs to be: the edge compares it against the
// request's own Host, so a store that publishes nothing keeps serving its own UI. The card is primed
// from its own read, and a read that fails, or answers a shape this screen does not author, says so
// in plain words and will not publish.

import { createEffect, createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { type MessageKey, t } from "../i18n";
import { describePublish } from "../lib/publish-copy";
import { usePublishedNodes } from "../lib/published";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, storeName, tenantId } from "../state/session";
import { Banner, Button, Card, PageHeader, TextField } from "../components/ui";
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

/** The `origins` card's read for one store. */
async function readCards(tenant: string, store: string) {
  const origins = await settle(() => api.readOrigins(tenant, store), (value) => listNode(value, "allowed"));
  return { origins };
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

  const [origins, setOrigins] = createSignal<string[]>([]);

  // The `origins` node.
  //
  // Without a store there is nothing to read: it is per-shop, so the read answers `null` rather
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

  const unread = () => reasonOf(nodes.value()?.origins);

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
    // An absent node is *not* "no restriction" here: it means same-origin only, which is how every
    // store behaved before ADR-0111. So the empty list is the truth, and the card must not pre-fill
    // anything an operator did not publish.
    setOrigins(read === null ? [] : [...(valueOf(read.origins) ?? [])]);
  });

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
      <PageHeader title={t("channels.originsTitle")} description={t("channels.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          {/* Two failures, two banners: the read's refusal is not the operator's to correct. */}
      <Show when={failureOf(nodes)}>
        {(message) => <Banner tone="danger" message={message()} />}
      </Show>
      <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>

          {/* Where its cards are edited now (UI standard v2 step 4.9) */}
          <MovedGroups groups={["channels", "qr", "vendors", "origins"]} />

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
                <UnreadBanner reason={unread()} />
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
                  busy={busy()} disabled={unread() !== null}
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
