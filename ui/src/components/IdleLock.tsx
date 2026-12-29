import { Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { useLocation } from "@solidjs/router";

import { ApiError, api, type SignInResult } from "../api/client";
import { CodePad } from "./CodePad";
import { t } from "../i18n";
import { errorMessage } from "../lib/errors";
import {
  employeeId,
  idleLockSeconds,
  loadSession,
  lockTill,
  locked,
  rememberedCode,
  signedIn,
  signedInAs,
} from "../state/session";
import { BEFORE_PAIRING, BOARDS, useTurnedAway } from "../state/turned-away";

// The till's idle lock (ADR-0160 decision 2, `docs/pos-spec.md` §16 "device screen lock after N idle
// minutes, unlocked by PIN"). After `session.idle_lock_seconds` with no touch, key, click or scroll,
// the till signs its person out on the store server and covers the screen until a PIN opens it.
//
// # Why the screen stays underneath
//
// The lock covers the screen rather than leaving it. A pay screen holds a split's taken shares until
// the last one lands (`Pay.tsx`), and cash already handed over must still be on screen when the
// person comes back. So the screen keeps its state under the lock, inert, and the person carries on
// where they were. The sign-in itself is gone: the edge refuses every command from this device until
// a PIN signs it in again, so the covered screen cannot be used by whoever finds the till.
//
// # Where it never locks
//
// The kitchen board and the pass are read from across a kitchen, with nobody's hands on them, and a
// board that locked mid-service would hide the food. The screens before anyone signs in have nobody
// to lock out. A store that publishes `0`, the default, never locks.
//
// The same lock covers a till whose sign-in lapsed on the store server (`../state/turned-away.ts`).
//
// # Why it is a modal dialog, opened last
//
// A sheet or dialog the screen had open (the item chooser, a void's sheet) is a native `<dialog>`
// in the browser's top layer, which paints over anything in the page however it is stacked, and
// makes everything outside it inert. A lock drawn in the page would sit under that sheet, half
// hidden, and could not take the PIN that opens it. So the lock is itself a `<dialog>` opened with
// `showModal()` when the till locks: the last modal opened is the top one, everything under it —
// an open sheet included — is inert, and the sheet is still there, as typed, once the PIN lifts the
// lock (ADR-0320 decision 6). Escape does not close it. Focus starts on the title, as it did before
// the lock was a dialog: a PIN field focused on opening would raise a phone's keyboard over the lock
// (ADR-0321 decision 10).

/** The screens nobody stands at, or where nobody is signed in yet. */
const NEVER_LOCKS: readonly string[] = [...BOARDS, ...BEFORE_PAIRING, "/signin"];

/** Whether the idle lock applies on `pathname`. */
export function locksHere(pathname: string): boolean {
  return !NEVER_LOCKS.some((path) => pathname === path || pathname.startsWith(`${path}/`));
}

/**
 * Opens the lock as the top modal once it is in the document. A `ref` runs before its element is
 * inserted, so the call waits for the end of the task that draws it; leaving the document closes it.
 */
function openModal(dialog: HTMLDialogElement): void {
  queueMicrotask(() => {
    if (dialog.isConnected && !dialog.open) {
      dialog.showModal();
    }
  });
}

/** What the lock says of a PIN that did not open it. */
function whyRefused(result: Extract<SignInResult, { ok: false }>): string {
  if (result.outcome === "locked_out") {
    return t("signin.locked");
  }
  return typeof result.remaining === "number"
    ? t("signin.wrong_remaining", { count: result.remaining })
    : t("signin.wrong");
}

/** What says a person is at the till. A scroll counts: someone reading a long order is using it. */
const ACTIVITY = ["pointerdown", "keydown", "touchstart", "wheel"] as const;

export function IdleLock() {
  const location = useLocation();
  // The lock's own form, as the sign-in screen's: the code (when the till does not know it), the
  // PIN, and which of the two the on-screen pad types into.
  const [code, setCode] = createSignal("");
  const [pin, setPin] = createSignal("");
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [filling, setFilling] = createSignal<"code" | "pin">("pin");
  // The PIN field, so a refusal can hand the cursor back to it.
  let pinField: HTMLInputElement | undefined;
  // Who was signed in when the till locked, so the PIN that opens it can be told from someone
  // else's.
  let lockedFor: string | null = null;

  // When a person last touched the till, by the page's own clock.
  let lastActive = Date.now();
  let timer: ReturnType<typeof setTimeout> | undefined;

  const armed = () =>
    !locked() && signedIn() && idleLockSeconds() > 0 && locksHere(location.pathname);

  // One timer, set for when the till would next have sat idle long enough. A touch only moves
  // `lastActive`; the timer then finds it too early and sets itself again for what is left, so a
  // busy till is not clearing and setting a timer on every tap.
  const schedule = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
    if (!armed()) {
      return;
    }
    const span = idleLockSeconds() * 1000;
    timer = setTimeout(
      () => {
        timer = undefined;
        if (!armed()) {
          return;
        }
        if (Date.now() - lastActive >= span) {
          void lock();
        } else {
          schedule();
        }
      },
      Math.max(span - (Date.now() - lastActive), 0),
    );
  };

  const touched = () => {
    lastActive = Date.now();
    if (timer === undefined) {
      schedule();
    }
  };

  // Signed in, a new window, another screen, the lock lifted: the count starts again from now.
  createEffect(
    on([signedIn, idleLockSeconds, locked, () => location.pathname], () => {
      lastActive = Date.now();
      schedule();
    }),
  );

  onMount(() => {
    for (const name of ACTIVITY) {
      window.addEventListener(name, touched, { capture: true, passive: true });
    }
  });
  onCleanup(() => {
    for (const name of ACTIVITY) {
      window.removeEventListener(name, touched, { capture: true });
    }
    if (timer !== undefined) {
      clearTimeout(timer);
    }
  });

  const cover = () => {
    lockedFor = employeeId();
    lockTill();
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
    setCode(rememberedCode() ?? "");
    setFilling(rememberedCode() === null ? "code" : "pin");
  };

  const lock = async () => {
    cover();
    // Signed out on the store server, so nothing can be done from this device without a PIN. A
    // sign-out that does not arrive leaves the screen locked all the same, and the edge's own idle
    // window then signs the device out.
    await api.signOut().catch(() => undefined);
  };

  useTurnedAway(() => location.pathname, locksHere, cover);

  // Whether the person's code is known, so the lock asks for their PIN alone.
  const knowsCode = () => rememberedCode() !== null;

  const unlock = async () => {
    setError(null);
    setBusy(true);
    const attempted = pin();
    const typed = code().trim();
    try {
      const result = await api.signIn(typed, attempted);
      if (result.ok) {
        // Someone else signed in: their till starts afresh, as after a sign-out, rather than on the
        // screen of the person before them.
        if (lockedFor !== null && result.employeeId !== lockedFor) {
          window.location.replace("/");
          return;
        }
        // The same person: read the session again before the lock lifts, so what they may do is
        // the store's current answer and not what the lock forgot (ADR-0158 decision 6).
        await loadSession();
        signedInAs(typed, result.employeeId);
        setPin("");
        return;
      }
      setError(whyRefused(result));
      if (pin() === attempted) {
        setPin("");
      }
      pinField?.focus();
    } catch (caught) {
      if (caught instanceof ApiError && caught.isUnauthorized) {
        window.location.replace("/pair");
        return;
      }
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  const padValue = () => (filling() === "code" ? code() : pin());
  const padChange = (next: string) => {
    if (filling() === "code") {
      setCode(next);
    } else {
      setPin(next.replace(/\D/g, ""));
    }
  };

  return (
    <Show when={locked()}>
      <dialog
        ref={openModal}
        class="m-0 h-full max-h-none w-full max-w-none overflow-y-auto border-0 bg-canvas p-0 text-ink backdrop:bg-canvas"
        aria-labelledby="lock-title"
        data-outcome="locked"
        onCancel={(event) => event.preventDefault()}
      >
        <section class="mx-auto max-w-sm p-4 terminal:grid terminal:max-w-4xl terminal:grid-cols-2 terminal:items-start terminal:gap-8">
          <div>
            <h1 id="lock-title" class="mb-4 text-lg font-semibold outline-none" tabindex={-1} autofocus>
              {t("lock.title")}
            </h1>
            <p class="text-ink-muted">{knowsCode() ? t("lock.hint") : t("lock.hint_code")}</p>

            <Show when={!knowsCode()}>
              <label class="mt-3 block text-ink-muted" for="lock-code">
                {t("signin.code")}
              </label>
              <input
                id="lock-code"
                autocomplete="username"
                class="mt-1 w-full rounded-token border border-line bg-surface p-3 text-lg"
                value={code()}
                onFocus={() => setFilling("code")}
                onInput={(event) => setCode(event.currentTarget.value)}
              />
            </Show>

            <label class="mt-3 block text-ink-muted" for="lock-pin">
              {t("signin.pin")}
            </label>
            <input
              id="lock-pin"
              ref={pinField}
              type="password"
              inputmode="numeric"
              autocomplete="current-password"
              class="mt-1 w-full rounded-token border border-line bg-surface p-3 text-center text-xl tracking-code tabular-nums"
              value={pin()}
              onFocus={() => setFilling("pin")}
              onInput={(event) => setPin(event.currentTarget.value.replace(/\D/g, ""))}
            />

            <Show when={error()}>
              {(message) => (
                <p
                  class="mt-3 rounded-token border border-danger px-3 py-2 text-danger"
                  role="alert"
                >
                  {message()}
                </p>
              )}
            </Show>

            <button
              id="lock-submit"
              type="button"
              class="mt-4 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
              disabled={busy() || code().trim().length === 0 || pin().length === 0}
              onClick={() => void unlock()}
            >
              {t("lock.unlock")}
            </button>
            <button
              id="lock-someone-else"
              type="button"
              class="mt-3 min-h-touch w-full rounded-token border border-line px-3 text-ink"
              onClick={() => window.location.replace("/signin")}
            >
              {t("lock.someone_else")}
            </button>
          </div>

          <CodePad
            id="lock-pad"
            value={padValue()}
            onChange={padChange}
            mode={filling() === "code" ? "text" : "digits"}
            label={filling() === "code" ? t("signin.pad_code") : t("signin.pad_pin")}
          />
        </section>
      </dialog>
    </Show>
  );
}
