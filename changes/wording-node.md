---
kind: added
upgrade_note: "A new settings node `wording` (`till` at any scope, `console` and `reviewed_languages` at the tenant), two setting kinds `SETTING_KIND_WORDING` and `SETTING_KIND_LANGUAGE_LIST`, and three refusal reasons on `PUT /admin/settings` (`UNKNOWN_MESSAGE_KEY`, `ARGUMENTS_CHANGED`, `MESSAGE_KEY_FIXED`), all additive (ADR-0273). Nothing changes until HQ writes a text; an edge on an older release ignores the node."
---
- **HQ can correct the till's and the console's words as published configuration.** A text set
  for a language and message key replaces the shipped catalogue's message. The cloud takes only a
  key the catalogue has, with its English message's arguments and no markup, and a store runs
  each key's most specific scope (ADR-0273).
