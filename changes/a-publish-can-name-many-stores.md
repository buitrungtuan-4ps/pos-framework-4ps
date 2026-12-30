---
kind: changed
upgrade_note: "`POST /admin/fees/publish` and `POST /admin/settings/publish` take `store_ids`, a list of stores, in place of `store_id`. An empty list is refused. Naming neither still publishes to every store."
---
- **Publishing fees or settings to many stores is one request** that the cloud works through to its
  end, also when the browser tab is closed meanwhile. The console sent one request per store, one after another.
