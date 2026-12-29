// The kitchen note for the next dish added (ADR-0157). It is taken as the dish is tapped, so a dish tapped
// while the first is still on its way carries none, and a note typed meanwhile stays for the dish after.

import { createSignal } from "solid-js";

export function createNextNote() {
  const [note, setNote] = createSignal("");

  /** Runs `add` with the note typed so far, and gives the note back if the dish was refused. */
  const riding = async (add: (note: string | undefined) => Promise<void>): Promise<void> => {
    const typed = note();
    setNote("");
    try {
      await add(typed.trim() || undefined);
    } catch (caught) {
      // Only where nothing was typed since: that is the next dish's.
      if (note() === "") setNote(typed);
      throw caught;
    }
  };

  return { note, setNote, riding };
}
