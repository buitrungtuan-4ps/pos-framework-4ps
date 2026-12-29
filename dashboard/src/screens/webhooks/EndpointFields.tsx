// What registering a webhook asks for: where to, which events, and whether the store's past goes too.
// The last is off, and its hint says how much it sends (ADR-0032).

import { t } from "../../i18n";
import { CheckboxField, TextArea, TextField } from "../../components/ui";

export function EndpointFields(props: {
  url: string;
  onUrl: (url: string) => void;
  eventTypes: string;
  onEventTypes: (text: string) => void;
  includePast: boolean;
  onIncludePast: (include: boolean) => void;
}) {
  return (
    <>
      <TextField
        label={t("webhooks.urlLabel")}
        type="url"
        placeholder={t("webhooks.urlPlaceholder")}
        value={props.url}
        onInput={props.onUrl}
        hint={t("webhooks.urlHint")}
      />
      <TextArea
        label={t("webhooks.eventTypesLabel")}
        value={props.eventTypes}
        rows={3}
        onInput={props.onEventTypes}
        hint={t("webhooks.eventTypesHint")}
      />
      <CheckboxField
        label={t("webhooks.includePast")}
        checked={props.includePast}
        onChange={props.onIncludePast}
        hint={t("webhooks.includePastHint")}
      />
    </>
  );
}
