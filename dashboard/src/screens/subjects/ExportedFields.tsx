// A subject's exported record (ADR-0076): the fields the server returned, and the same as a JSON file.

import { For } from "solid-js";

import type { SubjectExport } from "../../api/schemas";
import { t } from "../../i18n";
import { Button } from "../../components/ui";

export function ExportedFields(props: { data: SubjectExport; busy: boolean }) {
  return (
    <div class="flex flex-col gap-2">
      <div class="flex items-center justify-between">
        <p class="text-sm font-medium text-ink">{t("subjects.fields")}</p>
        <Button
          variant="secondary"
          disabled={props.busy}
          onClick={() => downloadExport(props.data)}
        >
          {t("subjects.downloadJson")}
        </Button>
      </div>
      <div class="overflow-x-auto">
        <table class="w-full text-start text-sm">
          <thead>
            <tr class="border-b border-line text-ink-muted">
              <th class="py-2 pe-4 font-medium">{t("subjects.field")}</th>
              <th class="py-2 font-medium">{t("subjects.value")}</th>
            </tr>
          </thead>
          <tbody>
            <For each={Object.entries(props.data.fields)}>
              {([key, value]) => (
                <tr class="border-b border-line align-top text-ink">
                  <td class="py-2 pe-4 font-mono text-xs">{key}</td>
                  <td class="py-2 break-all">{value}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </div>
  );
}

// The portability payload as a downloaded JSON file — a client-side blob of what the server returned.
function downloadExport(data: SubjectExport) {
  const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  try {
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = `subject-${data.subject_id}.json`;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
  } finally {
    URL.revokeObjectURL(url);
  }
}
