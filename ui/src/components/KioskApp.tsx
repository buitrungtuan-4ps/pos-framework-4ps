// The kiosk (ADR-0224 decisions 4 and 5): a till on a `DEVICE_CLASS_KIOSK` terminal. It signs in as
// the kiosk's own staff record when it starts, with no PIN, and draws nothing but self-order: the
// menu, the guest's order and the number it is called by. Leaving it is a person signing in with
// their code and PIN, which the edge allows only to someone holding `admin.kiosk.exit`.
//
// It stands apart from the till's shell on purpose: the shell reads the floor, the open orders and
// the shift, none of which the edge lets a kiosk read.

import { Match, Show, Switch, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import { ApiError, api, cardAnswerWaitIs, type SessionState } from "../api/client";
import { adoptStoreLanguage, t } from "../i18n";
import { Dialog } from "../kit/Sheet";
import { errorMessage } from "../lib/errors";
import { abandon, card, choosing, loadKioskReasons, phase, readKioskMenu } from "../state/kiosk";
import { applyLocale } from "../state/store";
import { ApproverFields } from "./ApproverFields";
import { KioskCart, KioskDone, KioskMenu } from "./Kiosk";
import { ReloadOffer } from "./ReloadOffer";

/** How long the number stays up after an order is sent, before the next guest's screen. */
const DONE_SECONDS = 20;
/** How long a guest has to say they are still there: what WCAG 2.2.1 asks for at least. The summary of
 * `kiosk.abandon_seconds` in `pos-proto` and the console's help name this figure. */
const STILL_THERE_SECONDS = 20;
/** How long the staff form waits, untouched, before the guest's screen comes back. */
const EXIT_SECONDS = 30;
/** The wait before a kiosk whose first read got no answer asks again. */
const RETRY_SECONDS = 5;
/** How often the menu is read again, for a price or a sold-out dish changed since. */
const MENU_SECONDS = 60;
/** The permission that lets a person leave a kiosk. */
const EXIT = "admin.kiosk.exit";

function home(): void {
  window.location.replace("/");
}

/** The code-and-PIN form a member of staff leaves the kiosk with. */
function KioskExit(props: { onCancel: () => void }) {
  const [code, setCode] = createSignal("");
  const [pin, setPin] = createSignal("");
  const [said, setSaid] = createSignal<string | null>(null);
  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    try {
      const result = await api.signIn(code(), pin());
      if (result.ok) return home();
      setSaid(t(result.outcome === "kiosk_exit_not_allowed" ? "kiosk.exit_not_allowed" : "kiosk.exit_wrong"));
    } catch (caught) {
      setSaid(errorMessage(caught));
    }
    setPin("");
  };
  return (
    <form class="mx-auto max-w-sm space-y-3 p-6" data-outcome="kiosk-exit" onSubmit={(event) => void submit(event)}>
      <h2 class="text-lg font-semibold">{t("kiosk.exit_title")}</h2>
      {/* With the till's own keys under the fields: a kiosk seldom has a keyboard of any kind. */}
      <ApproverFields id="kiosk-exit" code={code()} pin={pin()} onCode={setCode} onPin={setPin} codeLabel={t("kiosk.exit_code")} pinLabel={t("kiosk.exit_pin")} />
      <Show when={said()}>{(text) => <p role="alert" class="text-danger">{text()}</p>}</Show>
      <div class="flex gap-2">
        <button type="submit" class="min-h-touch flex-1 rounded-token bg-primary font-semibold text-primary-ink" data-step="kioskExitSubmit">{t("kiosk.exit_submit")}</button>
        <button type="button" class="min-h-touch flex-1 rounded-token border border-line" onClick={() => props.onCancel()}>{t("kiosk.exit_cancel")}</button>
      </div>
    </form>
  );
}

/**
 * Asks before an order is given up (WCAG 2.2.1). Over everything, a dish half chosen included, so the
 * only taps it takes are the one that keeps the order, or one beside it, which keeps it too.
 */
function StillThere(props: { onKeep: () => void }) {
  return (
    <Dialog
      title={t("kiosk.still_there")}
      onCancel={props.onKeep}
      data-outcome="kiosk-still-there"
      footer={
        <Button kind="primary" class="w-full" data-step="kioskKeep" onClick={() => props.onKeep()}>
          {t("kiosk.keep_ordering")}
        </Button>
      }
    >
      <p>{t("kiosk.still_there_detail", { count: STILL_THERE_SECONDS })}</p>
    </Dialog>
  );
}

