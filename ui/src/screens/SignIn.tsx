import { Show, createSignal, onMount } from "solid-js";
import { type Navigator, useNavigate } from "@solidjs/router";

import { ApiError, api } from "../api/client";
import { CodePad } from "../components/CodePad";
import { homeRoute } from "../components/ScreenReactions";
import { PageHeader } from "../components/ui";
import { Button } from "../../../packages/ui-kit/src/Button";
import { PinField, pinDigits } from "../kit/PinField";
import { Screen } from "../kit/Screen";
import { ScrollRegion } from "../kit/ScrollRegion";
import { adoptStoreLanguage, t } from "../i18n";
import { signedInAs } from "../state/session";
import { loadStore } from "../state/registry";
import { errorMessage } from "../lib/errors";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";

// A device already signed in has no business on the sign-in screen; a device not paired must pair
// first. Both are resolved by asking the edge who is signed in, so a manual visit or a reload lands
// correctly. The same read gives the store's language, which a device that has never signed in has
// heard nowhere else (pilot run 2, N8); a language the operator chose on this device still wins.
function routeFromSession(navigate: Navigator, setUnstaffed: (unstaffed: boolean) => void): void {
  void api
    .session()
    .then((session) => {
      if (session.signed_in) {
        navigate("/", { replace: true });
        return;
      }
      adoptStoreLanguage(session.display_language);
      // Only an explicit `false`: an edge too old to say is not a store with no staff.
      setUnstaffed(session.sign_in_ready === false);
    })
    .catch((caught) => {
      if (caught instanceof ApiError && caught.isUnauthorized) {
        navigate("/pair", { replace: true });
      }
    });
}

