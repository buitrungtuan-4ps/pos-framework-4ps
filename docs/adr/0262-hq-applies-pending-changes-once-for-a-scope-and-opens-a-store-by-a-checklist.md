# ADR-0262 — HQ applies pending changes once, for one scope, and opens a store by a checklist

**Status** Accepted 2026-12-03 under the owner's approval of UX Phase 2 · **Owner** @maintainers-architecture ·
**Date** 2026-12-03 · UX Phase 2 ("Đường đi cho HQ") · Relates to
[ADR-0033](0033-config-tree.md), [ADR-0122](0122-a-store-group-is-a-delivery-cohort.md),
[ADR-0125](0125-a-release-is-one-decision-many-writes.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md)

## Context

The HQ review (UX Phase 2 input, findings 1, 7, 8, 15 and 31) found that opening a store takes about
16 screens in 6 menu groups and about 14 separate publish buttons, that each screen chooses its scope
differently (Fees: every store / brand / store; Shared settings: four levels; Menu and Tax: the chosen
store only), and that the required order ("store settings → tax → menu → people") is one sentence in
the new-store wizard. Nothing says what a store still lacks, and there is no preset and no "copy from
another store". Today each screen publishes its own node through its own route; a store group fans
one node out (ADR-0122); a release fans nodes × stores out at a moment (ADR-0125).

## Options considered

1. **A new cloud "changeset" resource** holding staged edits, applied by one new route. One audit row,
   survives a reload, but changes the publish model and adds a route, a table and a second way for a
   config version to be born — what ADR-0125 decision 1 rejected.
2. **An instant release** (ADR-0125 with an instant of now). Reuses the activator, but a release cannot
   carry `locale` or `store_profile`, nor a node taken from a source store.
3. **A console-side batch over the existing routes** (chosen). No protocol, route or schema change.

## Decision

1. **The pending-changes bar.** The console shows "● N thay đổi chưa áp dụng → Xem & áp dụng" above
   every screen that edits config, for the chosen scope. N counts `(node, store)` pairs:
   - **Authored on the cloud** (menu, tax, people, floor and stations, reason codes, campaigns, fees,
     channels, shared settings): a pair is pending when `POST /admin/config/preview` answers
     `unchanged: false`. Derived, so it survives a reload and agrees with what each screen says.
     Previews run at most 4 at a time, over at most 50 stores and the nodes a group batch carries
     (13 today); above 50 stores the bar says "nhiều cửa hàng" and the per-screen bars still work.
   - **Form-driven** (`locale`, `store_profile`, capabilities): an edit that is not yet applied is held
     in the console's memory, at most 64 entries, and leaving the page asks first. Nothing is written
     to browser storage.

   "Xem & áp dụng" lists every pair with its preview diff; one **Áp dụng** sends them. Each screen's
   own Apply button stays and does what it does today.
2. **How Apply maps onto today's routes.** Per store, the pairs go in dependency order: `locale` and
   `store_profile`, then `tax`, then `menu`, then the rest (ADR-0122 §7, ADR-0125 decision 6). A store
   is one store's per-node routes; a group is `POST /admin/store-groups/{id}/publish` per node; a brand
   or every store is the per-store routes over the stores it names, 4 stores at a time. Every write is
   the same call the screen's own button makes, so it is checked and audited exactly as today.
3. **When one pair is refused.** Nothing is rolled back: an applied pair is a config version and the
   way back is the settings history (ADR-0095, ADR-0246). The refused pair stays pending with the
   refusal's own words. At the same store, a pair that depends on it (a `menu` after a refused `tax`)
   is not sent and says which pair it waits for; other pairs and other stores carry on. The result
   reads "Đã áp dụng 37 · 2 chưa áp dụng", the ADR-0125 `partial` shape, and offers to retry the rest.
4. **One scope picker.** Every screen that edits config shows "Áp dụng cho: Mọi cửa hàng / Thương hiệu
   / Nhóm / Cửa hàng". A level the screen's data cannot hold is shown disabled with the reason (the
   menu is tenant-wide; ADR-0033 builds no shared Brand layer). Each value says where it comes from
   ("đang lấy từ: Thương hiệu"), read from the layered authoring that ADR-0160 and ADR-0246 already
   resolve. The picker sets the bar's scope; it adds no level.
5. **The "Mở cửa hàng" checklist is read-only readiness**, derived from what the store already runs:
   the node list `GET /admin/stores/{id}/config/nodes`, its devices and activation, and its e-invoice
   symbol. Rows, in the required order: store settings and legal entity · tax rates · menu with prices
   · channels and payments · floor and kitchen · people · devices and activation · e-invoice. Each row
   shows ✓ or ✗ and links to its screen; a row whose prerequisite is ✗ says "Cần làm trước: …". It
   writes nothing and blocks nothing on the server; the server's own prerequisite checks stay the gate.
6. **"Pizza 4P's VN" preset and "Sao chép thiết lập từ cửa hàng…"** fill the authoring of a new store,
   and then show as pending in the bar; neither publishes on its own.
   - The preset holds fixed, public example values: VN tax 8% and 10%, the dine-in / takeaway /
     delivery order types, cash, card and QR tenders, standard reason codes, two kitchen stations
     and the built-in roles.
   - Copy reads the source store's **published** config only, for these nodes: tax, menu assignment,
     channels and payments without credentials, order types, floor template, stations, reason codes,
     capabilities and store-level shared settings.
   - Neither copies people or any PII, the legal entity or tax code, devices or activation codes, the
     e-invoice symbol, or any payment, e-invoice or integration credential. Those rows stay ✗ until
     HQ fills them for the new store.

## Consequences accepted

- No change to a port, `pos-proto`, an event, a route or a migration; the console alone changes.
- A batch is many audit rows, not one: there is no batch id across nodes. A cloud changeset
  (option 1) stays possible later as its own ADR.
- Previews cost up to 13 × 50 cloud computations per scope load; bounded, cached for the page view.
- A form-driven edit not yet applied is lost if the browser closes; the leave warning is the guard.
