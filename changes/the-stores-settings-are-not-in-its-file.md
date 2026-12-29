---
kind: removed
upgrade_note: "Remove `sign_in_idle_timeout_minutes`, `font_size_dots` and any `backup_interval_hours` other than `0` from each store's `config.toml` before installing this release: a store server whose file still sets one does not start, and says which. Set `session.sign_in_idle_timeout_minutes`, `printing.font_size_dots` and `backup.interval_hours` in the console instead."
---
- **Three settings are read from the console alone.** How long a signed-in till may sit unused, how
  large the store draws what a printer cannot print, and how many hours apart it ships its archive no
  longer have a second place in `config.toml`. `backup_interval_hours = 0` stays: it is the one way to
  switch archiving off.