/** The sign-in screen's left column: the heading, the badge and PIN fields, a refusal and the submit. */
function SignInFields(props: {
  code: string;
  pin: string;
  filling: "code" | "pin";
  unstaffed: boolean;
  error: string | null;
  busy: boolean;
  onCode: (next: string) => void;
  onPin: (next: string) => void;
  onFilling: (field: "code" | "pin") => void;
  pinRef: (input: HTMLInputElement) => void;
  /** Named `submit`, the action the step gate looks for on the tap (`scripts/step-scan.mjs`). */
  submit: () => void;
}) {
  return (
    <div>
      <PageHeader title={t("signin.title")} />
      <p class="text-ink-muted">{t("signin.hint")}</p>
      <Show when={props.unstaffed}>
        <p id="signin-no-staff" class="mt-3 rounded-token border border-awaiting px-3 py-2 text-ink" role="status">
          {t("signin.no_staff")}
        </p>
      </Show>
      <PinField
        id="signin-code"
        class="mt-3"
        kind="code"
        label={t("signin.code")}
        autocomplete="username"
        value={props.code}
        bound={props.filling === "code"}
        onFocus={() => props.onFilling("code")}
        onInput={props.onCode}
      />
      <PinField
        id="signin-pin"
        class="mt-3"
        kind="pin"
        label={t("signin.pin")}
        autocomplete="current-password"
        ref={props.pinRef}
        value={props.pin}
        bound={props.filling === "pin"}
        onFocus={() => props.onFilling("pin")}
        onInput={props.onPin}
      />
      <Show when={props.error}>
        {(message) => (
          <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <Button
        kind="primary"
        class="mt-4 w-full"
        disabled={props.busy || props.code.trim().length === 0 || props.pin.length === 0}
        data-step="submit"
        onClick={() => props.submit()}
      >
        {t("signin.submit")}
      </Button>
    </div>
  );
}

// Staff sign-in on a paired device (S0b, ADR-0084). A paired device commands nothing until a real
// employee signs in with their badge code and PIN; the edge verifies the PIN offline against the
// synced roster and binds the device to that person, so every sale is attributable. A wrong code and
// a wrong PIN get the same answer, so a guess learns nothing; repeated wrong PINs lock the account
// (ADR-0030). Once signed in, the device goes to the floor.
//
// Both fields are fillable with no keyboard at all. `inputmode` asks the *platform* for one, which a
// phone and a tablet always give and a fixed terminal gives only if its on-screen keyboard is
// switched on; where it is not, this is the screen a shift stops at — and the badge code is not
// digits, so a numeric pad would not have been enough either. `CodePad` draws the keys itself, in
// whichever alphabet the focused field accepts.
export function SignIn() {
  const navigate = useNavigate();
  // The PIN field, so a refusal can hand the cursor back to it.
  let pinField: HTMLInputElement | undefined;
  const [code, setCode] = createSignal("");
  const [pin, setPin] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  // Nobody on this store has a PIN yet, so every code would be refused as a wrong one.
  const [unstaffed, setUnstaffed] = createSignal(false);
  // Which field the on-screen pad types into. It follows focus rather than a toggle, so the pad
  // costs no tap of its own; the code is where the screen starts, so that is where it starts.
  const [filling, setFilling] = createSignal<"code" | "pin">("code");

  onMount(() => routeFromSession(navigate, setUnstaffed));

  const submit = async () => {
    setError(null);
    setBusy(true);
    // The PIN this attempt is for. Held because the field stays live while the request is out, and
    // what the operator types next must not be thrown away by this attempt's refusal — see the
    // clear below.
    const attempted = pin();
    const typed = code().trim();
    try {
      const result = await api.signIn(typed, attempted);
      if (result.ok) {
        // Kept in memory for the idle lock, which reopens with this person's PIN alone.
        signedInAs(typed, result.employeeId);
        // The device can sell now, so read what it sells: the floor, the price book, the button plan
        // and the money settings. `App`'s boot gate loads the same set, but it runs once on page
        // load and this navigation is client-side — without this a freshly signed-in till drew the
        // fallback floor and an empty menu until somebody reloaded it.
        await loadStore();
        // Where the running version says this device starts, if it says (ADR-0210).
        navigate(homeRoute(), { replace: true });
        return;
      }
      if (result.outcome === "locked_out") {
        setError(t("signin.locked"));
      } else if (typeof result.remaining === "number") {
        setError(t("signin.wrong_remaining", { count: result.remaining }));
      } else {
        setError(t("signin.wrong"));
      }
      // Clear the field for the retype — but only if it still holds the PIN that was refused.
      //
      // A sign-in takes a moment on a busy store server, and the button is disabled while it does
      // while the field is not. An operator who has already started retyping had those keystrokes
      // wiped when the refusal landed: digits vanished mid-typing, so they typed again, and each
      // confused attempt counts toward the lockout (ADR-0030) — a badge locked in the middle of
      // service by the screen rather than by the person.
      if (pin() === attempted) {
        setPin("");
      }
      // And put the cursor back where the next attempt is typed. A refusal that costs a tap to
      // recover from is a refusal that costs a tap every time, and this screen is where a shift
      // starts.
      pinField?.focus();
    } catch (caught) {
      if (caught instanceof ApiError && caught.isUnauthorized) {
        navigate("/pair", { replace: true });
        return;
      }
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  // The pad edits whichever field has focus, through that field's own rule — so a character the
  // PIN would refuse is refused here too, rather than depending on the pad being drawn in the
  // right mode.
  const padValue = () => (filling() === "code" ? code() : pin());
  const padChange = (next: string) => {
    if (filling() === "code") {
      setCode(next);
    } else {
      setPin(pinDigits(next));
    }
  };

  // The regions the default package's `sign_in` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    // Two columns on a terminal, the fields beside the pad: stacked, the pad's digit row sat below the
    // fold of a 1366x768 till, the commonest Windows POS screen, so a PIN needed a scroll first.
    //
    // A kit `Screen` whose body is one `ScrollRegion` (ADR-0321 decision 1). The submit stays under
    // the fields rather than in an `ActionBar` at the screen's foot: on a terminal the fields and
    // the pad are two columns, and a bar under both would put "Sign in" a screen's height from the
    // PIN it sends.
    sign_in_screen: () => (
      <Screen>
        <ScrollRegion body>
          <section class="mx-auto max-w-sm p-4 terminal:grid terminal:max-w-4xl terminal:grid-cols-2 terminal:items-start terminal:gap-8">
            <SignInFields
              code={code()}
              pin={pin()}
              filling={filling()}
              unstaffed={unstaffed()}
              error={error()}
              busy={busy()}
              onCode={setCode}
              onPin={setPin}
              onFilling={setFilling}
              pinRef={(input) => (pinField = input)}
              submit={() => void submit()}
            />
            <CodePad
              id="signin-pad"
              value={padValue()}
              onChange={padChange}
              mode={filling() === "code" ? "text" : "digits"}
              label={filling() === "code" ? t("signin.pad_code") : t("signin.pad_pin")}
            />
          </section>
        </ScrollRegion>
      </Screen>
    ),
  };
  return <RegionsContext.Provider value={regions}><PackageScreen screenId="sign_in" host={NO_ACTS} /></RegionsContext.Provider>;
}
