import { Show, createSignal, onMount } from "solid-js";
import { useNavigate, useSearchParams } from "@solidjs/router";

import { ApiError, api } from "../api/client";
import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import { httpsAnswers, moveTo, storeTrustDecision } from "../lib/store-lan-tls";
import { TrustStep } from "../components/TrustStep";
import { Button } from "../../../packages/ui-kit/src/Button";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";
import { KitFrame } from "../package/screen-frame";

// What a refused code tells the operator. The edge answers `403` for a code that is wrong, spent or
// expired, alike on purpose (ADR-0030), and `429` after too many wrong ones. Both used to reach the
// screen as the edge's English sentence, with no word on where the next code comes from, and a
// code is single-use: an operator sent back here with a spent one had no way forward.
function pairingRefusal(caught: unknown): string {
  if (caught instanceof ApiError && caught.status === 403) {
    return t("pair.rejected");
  }
  if (caught instanceof ApiError && caught.status === 429) {
    return t("pair.too_many");
  }
  return errorMessage(caught);
}

// Pairing a device: the operator reads a six-digit code off the edge and enters it here (or opens
// the QR link, which lands here with the code pre-filled). Redeeming is single-use; an unknown or
// expired code gets the same answer, so a wrong guess learns nothing (ADR-0030). The issued token is
// persisted by the API client (`api.pair`) and carried on every later domain call, which the edge now
// requires (ADR-0084); once paired, the device goes to sign-in, where a member of staff signs in
// before the floor accepts a command (S0b).
export function Pairing() {
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const initial = typeof params["code"] === "string" ? params["code"] : "";
  const [code, setCode] = createSignal(initial);
  const [error, setError] = createSignal<string | null>(null);
  const [paired, setPaired] = createSignal(false);
  // The "Trust this store" step (ADR-0281 decision 3). `checking` until the store's mode is read, so a
  // store whose node is `OFF` shows the code entry exactly as before and nothing else.
  const [phase, setPhase] = createSignal<"checking" | "trust" | "code">("checking");
  const [trust, setTrust] = createSignal<{ origin: string; required: boolean; fingerprint: string | null } | null>(null);
  const [trustError, setTrustError] = createSignal<string | null>(null);

  onMount(() => {
    void storeTrustDecision().then(({ decision, trust: facts }) => {
      if (decision.kind === "move") {
        // Trusted already (an MDM profile, or a device that trusted the root before): pair over HTTPS.
        moveTo(decision.origin);
        return;
      }
      if (decision.kind === "trust") {
        setTrust({ origin: decision.origin, required: decision.required, fingerprint: facts?.fingerprint ?? null });
        setPhase("trust");
        return;
      }
      setPhase("code");
    });
  });

  // "Installed" and "managed device" both end in the same probe: the device either trusts the root
  // now or it does not. Under `OFFERED` a managed device that does not yet carries the profile pairs
  // over HTTP, which keeps working; under `REQUIRED` there is no HTTP to fall back to.
  const checkTrust = async (managed: boolean) => {
    const step = trust();
    if (step === null) {
      return;
    }
    setTrustError(null);
    if (await httpsAnswers(step.origin)) {
      moveTo(step.origin);
      return;
    }
    if (managed && !step.required) {
      setPhase("code");
      return;
    }
    setTrustError(t(managed ? "pair.trust.managed_missing" : "pair.trust.not_yet"));
  };

  const submit = async () => {
    setError(null);
    try {
      await api.pair(code().trim());
      setPaired(true);
      // The device now holds a token, but a command needs a signed-in employee (S0b/ADR-0084); land
      // on sign-in, not the floor.
      navigate("/signin", { replace: true });
    } catch (caught) {
      setError(pairingRefusal(caught));
    }
  };

  // The regions the default package's `pair` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    pair_body: () => <Show when={phase() !== "checking"}><Show when={phase() !== "trust"} fallback={<TrustStep fingerprint={trust()?.fingerprint ?? null} required={trust()?.required ?? false} error={trustError()} onCheck={(managed) => void checkTrust(managed)} />}><Show
      when={!paired()}
      fallback={
        <div class="rounded-token border border-line bg-surface p-4">
          <p class="font-semibold text-ok">{t("pair.paired")}</p>
          <p class="mt-1 text-ink-muted">{t("pair.paired_hint")}</p>
        </div>
      }
    >
      <p id="pair-code-hint" class="text-ink-muted">{t("pair.hint")}</p>
      <input
        id="pair-code"
        aria-labelledby="pair-code-hint"
        inputmode="numeric"
        maxLength={6}
        autocomplete="one-time-code"
        class="mt-3 w-full rounded-token border border-line bg-surface p-3 text-center text-xl tracking-code tabular-nums"
        value={code()}
        onInput={(event) => setCode(event.currentTarget.value.replace(/\D/g, ""))}
      />
      <Show when={error()}>
        {(message) => (
          <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
            {message()}
          </p>
        )}
      </Show>
      {/* Ids, not a `data-step`: pairing is not one of the selling flows the step budget measures
          (`ui/scripts/step-tasks.mjs`), and giving it a step attribute would put it in a
          vocabulary it is not part of. The browser harness reaches this screen by id, the way any
          other tool would. */}
      <Button id="pair-submit" kind="primary" class="mt-3 w-full" disabled={code().length !== 6} onClick={() => void submit()}>
        {t("pair.submit")}
      </Button>
    </Show></Show></Show>,
  };
  // On the kit's frame (`../package/screen-frame.tsx`): the title pinned, the steps under it.
  return <KitFrame.Provider value={true}><RegionsContext.Provider value={regions}><PackageScreen screenId="pair" host={NO_ACTS} /></RegionsContext.Provider></KitFrame.Provider>;
}
