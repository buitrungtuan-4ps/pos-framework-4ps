// What is typed and not saved, anywhere on the page.
//
// A form says so here for as long as it is mounted, and `LeaveGuard` asks before a link, the
// browser's Back or closing the tab throws it away. One list, so a form need not know the router.

import { onCleanup } from "solid-js";

const forms = new Set<() => boolean>();

/** Registers a form: `unsaved` answers whether leaving now would lose something typed in it. */
export function useUnsaved(unsaved: () => boolean): void {
  forms.add(unsaved);
  onCleanup(() => forms.delete(unsaved));
}

/** Whether leaving the page now would lose something typed. */
export const anyUnsaved = (): boolean => [...forms].some((unsaved) => unsaved());
