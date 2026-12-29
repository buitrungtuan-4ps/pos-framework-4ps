// Toasts and the notification center (ADR-0060, Track F1). One module-level store: any screen calls
// `toast.ok(msg)` / `toast.error(msg)` for a transient confirmation or error. Each shows as an
// auto-dismissing toast AND is kept in a short history the top-bar bell reveals, so a message the
// operator missed is not lost. The primitive lives here; the CRUD kit (F2) routes write outcomes
// through it. Message text is already translated by the caller.

import { createSignal, For, Show } from "solid-js";
import { Portal } from "solid-js/web";

import { t } from "../i18n";
import { topDialog } from "../lib/dialog";
import { useClickOutside } from "../lib/dismiss";
import { useEscape } from "../lib/escape";
import { Icon } from "./icons";

type Tone = "ok" | "danger";
/** A button in the message, for the one thing to do about it: put back what was just done. */
export type ToastAction = { readonly label: string; readonly run: () => void };
type Note = { id: number; tone: Tone; message: string; action?: ToastAction };

const DISMISS_MS = 5000;
// Longer when there is something to press: read it, decide, and reach it by keyboard.
const DISMISS_WITH_ACTION_MS = 12_000;
const HISTORY_MAX = 50;

const [history, setHistory] = createSignal<Note[]>([]);
const [live, setLive] = createSignal<Note[]>([]);
let sequence = 0;

function dismiss(id: number): void {
  setLive((current) => current.filter((note) => note.id !== id));
}

function push(tone: Tone, message: string, action?: ToastAction): void {
  sequence += 1;
  const note: Note = { id: sequence, tone, message, action };
  setHistory((current) => [note, ...current].slice(0, HISTORY_MAX));
  setLive((current) => [...current, note]);
  setTimeout(() => dismiss(note.id), action ? DISMISS_WITH_ACTION_MS : DISMISS_MS);
}

/** The app-wide toast API. */
export const toast = {
  ok: (message: string, action?: ToastAction) => push("ok", message, action),
  error: (message: string) => push("danger", message),
};

function toneClass(tone: Tone): string {
  return tone === "ok" ? "border-ok" : "border-danger";
}

/**
 * The fixed stack of live toasts; rendered once, at the shell root. While a dialog is open the stack
 * is drawn inside it: everything outside is behind it and inert, so a toast there could be neither
 * read out nor dismissed.
 */
export function ToastHost() {
  return (
    <Portal mount={topDialog() ?? document.body}>
    <div class="pointer-events-none fixed inset-x-0 bottom-0 z-(--z-toast) flex flex-col items-center gap-2 p-4">
      <For each={live()}>
        {(note) => (
          <div
            role={note.tone === "danger" ? "alert" : "status"}
            class={`pointer-events-auto flex max-w-md items-start gap-3 rounded-token border bg-surface px-3 py-2 text-sm shadow-overlay ${toneClass(note.tone)}`}
          >
            <span class="flex-1 whitespace-pre-line text-ink">{note.message}</span>
            <Show when={note.action}>
              {(action) => (
                <button
                  type="button"
                  class="shrink-0 rounded-token font-medium text-accent underline"
                  onClick={() => {
                    dismiss(note.id);
                    action().run();
                  }}
                >
                  {action().label}
                </button>
              )}
            </Show>
            <button
              type="button"
              aria-label={t("toast.dismiss")}
              class="shrink-0 rounded-token text-ink-muted transition-colors hover:text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus"
              onClick={() => dismiss(note.id)}
            >
              <span aria-hidden="true">✕</span>
            </button>
          </div>
        )}
      </For>
    </div>
    </Portal>
  );
}

/**
 * The history item an arrow key moves to from `active` (-1 for none) in a list of `len`, wrapping at
 * both ends; `undefined` for any other key or an empty list.
 */
function arrowTarget(key: string, active: number, len: number): number | undefined {
  if (len === 0) return undefined;
  if (key === "ArrowDown") return (active + 1) % len;
  if (key === "ArrowUp") return active <= 0 ? len - 1 : active - 1;
  return undefined;
}

