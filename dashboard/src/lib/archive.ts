// Archiving a row of the catalog, and the way back.
//
// An archive like a menu's or a tax class's changes nothing a store runs until the next apply, and
// it can be undone, so it does not ask (`docs/ui-ux.md` §5): it happens, and its message offers
// Undo. The undo writes at the version the archive itself answered, so if somebody changed the row
// in between it is refused as any other late save is, and nothing of theirs is lost.

import { toast } from "../components/Toast";
import { t } from "../i18n";

type Status = "active" | "archived";

/** What the operator is told, by what was done. */
export interface ArchiveWords {
  readonly archived: string;
  readonly restored: string;
}

/** Archives `row`, or restores one already archived, through the screen's own `write`, which answers the row it saved or `null`. */
export async function toggleArchived<T extends { readonly status: string }>(
  row: T,
  write: (row: T, status: Status) => Promise<T | null>,
  words: ArchiveWords,
): Promise<void> {
  const archiving = row.status !== "archived";
  const saved = await write(row, archiving ? "archived" : "active");
  if (saved === null) {
    return;
  }
  if (archiving) {
    toast.ok(words.archived, { label: t("action.undo"), run: () => void toggleArchived(saved, write, words) });
  } else {
    toast.ok(words.restored);
  }
}
