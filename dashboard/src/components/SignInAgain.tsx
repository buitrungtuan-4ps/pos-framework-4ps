// Asked over the page when the session ran out: signing in again brings back the page as it was, with
// what was typed. The page is covered, as whoever is at the screen now may not be who left it, and
// nothing under an open `<dialog>` can be reached.

import { useNavigate } from "@solidjs/router";

import { api } from "../api/client";
import { t } from "../i18n";
import { useDialog } from "../lib/dialog";
import { setActingAdmin, setAuthed, takeUpSession } from "../state/session";
import { SignInForm } from "./SignInForm";
import { Button } from "./ui";

export function SignInAgain() {
  const navigate = useNavigate();
  // Escape does nothing: there is no page to go back to without a session.
  const dialog = useDialog(() => undefined);
  const signedIn = async () => {
    if (!takeUpSession(await api.whoami())) {
      navigate("/", { replace: true });
    }
  };
  const leave = () => {
    setAuthed(false);
    setActingAdmin(null);
  };
  return (
    <dialog
      ref={dialog.ref}
      onCancel={dialog.onCancel}
      onClose={dialog.onClose}
      aria-labelledby="sign-in-again"
      data-sign-in-again
      class="fixed inset-0 m-0 h-full max-h-none w-full max-w-none overflow-y-auto bg-canvas p-4 text-ink"
    >
      <div class="mx-auto flex min-h-full max-w-md flex-col justify-center gap-4">
        <h2 id="sign-in-again" class="text-xl font-semibold">
          {t("auth.expired.title")}
        </h2>
        <p class="text-sm text-ink-muted">{t("auth.expired.message")}</p>
        <SignInForm onSignedIn={signedIn} />
        <Button variant="secondary" onClick={leave}>
          {t("leave.confirm")}
        </Button>
      </div>
    </dialog>
  );
}