/** The top-bar bell: a count of recent notifications and a dropdown of their history. */
export function NotificationBell() {
  const [open, setOpen] = createSignal(false);
  const [active, setActive] = createSignal(-1);

  // Pressing anywhere else closes it, the way the pickers in the kit already close.
  let container: HTMLDivElement | undefined;
  let bell: HTMLButtonElement | undefined;
  useClickOutside(open, () => container, () => setOpen(false));

  // Escape hands focus back to the bell when it was inside the panel. The history items take focus,
  // so closing the panel under one would otherwise drop focus on the page body — a keyboard user
  // would have to tab in again from the top.
  useEscape(open, () => {
    const hadFocus = container?.contains(document.activeElement) ?? false;
    setOpen(false);
    if (hadFocus) bell?.focus();
  });

  // The arrow keys move focus through the history, not just a highlight: a highlight alone tells a
  // screen reader nothing, and the focused item is what it reads. Each item's `onFocus` records
  // where the cursor is, so the next press continues from there however it arrived.
  const items: HTMLLIElement[] = [];
  const onKeyDown = (event: KeyboardEvent) => {
    if (!open()) return;
    const next = arrowTarget(event.key, active(), history().length);
    if (next === undefined) return;
    event.preventDefault();
    items[next]?.focus();
  };

  return (
    <div class="relative" ref={container} onKeyDown={onKeyDown}>
      <button
        ref={bell}
        type="button"
        aria-label={t("notifications.open")}
        aria-expanded={open()}
        aria-haspopup="true"
        onClick={() => {
          setOpen((value) => !value);
          setActive(-1);
        }}
        class="flex min-h-touch items-center gap-1 rounded-token border border-line bg-surface-raised px-3 text-sm text-ink transition-colors hover:bg-surface focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus"
      >
        <Icon name="bell" class="h-5 w-5 shrink-0" />
        <Show when={history().length > 0}>
          <span class="rounded-full bg-accent px-1.5 text-xs font-medium text-accent-ink">
            {history().length}
          </span>
        </Show>
      </button>
      <Show when={open()}>
        <div
          role="region"
          aria-label={t("notifications.open")}
          class="absolute end-0 z-30 mt-1 w-80 rounded-token border border-line bg-surface shadow-overlay"
        >
          <div class="flex items-center justify-between border-b border-line px-3 py-2">
            <span class="text-sm font-semibold text-ink">{t("notifications.open")}</span>
            <button
              type="button"
              class="rounded-token text-sm text-ink-muted transition-colors hover:text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus disabled:cursor-not-allowed disabled:opacity-50"
              disabled={history().length === 0}
              onClick={() => {
                setHistory([]);
                setActive(-1);
              }}
            >
              {t("notifications.clear")}
            </button>
          </div>
          <Show
            when={history().length > 0}
            fallback={<p class="px-3 py-3 text-sm text-ink-muted">{t("notifications.empty")}</p>}
          >
            {/* `role="list"` is not redundant here: with `list-style: none` Safari drops a `<ul>`'s
                list semantics, and VoiceOver stops announcing the count. */}
            <ul class="max-h-72 overflow-y-auto p-2" role="list">
              <For each={history()}>
                {(note, index) => (
                  <li
                    ref={(el) => (items[index()] = el)}
                    tabIndex={0}
                    onFocus={() => setActive(index())}
                    onBlur={() => setActive(-1)}
                    class={`flex items-start gap-2 rounded-token px-2 py-1 text-sm outline-none transition-colors hover:bg-surface-raised focus-visible:ring-1 focus-visible:ring-focus ${
                      index() === active() ? "bg-surface-raised" : ""
                    }`}
                  >
                    <span
                      aria-hidden="true"
                      class={`mt-1.5 h-2 w-2 shrink-0 rounded-full ${note.tone === "ok" ? "bg-ok" : "bg-danger"}`}
                    />
                    <span class="text-ink">{note.message}</span>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </div>
      </Show>
    </div>
  );
}
