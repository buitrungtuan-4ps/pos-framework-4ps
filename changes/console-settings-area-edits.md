---
kind: added
upgrade_note: The Settings area (`/settings`) now saves an owner's or an admin's edit without publishing it (`publish: false`, ADR-0323); the change reaches the stores only once it is applied from «Xem & áp dụng». Shared settings still publishes on save, unchanged.
---
- **Settings are changed in the Settings area, saved first and applied from the review.** For
  an owner or an admin, a setting of one field (on/off, a choice, a whole number) is edited on its
  row and **Lưu** saves it, without publishing, at the place the pending-changes bar's **Áp dụng
  cho** names. A row the store has not received yet says **Đã lưu, chưa áp dụng**, old → new,
  with **Hoàn tác**, which puts the store's saved value back to what it runs. «Xem & áp dụng»
  makes it live, one change at a time if wanted. A row now says what the store runs from its
  published configuration, and where its saved value comes from. Lists and templates, and every
  setting for Ops and Viewer, still link to Shared settings, which keeps its publish buttons.
