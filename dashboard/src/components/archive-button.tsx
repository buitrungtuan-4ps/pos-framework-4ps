// The Archive or Restore button of a catalog row. Red words, not a solid red button: that is the
// button inside a question, and this act asks none (`lib/archive.ts`).

import { t } from "../i18n";
import { Button } from "./ui";

export function ArchiveButton(props: { row: { readonly status: string }; busy: boolean; onToggle: () => void }) {
  const archived = () => props.row.status === "archived";
  return (
    <Button variant={archived() ? "secondary" : "danger-ghost"} disabled={props.busy} onClick={() => props.onToggle()}>
      {archived() ? t("catalog.restore") : t("catalog.archive")}
    </Button>
  );
}
