---
kind: changed
---
- **The option-group and channel-price previews are priced by POS Cloud.** While the operator
  edits, the console sends the unsaved group or rule to `POST /admin/catalog/quote/drafts` and shows
  what each option comes to on each item, and each item's price on the channel, as the store would
  price them through `pos-core`; it no longer reckons them itself. The store at the top of the
  console supplies the tax table, and a refused draft shows why.
