// Where the operator is, said by the tab and by the focus (WCAG 2.4.1, 2.4.2, 2.4.3).
//
// The console is one document, so a browser does neither by itself: every tab, every history entry
// and every bookmark was called the same, and after a nav click a keyboard or a screen reader was
// still standing on the link, with the whole sidebar between it and the page it had just opened.

import { type Accessor, createEffect, createMemo, createSignal, on, onCleanup } from "solid-js";

import { t } from "../i18n";

const [pageName, setPageName] = createSignal("");

/** Keeps the tab's title as "page · place · console", in the language the console is shown in. */
export function useDocumentTitle(): void {
  createEffect(() => {
    document.title = pageName() ? `${pageName()} · ${t("app.title")}` : t("app.title");
  });
}

/** Names the page for the tab: what it is, then the shop or chain it is about when it has one. */
export function usePageName(parts: Accessor<readonly string[]>): void {
  createEffect(() => setPageName(parts().filter(Boolean).join(" · ")));
  onCleanup(() => setPageName(""));
}

/** How long a screen may take to draw its heading before the focus settles for the page. */
const HEADING_MS = 2_000;

/**
 * Moves the focus to the page's heading, or to the page when it has none. It stays where it is when
 * the page itself has already taken it (a form that opens on its first field) or a dialog holds it.
 */
export function focusPage(page: HTMLElement): void {
  const held = document.activeElement;
  if (held && held !== page && (page.contains(held) || held.closest('[role="dialog"], dialog'))) {
    return;
  }
  const target = page.querySelector<HTMLElement>("h1") ?? page;
  target.tabIndex = -1;
  target.focus();
}

/**
 * {@link focusPage} once the page has a heading. A screen is fetched when it is first opened, so
 * the address changes before there is anything to land on. Returns how to stop waiting. Somebody who
 * moves the focus meanwhile keeps it.
 */
function focusPageWhenDrawn(page: HTMLElement): () => void {
  const from = document.activeElement;
  const stop = () => {
    drawn.disconnect();
    clearTimeout(late);
  };
  const land = () => {
    stop();
    const now = document.activeElement;
    if (now === from || now === null || now === document.body) focusPage(page);
  };
  const drawn = new MutationObserver(() => page.querySelector("h1") && land());
  const late = setTimeout(land, HEADING_MS);
  if (page.querySelector("h1")) land();
  else drawn.observe(page, { childList: true, subtree: true });
  return stop;
}

/**
 * Follows a move from one screen to another with the focus. `screen` is the screen's id, not its
 * address: another chain or store chosen in the header is the same screen, and the person is still
 * in the header.
 */
export function useFocusOnPageChange(screen: Accessor<string | undefined>, page: () => HTMLElement | undefined): void {
  let stop = () => {};
  onCleanup(() => stop());
  createEffect(
    on(
      // A memo, so an address that changes within one screen is no change here.
      createMemo(screen),
      () => {
        stop();
        // After this change is drawn, so a heading found is the new screen's.
        queueMicrotask(() => {
          const element = page();
          if (element) stop = focusPageWhenDrawn(element);
        });
      },
      { defer: true },
    ),
  );
}
