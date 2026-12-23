// The recipient on a delivery order the counter takes (ADR-0265, ux-store #9): a name, a phone and
// an address, each optional, kept on the store only and masked after the store's days. Shown only
// where the store turned `counter.delivery_recipient` on, and only on a delivery order.
//
// The fields are filled from the edge and saved to it; nothing is drawn as kept before the edge
// answers, and nothing is held once the screen is left.

import { Show, createEffect, createSignal, on } from "solid-js";

import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import { type RecipientHold, readRecipient, recipientStep, recipientsEnabled, writeRecipient } from "../state/recipient";

const DELIVERY = "SALES_CHANNEL_DELIVERY";
const FIELD = "mt-1 w-full rounded-token border border-line bg-surface p-3";

export function DeliveryRecipient(props: { readonly orderId: string; readonly channel: string; readonly draft: boolean }) {
  const shown = () => recipientsEnabled() && props.channel === DELIVERY && !props.draft;
  const [name, setName] = createSignal("");
  const [phone, setPhone] = createSignal("");
  const [address, setAddress] = createSignal("");
  const [saved, setSaved] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  // Set once staff type into a field: the read that answers after that never overwrites what was
  // typed. Without it, a slow read emptied a recipient typed while it was on its way.
  let typed = false;
  // The order the fields belong to, and whether its recipient was read (`recipientStep`): the
  // fields are emptied only for a new order, never when the card hides and shows again.
  let hold: RecipientHold = { orderId: null, read: false };
  createEffect(
    on([shown, () => props.orderId], ([visible, orderId]) => {
      const step = recipientStep(hold, visible, orderId);
      hold = step.hold;
      if (step.clear) {
        typed = false;
        setName("");
        setPhone("");
        setAddress("");
      }
      if (!step.fetch) return;
      readRecipient(orderId).then(
        (kept) => {
          if (typed || props.orderId !== orderId) return;
          setName(kept.name ?? "");
          setPhone(kept.phone ?? "");
          setAddress(kept.address ?? "");
        },
        (caught: unknown) => {
          if (hold.orderId === orderId) hold = { orderId, read: false };
          setError(errorMessage(caught));
        },
      );
    }),
  );
  const saveRecipient = async () => {
    setBusy(true);
    setSaved(false);
    setError(null);
    try {
      await writeRecipient(props.orderId, { name: name(), phone: phone(), address: address() });
      setSaved(true);
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  const edit = (set: (value: string) => void) => (event: { currentTarget: HTMLInputElement }) => {
    typed = true;
    setSaved(false);
    set(event.currentTarget.value);
  };
  return (
    <Show when={shown()}>
      <section class="mb-3 rounded-token border border-line bg-surface p-3" data-outcome="recipient">
        <h2 class="font-semibold">{t("recipient.title")}</h2>
        <p class="text-sm text-ink-muted">{t("recipient.kept_here")}</p>
        <label class="mt-2 block text-sm" for="recipient-name">{t("recipient.name")}</label>
        <input id="recipient-name" class={FIELD} maxLength={120} autocomplete="off" value={name()} onInput={edit(setName)} />
        <label class="mt-2 block text-sm" for="recipient-phone">{t("recipient.phone")}</label>
        <input id="recipient-phone" class={FIELD} type="tel" maxLength={32} autocomplete="off" value={phone()} onInput={edit(setPhone)} />
        <label class="mt-2 block text-sm" for="recipient-address">{t("recipient.address")}</label>
        <input id="recipient-address" class={FIELD} maxLength={500} autocomplete="off" value={address()} onInput={edit(setAddress)} />
        <button
          type="button"
          class="mt-3 min-h-touch w-full rounded-token border border-primary font-semibold disabled:opacity-50"
          disabled={busy()}
          data-step="saveRecipient"
          onClick={() => void saveRecipient()}
        >
          {t(busy() ? "common.sending" : "recipient.save")}
        </button>
        <Show when={saved()}>
          <p class="mt-1 text-sm" role="status" data-outcome="recipient-saved">{t("recipient.saved")}</p>
        </Show>
        <Show when={error()}>{(message) => <p class="mt-1 text-sm text-danger" role="alert">{message()}</p>}</Show>
      </section>
    </Show>
  );
}
