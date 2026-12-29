// Who you are, your password and the current code (ADR-0034, ADR-0119): the sign-in page's form, and
// the one an expired session shows over the page it was on.
//
// The email is optional, and deliberately so. Until a second admin is invited an installation has
// exactly one, whose stored address is a synthetic placeholder nobody has seen, so requiring it here
// would lock every existing installation out; the server resolves an omitted email to the single
// admin and refuses it once there are two
// ([ADR-0119](../../../docs/adr/0119-each-admin-signs-in-as-themselves.md)). The field is therefore
// shown with a hint that it can be left blank, rather than hidden: an invited admin needs it, and
// they have no way to know it exists if it is not on the form.

import { createSignal, Show } from "solid-js";

import { api, ApiError } from "../api/client";
import { t } from "../i18n";
import { apiMessage } from "../lib/errors";
import { Banner, Button, TextField } from "./ui";

/** `onSignedIn` runs once the server has set the session cookie; what it throws is shown here. */
export function SignInForm(props: { onSignedIn: () => void | Promise<void> }) {
  const [email, setEmail] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [totp, setTotp] = createSignal("");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const submit = async (event: Event) => {
    event.preventDefault();
    setError("");
    setBusy(true);
    try {
      await api.login(password(), totp(), email().trim() || undefined);
      await props.onSignedIn();
    } catch (caught) {
      setError(caught instanceof ApiError && caught.isUnauthorized ? t("auth.login.failed") : apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form class="flex flex-col gap-4" onSubmit={(event) => void submit(event)}>
      <TextField
        label={t("auth.email")}
        type="email"
        autocomplete="username"
        hint={t("auth.email.hint")}
        value={email()}
        onInput={setEmail}
      />
      <TextField
        label={t("auth.password")}
        type="password"
        autocomplete="current-password"
        value={password()}
        onInput={setPassword}
      />
      <TextField label={t("auth.totp")} type="text" autocomplete="one-time-code" value={totp()} onInput={setTotp} />
      <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Button type="submit" disabled={busy()}>
        {t("action.signIn")}
      </Button>
    </form>
  );
}
