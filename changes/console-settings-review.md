---
kind: added
upgrade_note: The pending-changes bar now counts a store's register settings as pending when the cloud's settings preview says a publish would change them, and its Áp dụng applies them with a settings publish for the store (ADR-0323, ADR-0326). A value saved with `publish: false` by any client is therefore listed and applied there; nothing else changes for values written and published at once.
---
- **«Xem & áp dụng» lists settings saved and not applied, and applies one change at a time.**
  The pending-changes bar reads the cloud's preview of each store's settings publish, so a
  setting saved without publishing it counts as not applied. The review lists each such setting
  under the scope it is saved at, old → new, with the stores it is not applied at, who saved it
  and when, and who confirmed its notice where it needed one. **Áp dụng thay đổi này** publishes
  the settings of just those stores, and says first which other saved settings that makes live
  too.
