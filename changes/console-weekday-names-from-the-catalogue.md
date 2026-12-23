---
kind: changed
---
- **The console names weekdays from its own catalogue.** A placement's sale windows used the
  browser's weekday names ("Th 2" in Vietnamese) where Campaigns used the glossary's ("T2…CN"); both
  now read the same `weekday.*` strings, so the two screens and the till name a day alike. The
  `HH:MM` and weekday-mask helpers Campaigns and the sale windows each kept are now the one shared
  module the till uses, `packages/shared/time/weekly-windows.ts`.
