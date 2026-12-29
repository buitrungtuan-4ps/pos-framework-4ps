// Holds every catalogue before any test runs. The console fetches a language's catalogue when it is
// first wanted (`src/i18n/index.ts`), so `setLocale("vi")` in a browser that has not fetched it yet
// switches a moment later; a test that switches and then reads Vietnamese at once wants the switch
// the page makes once the catalogue is held. `tests/i18n-lazy.test.ts` tests the fetch itself.

import { beforeEach } from "vitest";

import { LOCALES, loadCatalogue } from "../src/i18n";
import { forgetStores } from "../src/lib/registry";

// One test's stores are not the next one's.
beforeEach(forgetStores);

await Promise.all(LOCALES.map((code) => loadCatalogue(code)));

// jsdom has no `showModal()` or `close()`, and every modal of the console opens with the first
// (`src/lib/dialog.ts`). This is the part of the browser's behaviour a unit test can see: the dialog
// is shown, the focus goes to what asks for it and comes back when it closes. What only a browser
// does, the page behind being inert and Tab staying inside, is `tests/replay.spec.mjs`'s to check.
const openers = new WeakMap<HTMLDialogElement, Element | null>();

HTMLDialogElement.prototype.showModal = function showModal() {
  openers.set(this, document.activeElement);
  this.setAttribute("open", "");
  (this.querySelector("[autofocus]") as HTMLElement | null)?.focus();
};
HTMLDialogElement.prototype.close = function close() {
  if (this.hasAttribute("open")) {
    this.removeAttribute("open");
    (openers.get(this) as HTMLElement | null)?.focus?.();
    queueMicrotask(() => this.dispatchEvent(new Event("close")));
  }
};
