// The live link's status and the cloud link and outbox the status bar shows (ADR-0137).

import { api } from "../../api/client";
import type { LinkStatus } from "../../api/live";
import { setState } from "./core";

export function setLink(status: LinkStatus): void {
  setState("link", status);
}

// The cloud link and the outbox, for the status bar (ADR-0137). A failed read keeps the last one:
// a bar that blanked on every blip would flicker exactly when the network is worst.
export async function loadSync(): Promise<void> {
  try {
    setState("sync", await api.sync());
  } catch {
    // Keep the last reading; the next poll tries again.
  }
}
