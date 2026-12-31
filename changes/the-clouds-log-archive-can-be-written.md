---
kind: fixed
---
- **The cloud database no longer piles up its log on its own disk** (ADR-0388): its archive folder could
  not be written, so every attempt to archive failed.
