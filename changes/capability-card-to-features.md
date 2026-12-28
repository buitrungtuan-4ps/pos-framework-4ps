---
kind: changed
upgrade_note: Configuration (/settings/advanced, and /config, which still redirects) no longer publishes capability switches and has left the Technical menu; switch a capability in Settings, under Features, by saving a draft and applying it. The admin API is unchanged.
---
- **Capabilities are switched in one place, the Settings area's Features group.** Configuration's
  direct-publish card is gone (ADR-0342): turning a capability off is the area, Features, a preset,
  Save draft and Apply, five clicks, and the draft survives a reload and shows a second admin who
  saved it. A group's draft row shows what Apply changes as soon as it opens, and says when it has
  applied. The raw configuration is opened from Settings, under Advanced, rather than from the
  Technical menu (UI standard v2 step 4.9).
