// Asks before the page is left with something typed and not saved in it (`lib/unsaved.ts`): any link
// of the console, the browser's Back, another store, or closing the tab. Loaded after the shell, as
// its dialog is the kit's.

import { type BeforeLeaveEventArgs, useBeforeLeave } from "@solidjs/router";
import { createSignal, onCleanup } from "solid-js";

import { t } from "../i18n";
import { anyUnsaved } from "../lib/unsaved";
import { ConfirmDialog } from "./kit";

export function LeaveGuard() {
  const [leaving, setLeaving] = createSignal<BeforeLeaveEventArgs | null>(null);
  useBeforeLeave((event) => {
    if (!event.defaultPrevented && anyUnsaved()) {
      event.preventDefault();
      setLeaving(event);
    }
  });
  // The browser asks in its own words when the tab is closed or reloaded.
  const onUnload = (event: BeforeUnloadEvent) => {
    if (anyUnsaved()) {
      event.preventDefault();
    }
  };
  window.addEventListener("beforeunload", onUnload);
  onCleanup(() => window.removeEventListener("beforeunload", onUnload));
  return (
    <ConfirmDialog
      open={leaving() !== null}
      title={t("leave.title")}
      message={t("leave.message")}
      confirmLabel={t("leave.confirm")}
      cancelLabel={t("form.keepEditing")}
      closeLabel={t("action.close")}
      danger
      onConfirm={() => {
        const event = leaving();
        setLeaving(null);
        event?.retry(true);
      }}
      onCancel={() => setLeaving(null)}
    />
  );
}
