// The parts every panel over a page shares: where its refusal is drawn, and the footer of one that
// saves. `Drawer`, `Modal` and `FormPanel` are in `kit.tsx`.

import { Show } from "solid-js";

import { t } from "../i18n";
import { Banner, Button } from "./ui";

/** A panel's refusal. Outside the scrolled body, so a long form cannot hide it. */
export function PanelRefusal(props: { message: string | undefined }) {
  return (
    <Show when={props.message}>
      {(message) => (
        <div class="px-4 pb-3">
          <Banner tone="danger" message={message()} />
        </div>
      )}
    </Show>
  );
}

/** The footer of a panel that saves: Cancel, then Save, both held while a save is on its way. */
export function PanelActions(props: { busy: boolean; onCancel: () => void; onSave: () => void; saveLabel?: string }) {
  return (
    <>
      <Button variant="secondary" disabled={props.busy} onClick={() => props.onCancel()}>
        {t("action.cancel")}
      </Button>
      <Button disabled={props.busy} onClick={() => props.onSave()}>
        {props.saveLabel ?? t("action.save")}
      </Button>
    </>
  );
}