/** The kiosk's screen once it has signed in: the menu and the order, the number, or a closed sign. */
function KioskBody(props: { onExit: () => void }) {
  return (
    <>
      <div class="mb-3 flex items-center justify-between">
        <h1 class="text-2xl font-semibold">{t("kiosk.title")}</h1>
        <button type="button" class="min-h-touch rounded-token border border-line px-3 text-sm" data-step="kioskExit" onClick={() => props.onExit()}>
          {t("kiosk.staff")}
        </button>
      </div>
      <Switch>
        <Match when={phase() === "closed"}>
          <p class="p-6 text-center text-lg" data-outcome="kiosk-closed">{t("kiosk.not_taking_orders")}</p>
        </Match>
        <Match when={phase() === "done"}>
          <KioskDone />
        </Match>
        <Match when={true}>
          <div class="grid gap-4 tablet:grid-cols-[2fr_1fr]">
            <KioskMenu />
            <KioskCart />
          </div>
        </Match>
      </Switch>
    </>
  );
}

export function KioskApp() {
  const [ready, setReady] = createSignal<"waiting" | "ready" | "not_a_kiosk" | "moved">("waiting");
  const [exiting, setExiting] = createSignal(false);
  const [asking, setAsking] = createSignal(false);
  let abandonSeconds = 120;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let retry: ReturnType<typeof setTimeout> | undefined;
  // Every touch, and every change of screen, starts the clock again: an order is given up only
  // once nobody has touched the kiosk for the store's whole wait, and then not answered whether they
  // are still there.
  const expire = () => {
    if (exiting()) setExiting(false);
    // A card out at the terminal is waited for: its answer is this guest's, however long it takes.
    else if (card() === "busy") return;
    else if (!asking() && (phase() === "ordering" || choosing() !== null)) setAsking(true);
    else {
      setAsking(false);
      void abandon();
    }
  };
  const touch = () => {
    clearTimeout(timer);
    timer = setTimeout(expire, (exiting() ? EXIT_SECONDS : asking() ? STILL_THERE_SECONDS : phase() === "done" ? DONE_SECONDS : abandonSeconds) * 1000);
  };
  createEffect(on([phase, exiting, asking, card, choosing], touch));
  const takeWaits = (session: SessionState) => {
    abandonSeconds = session.kiosk_abandon_seconds ?? 120;
    if (session.card_answer_wait_seconds !== undefined) cardAnswerWaitIs(session.card_answer_wait_seconds);
  };
  const start = async () => {
    const session = await api.session();
    adoptStoreLanguage(session.display_language);
    if (session.signed_in && (session.permissions ?? []).includes(EXIT)) return home();
    if (!session.signed_in) await api.kioskSignIn();
    takeWaits(session);
    const [locale] = await Promise.all([api.locale(), readKioskMenu(), loadKioskReasons()]);
    applyLocale(locale);
    setReady("ready");
  };
  // A kiosk locked to another network address is told so, apart from one that is not a kiosk at all
  // (ADR-0283 decision 2): a manager binds it again where it now is. With no answer, as when the kiosk
  // comes up before the store server after a power cut, it says it is starting and asks again.
  const boot = () =>
    void start().catch((caught) => {
      if (caught instanceof ApiError && caught.status === 403) {
        return setReady(caught.reason === "KIOSK_DEVICE_MOVED" ? "moved" : "not_a_kiosk");
      }
      retry = setTimeout(boot, RETRY_SECONDS * 1000);
    });
  // A read that fails leaves the menu as it was; the next one asks again.
  const readAgain = () => {
    if (ready() !== "ready") return;
    void readKioskMenu().catch(() => undefined);
    void api.session().then(takeWaits, () => undefined);
  };
  createEffect(on(phase, (now) => now === "start" && readAgain(), { defer: true }));
  onMount(() => {
    boot();
    const menuTimer = setInterval(readAgain, MENU_SECONDS * 1000);
    onCleanup(() => {
      clearTimeout(timer);
      clearTimeout(retry);
      clearInterval(menuTimer);
    });
  });
  return (
    <main class="min-h-full p-4" data-outcome="kiosk" onPointerDown={touch} onKeyDown={touch}>
      {/* A kiosk older than its edge is offered a reload only before a guest's first tap. */}
      <ReloadOffer quiet={() => ready() === "ready" && !exiting() && phase() === "start" && choosing() === null} />
      <Switch>
        <Match when={ready() === "waiting"}>
          <p class="p-6 text-center text-lg" role="status" data-outcome="kiosk-starting">{t("kiosk.starting")}</p>
        </Match>
        <Match when={ready() === "not_a_kiosk"}>
          <p class="p-6 text-center">{t("kiosk.not_a_kiosk")}</p>
        </Match>
        <Match when={ready() === "moved"}>
          <p class="p-6 text-center">{t("kiosk.device_moved")}</p>
        </Match>
        <Match when={exiting()}>
          <KioskExit onCancel={() => setExiting(false)} />
        </Match>
        <Match when={ready() === "ready"}>
          <KioskBody onExit={() => setExiting(true)} />
        </Match>
      </Switch>
      <Show when={asking()}>
        <StillThere onKeep={() => setAsking(false)} />
      </Show>
    </main>
  );
}
