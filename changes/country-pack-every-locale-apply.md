---
kind: fixed
---
- **A store's country pack settings are filled however its locale is applied.** Applying a locale
  draft in the Settings area, or a locale from the pending-changes bar, now fills the settings the
  country's pack gives a store (Vietnam's 20,000 ₫ over/short) where no scope sets them, as Store
  settings' own publish always did. The values are saved without publishing and the store is
  published once, rather than once per value. The Store profile group offers "N country defaults
  not set — Fill" while any is still unset, so a refused fill can be retried.
