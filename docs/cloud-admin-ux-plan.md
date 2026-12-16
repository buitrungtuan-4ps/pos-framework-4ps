# Cloud admin console — complete overhaul plan (v2)

**Status** Proposed · **Owner** @maintainers-cloud · **Last reviewed** 2026-09-14

Tracks F, G, M and O have since been delivered; §1's verdict table is the state of the console
as v2 found it, not as it stands. **[Wave 3](#wave-3--measured-on-a-running-console-2026-09-09)**
was the assessment written from the running product rather than from the code.
**[Wave 4](#wave-4--the-console-as-an-end-user-sees-it-2026-09-14)**, after it, is the current
one — the console scored as an end user would score it, the owner's eight decisions, and the
eight-PR task list awaiting approval.

Version 2 of the console plan. Version 1 (the A0–A8 roadmap) framed the problem — one context
contract, everything as master data, one screen pattern — and it survives here intact. What changed:
v2 is grounded in an **exhaustive code audit** (8 parallel review passes, 154 findings, every one
cited to file and line) that measured the console against a framework-standard multi-tenant admin
(Shopify admin / Stripe dashboard / Toast back office class). The audit found that A0–A8 under-scoped
three whole pillars — **fleet observability, audit trail & multi-admin identity, and the media/file
rail** — and surfaced **seven real functional bugs** to fix immediately. This document is the complete
plan: the verdict, the bugs, the gap map, the target standard, and a re-cut roadmap in four tracks.

Companions: `docs/roadmap.md` (runtime to pilot-ready — done), `docs/ui-ux.md` (design principles).
Each phase lands as reviewed PRs; contract changes get ADRs.

---

## 1. Verdict — the direct answer to "is it complete?"

| Question | Verdict | Evidence (from the audit) |
|---|---|---|
| **Dễ sử dụng (usable)?** | **No — internal-ops-tool maturity.** | No screen loads data on mount (every screen sits blank behind a manual "Load" button); zero confirm dialogs anywhere (revoke key / delete webhook / reject device fire on first click); one shared `busy` flag disables every button on a screen during any single call; editing panels sit at the bottom of a card with no scroll-into-view; no toasts — outcomes vanish on navigation. |
| **Master data đầy đủ (complete)?** | **No — 2 of 12 domains.** | Present: Organization, Catalog & pricing. Missing entirely despite the runtime already supporting them: employees + PIN, roles/permissions, campaigns/vouchers, inventory/BOM/86, floor plan & tables, kitchen stations & printer routing, tax-rate tables, receipt templates/branding, payment methods, channel policies, suppliers (light), multilingual names. |
| **Tính năng CRUD đầy đủ (dropdown, drag-drop, edit/add/delete…)?** | **No.** | Dropdowns: yes, pervasive (ADR-0065 killed ULID entry). Drag-and-drop: **zero in the whole app** — every ordering is a hand-typed integer, and the Layout editor designs a POS touch screen with **no visual grid at all**. Search/filter/sort/pagination: **zero on any list** (client and server). Bulk actions: none. Delete: no confirmation, no undo. Read-one endpoints: none. Update: full-replace PATCH, last-write-wins, no concurrency token. |
| **Admin nắm được toàn hệ thống, xử lý kịp thời?** | **No — effectively blind.** | The cloud never observes store liveness (no heartbeat, no last-seen column anywhere); no fleet-health screen; **0 of 6** of the archive's mandatory minimum alert set implemented; no alerting channel of any kind; relay queue depth invisible; OTA has no report-back (the cloud never learns what version a device runs); reconciliation has **no edge caller** — it never actually runs. |
| **Audit trail đầy đủ?** | **No — none.** | No audit table in any of 17 migrations; ~60 admin write routes record nothing; **one anonymous super-admin enforced at schema level** (`boolean PRIMARY KEY CHECK (id)`), so attribution is impossible by construction; catalog UPDATEs destroy prior values (a price change is unrecoverable); config versions keep history but expose no author, no browse, no diff, no rollback endpoint. |
| **Performance?** | **Built to a "tens of rows" assumption.** | ~20 unbounded list endpoints (no LIMIT anywhere); full-tenant refetch of six collections after every single mutation; 10k items would ship the whole master per request and render 100k+ DOM nodes; projector does a serial O(stores) sweep plus a `SELECT DISTINCT` full scan every 30 s; no compression/timeout/body-limit layers in the binary; no cache headers on hashed assets. Good bones: materialized rollups (<10 ms reads), parallel in-screen fetches, tenant indexes, 216 KB bundle. |
| **International adaptive?** | **Foundation strong, multi-country thin.** | Genuinely bilingual (en+vi at 100% key parity, ICU runtime, CI-enforced string extraction). But: locale not persisted (resets to en every load); money formatting breaks for fractional currencies; currency is a free-text field; zero date/timezone handling; translation-grid columns hardcoded to en/vi (cannot add ja/ko); the whole `pos-country` locale-pack framework is invisible to the cloud; no per-locale item names; no RTL. |

**Overall:** the delivery rails (config tree, publish, compile, event log, rollups) are
production-shaped; the console on top of them is roughly 30% of a complete admin dashboard.

---

## 2. Fix now — real bugs the audit found (F0)

Not UX opinions; functional defects, each small enough to fix immediately:

1. **A tenant cannot be created from the UI at all.** `api.createTenant` exists in the client and is
   called by zero screens; the ContextPicker's empty state offers no create. First-run is a dead end
   without curl. *(ContextPicker.tsx, client.ts)*
2. **The context-gate ULID error** (v1's A0): scoped screens fire requests with an empty tenant/store
   id and surface `… is not a ULID`. One shared guard + "choose a store to continue". *(session.ts)*
3. **New-store wizard duplicates stores**: Back from step 2 then Next calls `createStore` again with
   no idempotency guard. *(NewStore.tsx:64-81)*
4. **Session death mid-edit is unhandled**: `ApiError.isUnauthorized` is defined and consumed
   nowhere; when the absolute 8 h TTL lapses, every action fails with a raw "unauthorized" banner
   instead of a re-login redirect preserving work. *(client.ts)*
5. **Webhook re-enable is impossible**: the dispatcher auto-disables a failing endpoint (correct) but
   no admin route or button can re-enable it — delete-and-recreate rotates the secret. *(http.rs)*
6. **No screen auto-loads** — add fetch-on-mount everywhere (with loading skeletons), retire the
   "Load" buttons.
7. **Static assets ship with no cache headers** despite content-hashed filenames — one line
   (`cache-control: immutable`) per hashed asset. *(assets.rs)*

Two larger correctness gaps discovered by the audit are scheduled into their tracks below, flagged
here because they are silent no-ops today: **published capability flags never reach the running
store** (`session_from_config` rebuilds only the `menu` node, so flag publishes do nothing → M8), and
**QR table tokens cannot be minted outside tests** (no admin route/UI calls `mint_table_token`, so QR
ordering is unusable in production → M2).

---

## 3. Gap map — what the audit measured, per pillar

154 findings across 8 dimensions. Summary per pillar (details in the audit digest; every finding has
file:line evidence):

### 3.1 Screen interactions (22 findings)
Present: dropdown pickers everywhere, inline rename, archive/restore, per-channel price sheet, empty
states, a genuinely good 3-step New-store wizard, WCAG-audited tokens.
Missing, cross-cutting: auto-load on mount · confirm dialogs (zero) · search/filter/sort/pagination
(zero) · bulk actions · optimistic updates (full refetch per mutation; one `busy` flag freezes the
whole screen) · field-level validation (all errors are one shared banner showing raw backend strings)
· drag-and-drop (zero; all ordering is typed integers) · modals (zero; bottom-of-card editor panels
with no focus move) · Enter-to-save/Escape-to-cancel on inline edits · ULIDs still *displayed*
pervasively (and are the *only* identity for API keys and device proposals). The Catalog screen is an
1801-line single page stacking nine editors; the Layout editor has **no visual preview** of the grid
it edits.

### 3.2 Admin API (27 findings)
Dominant pattern: create + unpaginated tenant-scoped list + full-record PATCH, archive via status.
Missing: read-one on **every** entity · pagination/limit/cursor on **every** list · server-side
search/filter/sort · batch/bulk (incl. bulk price update; publish pays an N+1 per-menu placement
loop) · structured error envelope (admin errors are plain-text sentences; the AIP-193 envelope exists
for /v1 but not /admin) · partial PATCH + ETag/If-Match (all writes are last-write-wins) · API-key
names/labels · webhook update/rotate/ping/enable · activation-code listing · config version
list/diff/rollback routes · the /admin surface in OpenAPI (no machine contract, no drift gate).

### 3.3 Master data (17 findings) — the runtime is dramatically ahead of the console
pos-core ships a **complete permission catalogue (23 permissions, role matrix)**, a **finished
campaign engine (5 kinds, schedules, quotas, vouchers)**, **full inventory (per-item and per-modifier
BOM, five ledger kinds, auto-86)**, and table/station flows — none of it authorable. The edge
hardcodes an 8-table floor and station "S01" *"until the store's real layout syncs from config"*.
TaxClass is a name-only label; the per-(class × channel) rate table has no editor and is never read
by the edge session. BrandRecord is name+status — no logo, no receipt template. Payment methods,
channel enablement, vendor policies: config-JSON-only theoretical paths, nothing validated, nothing
read. Suppliers: unmodeled (lightweight reference only — full purchasing stays ERP territory, spec
§19). Customers/loyalty: correctly out of scope.

### 3.4 Observability & alerting (24 findings)
The only working view is per-store daily event counts behind a manual Load. Missing: fleet-health
overview · store online/offline & last-seen (never observed) · the six-item minimum alert set (0/6:
store offline, e-invoice backlog, invoice range nearly exhausted, disk, clock drift, print-error
spike) · any notification channel (email/webhook/Zalo/Telegram/in-console) · config-version-held per
store (the pull protocol carries it; the handler discards it) · relay queue depth/age per store · OTA
report-back (CloudSync exposes only activate/fetch_update — the cloud never learns installed
versions or self-test failures) · reconciliation scheduler and **any edge caller** · webhook delivery
lag (cursor is in the wire type, never rendered) · JetStream 80% capacity check (primitive exists,
never called) · clock-drift alarm (computed, delivered to no one) · remote log tail · real-time
updates in the console (no WS/SSE/polling) · background-task health surfacing · admin-action audit.

### 3.5 Audit trail & identity (12 findings)
Single anonymous super-admin **enforced by schema** · no audit_log table · no actor parameter on any
store seam (`authenticate_session` returns `()`) · catalog UPDATEs overwrite in place, placements
hard-DELETE · timestamps exist in every table but no Rust record surfaces them · config history is
append-only (good foundation) but exposes no author/browse/diff/rollback · sessions have no listing
or revocation, no IP/UA, absolute TTL only · device approve/reject records when, never who · the
break-glass reset leaves no in-database trace. Contrast: the *domain* event log is audit-grade — the
pattern exists in this codebase; it was never applied to the control plane.

### 3.6 Performance (22 findings)
Good: rollup reads, incremental projector cursor, tenant-scoped + partial indexes, cheap session
check, small no-VDOM bundle, compile-at-publish. Scale blockers: unbounded lists end-to-end ·
full-tenant refetch per mutation · items table renders every row (~10 interactive elements each) ·
O(n) `find()` name resolution per cell (O(items×placements) renders) · projector serial sweep +
`SELECT DISTINCT` over the events table every 30 s (should read the registry) · rollup blob keeps
every trading day ever, rewritten whole every pass, shipped whole to Reports (no date range) ·
compiled MenuBook duplicated into every store's config blob (multi-MB at 10k items; no delta) · no
compression/timeout/body-limit tower layers · no asset cache headers · no code splitting · `ORDER BY
created_at` uncovered by indexes · context picker refetches the world on every open · zero request
metrics.

### 3.7 i18n & multi-country (20 findings)
Present: ICU runtime with typed keys, en+vi at 100% parity with idiomatic Vietnamese, language
switcher, en-fallback floor, CI string-extraction lint, Vietnamese glyph coverage. Missing: locale
persistence/detection (resets to en) · endonym labels ("Tiếng Việt") and localized `<title>` ·
locale-pack-aware *typography* (money reads the published `currency_exponent` since ADR-0135, but
grouping is still the reader's browser locale rather than the store's published `number_format`) ·
any date/timezone handling · dynamic translation-grid locales (en/vi
hardcoded — ja/ko invisible) · country modules/locale packs surfaced in the cloud (the Rust framework
exists; pos_cloud builds no CountryRegistry) · tax-rate table editor · per-locale item/menu names ·
translated names flowing into the compiled MenuBook · CSV import/export + completion % for the grid ·
RTL (logical properties) · Intl.Collator sorting.

### 3.8 Completeness critic (10 findings the first seven passes missed)
Tenant-creation dead end (above) · PDPD/GDPR **data-subject request tooling** (the masking machinery
exists; there is no lookup/export/erase-by-subject surface — rights PDPD Decree 13/2023 grants) ·
**zero file I/O platform-wide** (no upload or CSV/XLSX export anywhere; spec §16's menu import
unimplementable) · **the ADR-0042 image pipeline is dead code** (no upload route, no storage wiring,
no image field on CatalogItem, no media UI) · session-security residuals (absolute TTL, no sliding
renewal, no security headers, no TOTP recovery, unauth handling unused) · no global search / command
palette / keyboard-shortcut layer (mouse-only console) · no scheduled/effective-dated publishes (a
Tet menu needs a human awake at midnight) · no toast/notification-center primitive · no in-app help
or version visibility (five operator guides ship in-repo, linked from nowhere) · responsive
foundation present but thinning (context picker unusable at 360 px).

---

## 4. The target standard — the console contract

One sentence per rule; every phase below builds toward all of them.

**Interaction contract (every screen):** loads on navigation (skeleton, no Load button) · every list
is searchable, sortable, filterable, paginated (server-side), virtualized past ~200 rows · every
entity follows List → Detail (tabs: related entities + audit trail) → Edit (field-level validation,
partial save, optimistic concurrency) · every destructive action confirms (typed-name confirm for
high-risk) and archives rather than deletes where the domain allows · everything orderable is
drag-and-drop with live preview (layout grid, menu sections, taxonomy) · ids render as names that
link; ULIDs live in a copyable "technical details" disclosure · outcomes are toasts + a notification
center, not vanishing banners · Ctrl/Cmd-K command palette (jump to entity/screen) · keyboard
complete (Enter saves, Escape cancels, dialogs trap focus) · responsive to 360 px.

**Data contract (every entity):** master data, versioned, validated, delivered over the config
tree/publish rails · read-one + paginated-list + partial-PATCH + archive endpoints · created/updated
at/by surfaced · every write audited (actor, action, old → new) · importable/exportable (CSV/XLSX)
where tabular · effective-dating for anything price- or menu-shaped.

**Operations contract:** the fleet's live state is one screen away (online/offline, last sync,
config version held, queue depth, device versions) · every documented alert exists, is stored, and
reaches an admin through at least one channel · every remediation lever in the server has a button
(rollup reset, webhook re-enable, OTA kill switch, config rollback) · the console itself is observed
(request latencies, task health).

**International contract:** locale persists per admin and is detected on first visit · a new locale
is a data drop, never a deploy (dynamic grid columns, per-locale entity names) · money always renders
via the store's locale pack (currency, exponent, separators) and is entered through a currency-aware
field · times render in the store's timezone with the business date · countries/locale packs/tax
tables are managed master data · layouts tolerate +30% text and are logical-property-ready for RTL.

**Performance targets (NFRs):** any list P95 < 500 ms server-side at 10k items / 1000 stores (≤100
rows/page) · screen interactive < 1 s on the pilot VPS · one mutation refetches only what changed ·
projector tick O(changed stores), not O(events) · publish does not materialize a full tenant ·
per-route latency histograms exist before the fleet does.

---

## 5. The roadmap, re-cut — four tracks

v1's A0–A8 maps into this; nothing is dropped. Sizes: S ≈ one PR · M ≈ a few · L ≈ many.
**Recommended order: F0 → F1 → F2 → G1 → O1 → G2 → M1 → M8 → M2 → O2 → M4 → M5 → M3 → O3 → M6 → M7 → O4 → P2 → F3.**

> **These `O` ids are this plan's own.** [`roadmap-v3.md`](roadmap-v3.md) §A·P4 uses `O1`–`O5` for a different
> set — alert-delivery webhook, printer transport, WAL shipping, JetStream probe, `/internal` auth — and always
> writes them with the `A·P4` prefix; [`production-readiness.md`](production-readiness.md) uses `O1`–`O6` for a
> third. A bare `O2` is ambiguous across the three; say which document you mean.
(F-track first because every later screen is built from its parts; G1 before G2 because audit needs
actors; O1 early because fleet blindness is the operational risk.)

### Track F — Foundations (was A0/A1/A2)

| Phase | Scope | Size |
|---|---|---|
| **F0 · Fix now** | The seven bugs of §2: tenant-create UI, context gate, wizard idempotency, session-expiry redirect, webhook re-enable (route + button), auto-load everywhere, asset cache headers. | **S–M** |
| **F1 · Console shell** | Grouped scope-aware nav (§4 of v1), URL-encoded context (`/t/:tenant/…` + `?store=` — see the note below), breadcrumbs, org switcher with search + caching, toast + notification-center primitives, command palette (screens + entities), locale persistence + endonyms + localized title, in-app help links to the shipped guides, version footer. | **M** |
| **F2 · CRUD kit + API foundation** | Components: DataTable (server search/sort/pagination, virtualization, bulk-select), FormField (label+control+field error, aria-invalid), ConfirmDialog (typed-name for high-risk), Modal/Drawer, StatusBadge, EmptyState, dnd-list primitive, "technical details" ULID disclosure. API: pagination/filter/sort/q params + read-one on every entity; true partial PATCH + ETag/If-Match; AIP-193 structured errors on /admin; API-key labels; `(tenant_id, created_at)` indexes; compression/timeout/body-limit layers; /admin in OpenAPI with drift gate. Migrate Stores, Devices (merge proposals + registry into one Devices area), ApiKeys, Webhooks, Translations onto the kit. Perf wave 1 lands here. | **L** |
| **F3 · Catalog & Layout rebuild** | Split the 1801-line Catalog into kit-based sub-screens (Items / Menus / Modifiers / Taxonomy / Tax classes) with search + bulk price editing; rebuild Layout as a **visual drag-and-drop grid** with device-shaped preview, collision detection, copy-between-channels; drag-to-reorder sections and taxonomy; currency-aware price fields. (Sequenced last in F because it consumes everything F2 builds.) | **L** |

### Track G — Identity & audit (new — was missing from v1)

| Phase | Scope | Size |
|---|---|---|
| **G1 · Multi-admin + console RBAC** | `admin_users` (id, email, name, role, status, per-user password/TOTP) replacing the single-row `super_admin`; invitation flow; console roles (owner/admin/ops/viewer, per-tenant scoping — reuse the §9 registry pattern); sessions gain admin_id/IP/UA, listing + revocation, sliding TTL + idle timeout; login rate-limit; security headers; TOTP re-enrolment + recovery codes. ADR supersedes ADR-0034. | **L** |
| **G2 · Audit trail** | Append-only `audit_log` (actor, action, entity type+id, old→new JSON, at, request id); actor threaded through every store seam; audit tab on every Detail view + global filterable Audit screen; config version history **list/diff/rollback** endpoints + UI (the `effective_at` domain method finally exposed); catalog price-change journal; `created/updated at/by` surfaced on all records; resolved_by on device proposals; break-glass reset writes a tombstone record. | **L** |

### Track M — Master data completion (was A3–A6, expanded)

| Phase | Scope | Size |
|---|---|---|
| **M1 · People & access** (A3) | Employees (name, code, per-store assignment, Argon2id PIN set/reset — T1 PII, PDPD-scoped), role templates over the pos-core catalogue, per-store grants; publish to a `permissions` config node; **edge applies it** (EdgeSession gains the permission set). | **L** |
| **M2 · Floor & kitchen** (new) | Areas/tables master data + **visual floor editor (drag-drop)**; table QR token minting + printable QR sheets (wires the orphaned `mint_table_token`); kitchen stations + item→station routing rules + backup-printer fallback; publish to `floor`/`stations` nodes; edge reads them (kills hardcoded FLOOR/S01). | **L** |
| **M3 · Campaigns & scheduling** (new) | Campaign/promotion/voucher authoring over the finished pos-core engine (5 kinds, windows, quotas, exclusions); voucher batch generation; **effective-dated & scheduled publishes** (menu/config/campaign — the Tet-menu case); publish preview/diff. | **L** |
| **M4 · Localization & tax** (A4) | Countries/locale packs surfaced as master data (pos_cloud builds the CountryRegistry); per-(tax class × channel) rate-table editor, validated and **read by the edge**; currency picker + locale-pack money entry/formatting; store timezone + business-date display; dynamic translation-grid locales + completion % + missing-only filter; per-locale item/menu names flowing into the compiled MenuBook; receipt templates + brand logo/footer (consumes M5). | **L** |
| **M5 · Media & file rail** (new) | Upload route + object-storage wiring for the existing ADR-0042 image pipeline; image fields on items/brands; media library UI; **CSV/XLSX import/export rail** (items, placements/prices, translations, employees, reports) with dry-run validation report; PDPD subject-request tooling (lookup/export/erase by subject id, itself audited). | **M–L** |
| **M6 · Inventory & suppliers** | Ingredients + units, recipe/BOM editor per item and modifier, auto-86 thresholds, lightweight supplier reference on receipts (full purchasing stays ERP, spec §19). | **L** |
| **M7 · Channels & payments** (A5) | Per-store channel enablement, payment-method/tender configuration, QR guardrail form editor (business hours, rate limits, staff-confirm), marketplace vendor policies (86-handling, throttling); terminal config gated on Track A A1. | **M** |
| **M8 · Config without JSON** (A6) | Form-driven capability editor (toggles + presets + inter-flag conflict preview inline), per-level authored-document read-back, diff-before-publish; **edge applies every structured node** (capabilities today are a silent no-op — session_from_config must rebuild CapabilityContext, rates, and future nodes, not only `menu`). | **M** |

### Track O — Observability & operations (new — was one line in v1; plus A7)

| Phase | Scope | Size |
|---|---|---|
| **O1 · Fleet liveness + overview** | Record last-seen + config-version-held on every store pull (the handler currently discards it); lightweight edge heartbeat; **Fleet home screen**: stores online/offline, last sync, version held vs published, relay queue depth + oldest-pending age, drill-down Store detail page (devices, health, config, recent activity); background-task health endpoint (cursor lag, last tick); console polling/SSE for live refresh. | **L** |
| **O2 · Alerting** | Alert engine + storage + delivery (in-console notification center + email/webhook channel; Zalo/Telegram adapter seam). Implements the six-item minimum set: store offline > 5 min; sync/e-invoice backlog; invoice-range nearly exhausted (when fiscal lands); disk low; clock drift (wire the computed-but-unread `Drift::Alarm`); print-error spike (mined from the event stream). Plus JetStream 80% (call the existing `capacity()`), webhook-endpoint auto-disable notices, projector failure streaks. | **L** |
| **O3 · Sync & OTA closure** | ADR: extend CloudSync with `report()` (installed version, self-test outcome) — the cloud finally learns ring progress; OTA progress UI + kill-switch button (no more hand-editing JSON); reconciliation scheduler + **edge caller** (it has never run end-to-end) + results history UI; remote last-30-minutes log tail over NATS; rollup-reset and other levers get buttons. | **L** |
| **O4 · Reports & analytics** (A7) | Date-range + windowed rollups API (stop shipping all history); revenue/product-mix rollups (extend the projector; prices are T2 — role-gated); charts + CSV export; cross-store comparison; X/Z-report semantics per the spec-gap issue. Perf wave 2 lands here: projector reads the registry (not `SELECT DISTINCT` events), dirty-marking, windowed blobs, config-blob delta, request-latency histograms. | **L** |

### Cross-cutting (holds for every phase)
i18n for every new string (en+vi minimum) · WCAG-AA + contrast gate · audit events from G2 onward ·
OpenAPI + drift gate for every new /admin route · pagination on every new list · docs + CHANGELOG in
the same PR · PDPD posture for T1 (employees, subjects) and T2 (prices, vendor terms).

### v1 → v2 mapping
A0→F0 · A1→F1 · A2→F2 · A3→M1 · A4→M4 · A5→M7 · A6→M8 · A7→O4 · A8 (shared web-kit + branding) →
folded into F2/F3 (kit) and M4 (branding); the shared-package extraction decision (Fork A) is
unchanged and lands when the kit stabilizes.

---

## 6. Decisions to confirm

- **Fork A — shared web-kit** for `ui/` + `dashboard/`: extract after F3 stabilizes (unchanged
  recommendation).
- **Fork B — master-data order**: recommended M1 → M8 → M2 → M4 → M5 → M3 → M6 → M7 (people and
  config-that-actually-applies first; media before localization's logo/receipt needs; inventory and
  payments last). Confirm or reorder.
- **Fork C — incremental refactor** (screen-by-screen onto the kit) over parallel rebuild:
  unchanged; F-track is designed for it.
- **Fork D (new) — alert delivery channel**: in-console + email first, or in-console + Zalo/Telegram
  first (the archive names Zalo/Telegram for VN ops)? Recommend in-console + webhook (generic) first,
  channel adapters after.
- **Fork E (new) — G1 identity scope**: console accounts only (recommended — store staff already have
  the edge PIN system), or one unified identity for console + store staff?

## 7. Immediate next step

**F0** — all seven fixes are small, independent, and testable; it removes the reported ULID error,
the tenant-creation dead end, and the duplicate-store trap in one PR. F1 and F2 follow. The full
sequence is §5's recommended order, re-confirmable at each track boundary.


## Correction — the URL shape, on building it (2026-09-03)

This plan specified `/t/:tenant/s/:store/…`. Built as `/t/:tenant/…` with the store as an optional
`?store=` instead, on the owner's call after the screens were measured.

The store is not a property of a screen the way the tenant is. Fifteen screens read a store and
thirteen never do — but the split that matters is a different one: several of the fifteen work
*with or without* one. People renders its employee table before a store is chosen and uses the store
only to scope the assignments section; Reports, Campaigns, Channels, TaxRates and Config are the
same shape. A required `/s/:store` segment would have forced those to either demand a store they do
not need — a functional regression on screens already reviewed — or carry a sentinel like `/s/-/`,
putting a placeholder where a real id goes. That is the ULID-in-the-UI problem slice 3c existed to
remove, reintroduced in the address bar.

The tenant stays a path segment because it genuinely is required: every tenant-scoped screen needs
one, which is what `RequireContext` gates on. An optional thing belongs in the query, where absence
is the natural state and no placeholder is needed.

What this delivers is what the plan wanted: a link that opens on the tenant it was read under, and
two tabs on two tenants — which `localStorage` context could never do, being per-origin.

---

# Wave 3 — measured on a running console (2026-09-09)

Everything above was written from the code. This section was written from the **running product**:
`pos_cloud` on a real PostgreSQL 16, the console reached in Chromium, and a first-run operator's
journey walked from an empty database to a store holding an installer file. Twenty-two screenshots
and a request-by-request log per screen are the evidence; what follows is what they showed and what
to do about it, in the order the owner asked for — **mandatory before optional, along the path a
store actually takes to go live**.

## 3w.0 How it was measured, and what the measurement cannot see

One `pos_cloud` process (`bind = 127.0.0.1:8080`) against a local PostgreSQL cluster, all 40-odd
migrations applied clean. The console was driven two ways: through the `pnpm dev` proxy, which is
how a developer sees it, and against `pos_cloud`'s own embedded build, which is how an operator sees
it. Every step recorded a full-page screenshot, the browser's console errors, and every HTTP
response ≥ 400.

Three honest limits on the evidence:

- **No NATS and no Garage.** Docker Hub is unreachable from the environment this ran in, and both
  are optional at boot (`if let Some(nats) = config.nats`, `Some(artifacts) =>`). So the ingest
  cursor, the artifact route and the OTA download path were off. Nothing that depends on them was
  exercised.
- **No store box.** No `pos_edge` was installed against the provisioned store, so Fleet, OTA,
  Reconciliation, Devices and Activation were seen only in their never-reported state.
- **No volume.** One tenant, two stores, an empty catalogue. Every table was seen empty. Nothing
  here measures a `DataTable` at ten thousand rows; that needs seeded data and is listed as work,
  not as a finding.

What the walk *does* cover completely is the mandatory activation path — sign-in, first-run
enrolment, tenant, brand, store, API key, installer handoff — and the empty/first-run state of all
thirty screens, which is precisely the state a new country cell or a new franchisee starts in.

## 3w.1 Five defects, each reproduced

These are not design opinions. Each was reproduced against the running system, and each sits on or
beside the mandatory path.

### D1 · An invited admin can never sign in (blocks the whole multi-admin console)

Reproduced end to end: `POST /admin/invites` returns a single-use token; the invitee opens
`/invite?token=…`, chooses their own password, and the console answers **"Account created"** and
issues a TOTP secret. They then go to sign in and get **"The password or code was not accepted."**
Every time.

The cause is in `crates/pos-cloud-api/src/auth/admin.rs`. `login` reads `store.load_credential()` — the
*single* super-admin credential — and checks `admin.credential.password_matches(...)`. It never
reads `admin_users.password_phc`, which is exactly where `admin_accept_invite` wrote the invitee's
password (`crates/pos-cloud/src/http.rs`, `create_admin_user`). `LoginRequest` has no email or
identity field at all, so the server could not tell one admin from another even if it wanted to. The
code says so itself, at `admin.rs:773-774`: *"Email-based per-admin login replaces this owner lookup
in a later slice."* That slice was never built.

The consequence is larger than one screen. The Admins roster, the invitation flow, the four console
roles, the per-permission guards, the session list, the audit trail's actor column — Track G in
full — all rest on there being more than one admin, and there cannot be. The console has exactly
one usable account, and the invite flow reports success while leading to a wall.

Two smaller faults ride along on the same path. The enrolment URI handed to the invitee reads
`otpauth://totp/POS:super-admin?...` — every invitee's authenticator app labels the entry
`super-admin`, so a person who administers two cells gets two identically-named entries. And the
sign-in screen has no identity field to fill in, which is the visible symptom of the same gap.

### D2 · The top bar can name the wrong store

Reproduced with two stores in one tenant. Pick *Demo Pizza Le Thanh Ton* in the context picker; then open
a link naming *Demo Pizza Ben Thanh* — a shared console URL, a bookmark, a colleague's paste. The screens
read Ben Thanh (`localStorage pos.dashboard.store` = Ben Thanh's id, and every request carries it),
and the top bar still reads **"Demo Pizza Le Thanh Ton"**.

`dashboard/src/state/session.ts` has two ways in. `selectStore(id, name)` — the picker's path —
writes both the id and the name. `setStoreId(next)` — the *URL's* path, called from `TenantContext`
in `App.tsx` — writes the id and neither writes nor clears the name. Nothing else resolves a name
from an id. So a store arriving by link inherits whatever name the last picker click left behind.
`setTenantId` has the identical shape, so the same applies one level up.

This is the most consequential defect of the five. Configuration publishes, till retirement, tax
authoring and revenue reads are all store-scoped, and the label above them can belong to a different
shop. The feature that makes it reachable — shareable context links — is the one F1 was built for.

### D3 · Creating the first tenant leaves the address bar behind

The picker's `chooseTenant` calls `goToContext(...)`, which is the function whose own comment reads
*"Moving the context moves the URL: the address bar is what a link is copied from."* The picker's
`createTenant` does not call it. Reproduced: create the first tenant and the URL stays at `/` while
the breadcrumb, the nav dots and every screen behave as though a tenant is selected. The state is
right; the address bar is a lie, and a fresh install's very first action produces it.

### D4 · The Admins screen is a blank page under `pnpm dev`

`vite.config.ts` proxies `"/admin": "http://127.0.0.1:8080"`. Vite matches that as a **prefix**, and
the console's admin-roster route is `/admins`. So `GET /admins` is forwarded to `pos_cloud`, which
answers with the *built* `index.html` out of `dist/`, whose hashed asset paths do not exist on the
dev server. Result: two 404s and a white screen. Verified fine in production shape — `pos_cloud`
serving its own build resolves `/admins` correctly — so this is a developer-experience defect, but
it means nobody working in `pnpm dev` can see the screen they are editing.

### D5 · An unknown `/admin` path answers `200 text/html`

While probing, `POST /admin/admins/invites` (a wrong guess at the route) returned **200** with the
SPA's `index.html` rather than a `404` carrying the AIP-193 envelope the rest of `/admin` is careful
to emit. The SPA fallback is catching unmatched `/admin/*` paths. Every client typo therefore
arrives as HTML that fails to parse, instead of a structured `NOT_FOUND`. Small, but it undoes the
error-envelope work for the one case where the caller has the path wrong.

## 3w.2 Performance — measured, and one clear win

The owner's instruction was that optimisation stays in scope regardless of my argument that no
problem had been measured. So it was measured, in the real deployment shape (`pos_cloud` serving its
own embedded build and the API on one origin).

| Measurement | Result |
|---|---|
| Cold load to network idle (loopback) | 596 ms |
| First contentful paint | 76 ms |
| DOM content loaded | 62 ms |
| First-visit payload | `ui.js` 270,775 B + `index.js` 48,395 B + `index.css` 25,200 B ≈ **344 kB** |
| Per-route chunk | 471 B – 46,286 B, fetched on demand (code-splitting works) |
| Requests per screen | 2 – 9, all `200` except the two config `404`s below |
| `content-encoding` on every asset | **none** |
| `cache-control` on hashed assets | `public, max-age=31536000, immutable` ✓ |

The front-end is not the problem: the paint is fast, the split is real, the caching is right. **The
problem is that `pos_cloud` serves the bundle uncompressed.** 344 kB of highly compressible JS and
CSS goes over the wire at full size where gzip would send roughly 80 kB. On loopback that costs
nothing, which is why it has never been noticed; on a store manager's 4G tether or a provincial
ADSL line it is the difference between a console that opens in under a second and one that takes
three or four. `docs/cloud-admin-ux-plan.md` §3.6 already flagged "no compression … layers in the
binary" from the code audit; this confirms it against the running server and quantifies it.

Two secondary observations. `GET /admin/stores/{id}/config` and `.../config/versions` answer `404`
for a store that has never had a configuration published — which is every newly provisioned store —
so the Configuration screen's first load always includes two failed requests and two red lines in
the browser console. An empty tree is a legitimate state and should read as `200` with an empty
document, not as a not-found. And the Catalog screen fires **nine** requests on open (five chunks,
four collections); the collections are independent and correctly parallel, but on a real catalogue
they will each be an unbounded list.

## 3w.3 What the journey looks like, screen by screen

Beyond the defects, the walk surfaced a consistent set of design gaps. These are the "international
standard" half of the brief, and they cluster into six.

**1. There is no get-started.** This is the gap the owner named directly. A freshly enrolled admin
lands on a 1440-px canvas holding one card that says *"Choose the store in the top bar to continue."*
No numbered path, no "create your first tenant", no link to the wizard, no sense of how many steps
remain. The information needed to build it already exists — the console knows there are zero
tenants, zero stores, zero published configurations and zero paired devices — it is simply never
assembled into a checklist. And at the other end of the path, the wizard's final step names the next
two mandatory actions in a green banner — *"Next: activate the store's devices (Activation) and
publish its configuration (Configuration)"* — **as plain text, not as links**, leaving the operator
to find two entries in a thirty-item nav.

**2. The navigation is a thirty-item wall.** Six groups, all expanded, all text, no icons, no
collapse, no persistence of what is open. On desktop it is 1,609 px tall — which is why *every one
of the thirty screens reports a page height of 1,609 px regardless of its content*: the sidebar,
not the content, sets the length of the page. On a phone it degrades into a wrapped word-soup of
thirty links that the operator scrolls past — about 700 px of it — before reaching content, on every
screen. No horizontal overflow anywhere (checked at 390 px and 820 px), so it is not broken; it is
just not usable there.

**3. The nav's readiness dot means the opposite of what it looks like.** `contextReady(scope)`
renders a filled `bg-accent` dot when a screen's context is satisfied and a hollow one when it is
not. `bg-accent` is the brand red. So a console that is *working correctly* shows twenty small red
dots down the left edge, and a screen that is *blocked* shows nothing at all. The logic is right; the
signal is inverted against every convention a user brings with them, where a red dot in a sidebar
means unread, attention, or error.

**4. A brand-new store reads as a disaster.** The first screen after provisioning shows three
headline tiles: **"Not reporting"**, **"Behind"**, **"Nothing yet"** — the first two in large red
type. All three are accurate and all three are the *expected* state of a store whose box has not
been installed yet. There is no "provisioned, awaiting installation" posture, so the console's
opening impression of a successful setup is alarm. The six tiles are also three different visual
treatments of a number — huge display type, small bold, and an em dash — because there is no
KPI/metric primitive to be consistent with.

**5. The component kit is bypassed exactly where it matters.** `kit.tsx` exports `EmptyState`,
`Modal`, `Drawer` and `ConfirmDialog`. The Stores screen — the first master-data screen on the
mandatory path — uses none of them: its two empty states are bare sentences ("No stores yet. Create
one below.", "No brands yet"), and its create forms are two more stacked cards *below* the empty
tables, so the operator scrolls past two "nothing here" messages to reach the thing that fixes it.
Reports stacks six cards of which five are empty, each with its own differently-worded emptiness.
Six primitives that a standard admin dashboard has are absent from the kit entirely: **Tooltip,
Skeleton, KPI/Metric tile, Bulk actions, Kebab/overflow menu, and Tabs** (the wizard's three steps
and Catalog's sub-navigation are two separate hand-rolled implementations of the same thing).

**6. Small consistency debts that add up.** The language switcher is an unstyled native `<select>`
in a header of otherwise custom controls. There is no user identity anywhere in the header — no
name, no email, no role — so an admin cannot see who they are signed in as, which will matter the
moment D1 is fixed and there is more than one. On the Stores screen a disabled "Save" renders as a
washed-out red that reads as broken, immediately beside "Archive" — the screen's most destructive
action — rendered as a solid brand-red primary. Reports' date fields are native `type="date"`, so
they render `mm/dd/yyyy` to a Vietnamese operator and offer no Today / This week / Last 30 days
presets. The wizard's handoff step prints the store's live secret as page text with a copy button on
one file and none on the other, repeats the same red warning banner twice, and puts "Finish" 2,300
px down the page with no sticky action bar. Raw ULIDs are correctly hidden behind "Technical
details" on the Stores screen and shown bare in the context picker and on the wizard's final step.

## 3w.4 The plan, ordered mandatory → optional

Ordered the way the owner asked: top to bottom, each stage a precondition of the next, along the
real path from an empty cloud to a shop that trades. Nothing below is a big-bang redesign; the
sequence is deliberately "make the mandatory path correct and legible, then raise the whole surface,
then style it".

### Stage 0 — the harness (one PR, precondition for everything after)

The console has **no test runner and no test dependency of any kind**; `pnpm build` is
`tsc --noEmit` plus four lint scripts. That is why the four defects above survived F0, F1, F2, F3,
G1, G2 and every track since, and it is why a redesign that touches 24,000 lines is currently
un-checkable. Stage 0 adds Vitest plus a browser driver and about a dozen behavioural tests that
pin the mandatory path: sign in, create a tenant and assert the URL carries it, follow a link naming
a second store and assert the header names *that* store, open a confirm dialog and assert the typed
name guard resets. Each of D1–D4 gets the test that would have caught it. See §3w.5 for why this is
first and not last.

### Stage 1 — the mandatory path is correct (defects)

1. **D1 — per-admin login.** The largest piece of work in the plan and the only one that needs an
   ADR: `LoginRequest` gains an identity, `login` resolves the admin by email and checks *that*
   admin's `password_phc` and `totp_secret`, the session binds to them, and the enrolment URI is
   labelled with the invitee's own email. Until this lands, Track G is decoration.
2. **D2 — one place resolves a name from an id.** `setStoreId`/`setTenantId` either clear the
   remembered name or resolve the real one from the registry. Clearing is the safe half and is a
   two-line change; resolving is the right answer and needs a small lookup the picker already has.
3. **D3 — `createTenant` calls `goToContext`.** One line.
4. **D4 — the dev proxy stops swallowing `/admins`.** Match `^/admin/` rather than the `/admin`
   prefix. One line.
5. **D5 — unmatched `/admin/*` answers a `404` envelope**, not the SPA.
6. **The empty config tree answers `200`**, not `404`, so a new store's Configuration screen opens
   clean.

### Stage 2 — the operator can find their way (the get-started)

7. **A get-started checklist on the landing screen**, assembled from state the console already
   fetches: tenant → brand → store → API key → installer downloaded → device paired → configuration
   published, each row showing done/next/blocked and linking straight to the screen that does it.
   This is the "admin phải có get-start setup theo tenant, brand, store, file cài" the owner asked
   for, and it is the single highest-value screen in the plan.
8. **Make the wizard's closing banner into links** — Activation and Configuration, by name, one
   click.
9. **Collapse the navigation**: groups that remember their state, icons, a persistent active trail,
   and a drawer under `md`. Fix the readiness dot's semantics while it is open — a neutral or muted
   marker for ready, and something visible for blocked, which is the case that actually needs the
   operator's attention.
10. **A "provisioned, not yet installed" posture** on the store overview, so a successful setup does
    not open in three red alarms, with the alarm tiles reserved for a store that *was* reporting and
    stopped.

### Stage 3 — performance, where it is measured

11. **Compress the served bundle** (`tower-http` `CompressionLayer`, or the compression Caddy is
    already in front of): ~344 kB → ~80 kB on a first visit. One layer, the largest single win in
    the whole plan, and the answer to "vẫn phải tiếp tục tối ưu" that is backed by a number.
12. **Skeletons instead of the bare `common.loading` string** in the sixteen places that show it —
    perceived performance, and the missing primitive from §3w.3.
13. **Seed a volume fixture and measure the tables**, then decide on virtualisation. Right now every
    list has been seen only empty; committing to virtualisation before measuring would be guessing.

### Stage 4 — the missing primitives (raises every screen at once)

14. **Tooltip, Skeleton, KPI tile, Bulk actions, Kebab menu, Tabs** into `kit.tsx`, then adopt them
    where the hand-rolled version exists — Catalog's tabs and the wizard's steps onto one `Tabs`,
    the store overview's six tiles onto one `KpiTile`, the two hand-written empty sentences on
    Stores onto `EmptyState`.
15. **Create actions move into the page header** as a primary button opening a `Modal`/`Drawer`,
    instead of a form card below the empty table. Stores first, since it is on the mandatory path.

> **Correction (2026-09-09) — Stages 4 and 5 were recorded as delivered and were not.** Measured
> against the tree on the day the owner reported both symptoms from the running console: of the six
> primitives in item 14 only `Skeleton` exists; `Tooltip`, `KpiTile`, `BulkActions`, `Kebab` and
> `Tabs` are absent from `components/`. Item 15 did not happen at all — `Stores.tsx` still ends in
> two permanently-visible "Create" cards, which is what the owner saw as *"thêm đang hiện nguyên cái
> card bự ra"*. Item 16's resource helper does not exist: the console holds **523** `createSignal`
> in `screens/` against **2** `createResource`.
>
> The adoption half of item 14 also drifted where it did land. `Modal`/`Drawer`/`ConfirmDialog`/
> `FormField` shipped in F2 and only five screens were migrated (F2's own scope); across the other
> thirty-five, create and edit are inline `Card`s — **~100** of them against 7 `Modal` and 31
> `Drawer` uses — `FormField` reaches **11 of 40** files, and there are **53 raw `<select>`** in 22
> files because the kit never got a `SelectField`.
>
> Track U below replaces items 14–16 with what is actually being built, in the order it ships. The
> lesson recorded rather than repeated: F2 built the kit and nothing enforced it, so the tree drifted
> back. **U3 is the gate**, and it is not optional.

### Stage 5 — state management

16. The console holds **400+ `createSignal`** against **9** `createStore`/`createResource`: there is
    effectively no data-fetching abstraction, so every screen hand-rolls load/busy/error/refetch and
    each one gets to be subtly wrong in its own way. `Menus.tsx` alone has 35 signals. A single
    resource helper — one place that owns loading, error, refetch-after-mutation and the ETag — is
    the structural fix, migrated screen by screen behind the Stage 0 tests. This is where the brief's
    "chuẩn hoá state management" belongs, and it is deliberately *after* the primitives, because a
    resource helper's shape is easier to get right once the components that consume it are settled.

### Stage 6 — optional: the visual system

17. Typography scale, spacing rhythm, elevation, iconography, motion, dark mode, and the
    header/identity/avatar work. Real value, no operational risk, and cheapest to do last — once the
    primitives exist, restyling is a token pass rather than forty screen rewrites.

## 3w.6 Track U — one context, one way to author (2026-09-09)

Opened from the owner's report against the deployed console, and grounded in the audit above. Two
symptoms, one of them a functional defect rather than a matter of taste.

**U0 · Navigation preserves the working context** — [ADR-0120](adr/0120-navigation-preserves-the-working-context.md).
`screenHref` appends `?store=` for 7 of 26 screens; `TenantContext` read an absent `?store=` as
"clear it" and `setStoreId` wrote that through to `localStorage`. So walking to any of the other
nineteen destroyed the chosen store, and walking back demanded it again. An absent `?store=` is now
silence, and the "a store belongs to a tenant" invariant moves into `setTenantId` where both ways a
tenant enters the context honour it.

**U1 · The authoring kit** — `FormPanel` (owns the chrome: drawer or modal, title, footer, busy,
error, dirty guard), `SelectField` (retires the 53 raw `<select>`), `useEntityCrud` (owns the
lifecycle, retiring the 20 differently-named `pending*` signals). Deliberately **not** a declarative
field schema: the outlier screens — the visual floor editor, the layout grid, the translation grid —
would fight one, and a kit that the unusual screens escape is a kit that drifts again.

**U2 · The screens move onto it**, in activation order. Create is a button in the list card's header
opening a `FormPanel`; the permanently-visible create cards are gone.

**U3 · The gate.** `dashboard/tests/authoring-controls.test.ts`, in the suite `pnpm build` runs. This
is the part that makes U1 and U2 stick, and its absence is why Stage 4 did not.

### Delivered (2026-09-09)

All four parts shipped on one branch. What is worth recording beyond "done":

**Six primitives were added, not one.** U1 planned `SelectField`; the sweep found five more shapes
that screens were hand-rolling because nothing existed for them — `CheckboxField` (20 raw
checkboxes, split three ways on hit area), `NumberField` (22 raw number inputs, all with a string in
the signal and `NaN` in between), `FileButton` (three file pickers, each wrong differently),
`MultiSelectField` (four copies of the same `selectedOptions` walk), `CellField` (grid cells whose
label is their column header), and `TextField.suggestions` (four hand-built `<datalist>`s, two
sharing an id). That is the pattern to expect: the reason a screen hand-rolls a control is usually
that the kit has no answer for it, so a sweep of this kind is half migration and half completing the
kit. `CheckboxField` also grew a `caption` escape hatch, which three screens need and which is the
concrete form of ADR-0121 §2's refusal to build a field schema.

**Two mis-click hazards were the real find.** Activation's device kind and Admins' role were both
`<select>` in a table cell that wrote on `change`. On Admins that is a security defect: one
mis-click demoted an owner to a viewer, with no confirmation, no undo, and no way back except
another owner. Both are explicit forms now. This is the same shape as the Stores brand column
ADR-0121 §6 already named — which suggests the pattern, not the three instances, is what to look
for next time.

**Five defects fell out of the sweep**, none of them what it was for: `stores.stale` had become
unreachable when Stores moved onto `EntityCrud` (the reload survived, the prose did not — now
`withStaleReload` carries both, and the stale gate checks it); Devices' print-agent binding sent a
version and never handled the `412`, which the stale gate missed because that field is called
`version` there; StoreSettings' currency field was `uppercase` in CSS, so a typed `vnd` looked right
and published lower-case; its "fill from country" picker reset itself in a way a controlled
component cannot; StoreHub's acknowledgement button carried `text-on-accent`, which is not a token.

**The gate's second check needed narrowing to be usable.** "No fields in a `Card`" fails on eight
screens that are fields on a page by design — a sign-in form, a wizard step, a settings page, a
report's date range. It checks "a screen with a `DataTable`, fields, and no panel" instead: the
report's shape, and nothing else. A gate that fails on legitimate code is a gate somebody switches
off, which is worse than no gate, because it also carries the belief that something is protected.

## 3w.5 Why the harness is Stage 0

The owner asked what a test harness is. The plain answer, in the terms of this console:

Today, the only thing that checks the dashboard before it ships is the TypeScript compiler and four
lint scripts. They can tell you a name is misspelled or a translation key is missing. They cannot
tell you that clicking "Create" leaves the address bar behind, that a store link shows the wrong
shop's name, or that an invited admin can never sign in — because none of those is a type error.
They are all *behaviour*, and nothing in the repository runs the behaviour.

A harness is two things. First a **test runner** — for this stack, Vitest, which the project can add
in an afternoon — that runs small programs on every build. Second, the **tests**: each one renders a
piece of the console, does what an operator does, and asserts what should happen. The test that
would have caught D2 is roughly this long:

```
render the console with store A picked
navigate to a link naming store B
expect the header to read "store B"
```

Three lines of intent, maybe fifteen of code. Run in under a second, on every commit, forever.

That is the whole argument for putting it first. Four of the five defects in §3w.1 passed through
seven completed tracks and dozens of reviewed pull requests without anyone noticing, because the
only way to notice was for a human to click exactly the right sequence. Stages 1 through 6 will
touch nearly every one of the forty screens; without a harness, each of those changes is another
chance to introduce a defect that will again be found only by accident, months later, possibly by a
franchisee. With one, the mandatory path is checked automatically every time anyone touches
anything — which is also the only honest way to reach the brief's "hoàn toàn không còn lỗi
logic/giao diện". A claim of no bugs is not something a redesign can deliver; it is something a
harness lets you keep checking.

It is not free, and it is not a redesign. It buys nothing visible to an operator on the day it
lands. It is the difference between the next six stages being safe and being a gamble.

## Correction — the compression finding was measured on the wrong path (2026-09-09)

§3w.2 above reports that `pos_cloud` serves the SPA bundle with no `content-encoding`, calls that
the largest measured performance win in the plan, and §3w.4 item 11 schedules a compression layer to
take it. **The measurement is real and the conclusion is wrong.** The correction, on picking the work
up:

`deploy/Caddyfile.d/site.caddy` line 8 is `encode zstd gzip`, and that file is imported from inside
the site block of **all four** TLS postures — `acme-dns01`, `acme-http01`, `byo-cert` and `external`
(ADR-0090). Every deployed `pos_cloud` sits behind a Caddy that already compresses, and with zstd
preferred over gzip, which is better than what item 11 proposed.

What §3w.2 actually measured was `pos_cloud` on `127.0.0.1:8080` — the loopback address of the
process *behind* the ingress, which no operator's browser ever talks to. The bytes on the wire in
production were already ~80 kB, not 344 kB. There was no win to take.

So item 11 is withdrawn rather than built. Adding `tower-http`'s compression feature would pull new
transitive crates in to duplicate what the ingress does, and AGENTS.md §"never" requires an ADR
merged first for a dependency change — an ADR whose Consequences section would have to admit the
feature is redundant in every supported deployment.

Two things this leaves behind. First, the honest state of the performance question: after
measurement, **the console has no demonstrated performance problem in the path an operator uses** —
76 ms to first contentful paint, real per-route code-splitting, correct immutable caching, and
compression at the ingress. What survives of Stage 3 is item 12 (skeletons, which are *perceived*
performance and a missing primitive) and item 13 (seed a volume fixture and measure the tables,
which is still unmeasured and still the one place a real problem could be hiding). Second, a lesson
worth writing down because it cost a wrong headline in a plan that had just been merged: a
measurement taken against a process is not a measurement of the product when the deployment puts
something in front of it. The topology is part of the system under test.

The one deployment this would matter for is `pos_cloud` run bare with no proxy in front. `deploy/`
does not describe that posture and `docs/deploy-runbook.md` does not support it, so it is not a case
the plan needs to serve.

## Stage 3 delivered — the table volume question, answered with numbers (2026-09-09)

§3w.4 item 13 said "seed a volume fixture and measure the tables, then decide on virtualisation.
Right now every list has been seen only empty; committing to virtualisation before measuring would
be guessing." The previous correction narrowed Stage 3 to items 12 and 13 and called item 13 "the
one place a real problem could be hiding". This is the measurement, and it closes the question.

### How it was measured

`dashboard/bench/volume.html` mounts the real `DataTable` with N synthetic five-column rows — an
id, a name, a status, a number and a date, the shape the Stores, Devices, Employees and Items
screens actually render — and reports the time from before `render` to after the browser has
painted, two `requestAnimationFrame` ticks later. `dashboard/bench/measure.mjs` drives it in
Chromium against the dev server and prints the table below. Both are committed: the numbers belong
in the repository rather than in a terminal that has since closed.

| rows | rendered | paint |
| --- | --- | --- |
| 100 | 100 | 36 ms |
| 500 | 500 | 81 ms |
| 1,000 | 1,000 | 161 ms |
| 2,000 | 2,000 | 322 ms |
| 5,000 | 5,000 | 1,614 ms |
| 10,000 | 10,000 | 3,988 ms |
| **10,000, `pageSize` 25** | **25** | **37 ms** |

Linear to about 2,000 rows, then super-linear: the cost past that is the layout and paint of a very
tall table, not Solid's per-row work. And the last row is the finding — **a page size makes the row
count irrelevant**. Ten thousand rows behind a page of 25 paints in the same time as a hundred rows
unpaged.

### The decision: virtualisation is not built

It would be a large, risky change to the one component every list screen renders, in order to solve
a problem `pageSize` already solves at a hundred times the expected load. `DataTable`'s claim that
it is "right-sized for tens to hundreds of rows" turns out to be true, and now measured rather than
asserted.

What the measurement *did* find is a different, smaller problem it was not looking for. Of the 38
tables in the console, **eight rendered every row they were given** — no server paging and no client
page size. Not because anyone chose that: `pageSize` is optional and easy to forget. The eight were
the floor's QR tokens, the two Layout taxonomy tables, my own sessions, People's assignments,
Stations' routing rules, and — the one that can genuinely reach thousands — a menu's sections and
placements, which scale with the item catalogue.

All eight now take `CLIENT_PAGE_SIZE` (25, matching what the server-paged screens already ask for).
This is invisible at the volumes those lists actually hold, because the pager renders only when the
set exceeds the page: a table of three routing rules looks exactly as it did. It is a ceiling, not a
redesign. `dashboard/tests/table-volume.test.ts` fails if a table appears with neither a client page
size nor server paging, because the next screen will forget it too.

### Item 12, and a count that was wrong

The skeletons shipped: a `Skeleton` primitive in `components/ui.tsx` and thirteen adopting call
sites. The accessibility half is the half that mattered — replacing `<p>Loading…</p>` with grey bars
would have made every loading state *silent* for a screen reader, a regression dressed as an
improvement, so the container is a `status` region carrying the same words and the bars are
`aria-hidden`.

Item 12 says "the sixteen places that show it". The real number is **fourteen call sites**; sixteen
was a count of `grep` hits, which included the two entries in `en.json` and `vi.json`. Of the
fourteen, thirteen became skeletons and one stayed as words on purpose — the context picker's create
button, whose own label reads "Loading…" while a request is in flight. A button is not a placeholder
for content that is arriving, so a skeleton there would have been wrong rather than missing.

## Stage 6 — the visual system, part one: what the tokens said and what the code did (2026-09-09)

§3w.4 item 17 lists Stage 6 as "typography scale, spacing rhythm, elevation, iconography, motion,
dark mode, and the header/identity/avatar work", and calls it optional, no operational risk, and
cheapest to do last. That framing was right about the ordering and wrong about the risk: measuring
the six subjects before restyling anything found that two of them were not missing polish but
**broken**, and one of the two only in dark mode, which is why nobody had reported it.

### What was measured, and what it found

Six greps, before any change:

| subject | state found |
| --- | --- |
| typography | **clean.** 502 size classes, every one on the six-step token scale, no arbitrary values |
| colour | **clean.** No hex, `rgb()` or raw `oklch()` anywhere in `src/` — every colour goes through a token |
| spacing | **clean.** No arbitrary spacing values |
| elevation | **no token at all.** 6 sites on Tailwind's default `shadow-lg` |
| motion | **1 site in the whole console**, and it bypassed the token it was built from |
| iconography | absent from the nav (still Stage 6, still outstanding) |

So four of the six subjects the plan lists as Stage 6 work were already done, which is the answer to
whether a "token pass" was needed: the tokens were being honoured everywhere they existed. The two
findings are the two places a token did *not* exist, and both had produced a real defect.

### Elevation: the same class name was correct in one theme and inert in the other

`shadow-lg` is `0 10px 15px -3px rgb(0 0 0 / 0.1)`. Over the light palette, that is a shadow. Over
the dark palette — `--canvas` at `oklch(0.17 0.01 260)` — a ten-percent black shadow on a near-black
ground is nothing at all. Every floating surface in the console (both modal shapes, the command
palette, the org-switcher dropdown, the notification dropdown, the toast) therefore had depth in
light mode and none in dark, reading as a flat patch of slightly different grey held apart from the
page by its 1px border alone.

This is precisely the failure the colour tokens exist to prevent, and elevation was the one visual
property still outside them — because a drop shadow does not look like a colour. It is one:
`--elevation-raised` and `--elevation-overlay` are now runtime variables with a value per theme,
forwarded as the `shadow-raised` and `shadow-overlay` utilities. Dark does not merely deepen the
alpha (though it does, from 10% to 50–60%, which is where a shadow starts to register on that
ground); the overlay step also carries a hairline light ring, because on a dark background the eye
reads the *lit top edge* of a floating surface as "above", and a shadow cannot draw an edge that
faces the light.

`Card` gained `shadow-raised`, which it never had. In the light palette `--surface` and `--canvas`
differ by two percent of lightness, so until now every card in the console was separated from the
page by its border and nothing else.

### Motion: a token with zero consumers

`--ease-token` had been declared in `@theme` since P6. Nothing used it. The one component in the
console that animated anything — `Button` — wrote `ease-[cubic-bezier(0.2,0,0,1)]`, the token's
exact value, longhand as an arbitrary Tailwind class, next to a bare `duration-150`. The token
existed, its value was duplicated in a class string, and `tokens.css`'s own opening promise that "a
utility resolves to a token, never a magic number" was not true of the only motion in the product.

The fix is not to write `ease-token` at that one site. It is to set Tailwind's two
`--default-transition-*` variables from the tokens, so that a **bare** `transition-colors` picks up
the house easing and duration and a site that wants the house motion writes no number at all. That
is the only version of a motion token a screen cannot drift away from. Sixteen hover states that
changed colour instantly — the nav entries, the group headings, the catalog tabs, the dropdown rows,
the dialog close buttons, the pager arrows — now transition, and not one of them names a duration.

One hover was deliberately left alone: `Layout.tsx` hovers to an underline, and a text-decoration
appearing has nothing to interpolate, so a transition class there would read as motion and produce
none.

### A third finding, in the gate rather than the product

`tokens.css` holds three blocks that carry runtime values: light, system-dark
(`@media (prefers-color-scheme: dark)`) and chosen-dark (`:root[data-theme="dark"]`). The WCAG-AA
contrast gate — which runs on every build in both front-ends — read **two** of them: light and
chosen-dark. The one it skipped is the palette a viewer whose system is dark and who has never
picked a theme actually gets, which is to say the default dark experience was the only palette never
audited. It passed only because it duplicates the chosen-dark block verbatim, and nothing checked
that it still did; editing one and not the other would have shipped an unaudited palette with no
failure anywhere.

`scripts/wcag-contrast.mjs` now audits all three (36 gated pairs, up from 24) and, before that,
checks the blocks against each other: the same token names in all three — the invariant the file
states in prose and nothing enforced — and identical values in the two dark blocks, which is what
makes duplicating them safe. The till's copy of the gate had the identical hole and got the identical
fix; the two scripts remain byte-identical.

### And a rule that overruled a judgement call

The two scripts are byte-identical because I kept them so by instinct. It turns out the tree requires
it: `xtask mirrored-files` declares four pairs that must match byte for byte across the two front-end
build roots — both `tokens.css`, both contrast gates, and the two i18n gates — because the packages
have separate Vite builds and cannot share a module, so the substitute for a shared module is a gate
that fails the moment a copy drifts.

Which means the reasoning above, that the till "was not given elevation tokens it has no use for",
was wrong, and CI said so: the token set is one file with two homes, not two files that happen to
agree. So `ui/src/styles/tokens.css` carries the elevation and motion tokens too. The till draws no
shadow and runs no transition today, so nothing about it changes except 1.1 kB of unused custom
properties in its stylesheet — and when a kitchen screen does need to lift a panel off a near-black
background, the token is already there and already correct for that palette.

Worth recording as a lesson rather than a footnote: "the till doesn't need this" was a reasonable
judgement about the till and the wrong judgement about the token set, and the thing that knew better
was a gate written by whoever last got this wrong.

### Where the checks live, and why they are split

`dashboard/tests/visual-tokens.test.ts` owns the component half — no `.tsx` reaches past the tokens
to Tailwind's default shadow scale, none writes its own easing or duration, every colour hover
transitions (checked per class value, not per file: a file-level check passes a file whose *second*
hover site was missed, which is the shape this defect actually had), and both elevation steps have
consumers, so the suite cannot pass by there being no shadows left to draw.

The CSS half is in the contrast gate rather than beside it, and not by preference. Vitest stubs CSS
imports (`css: false`), so a `?raw` import of a stylesheet resolves to an **empty string** under the
test runner and every assertion about its contents passes vacuously — which the first version of
this suite did, silently, until the probe that caught it. A check that cannot see its subject is
worse than no check. The gate already parses `tokens.css` and already exits non-zero, so the
invariant went where the file can actually be read.

Each of the five component checks and both new gate checks was verified by breaking it and watching
it fail while naming the offending file, then restoring the file byte-identically.

### Still outstanding in Stage 6

Iconography (the nav icons deferred from #261), the theme choice the console cannot offer — the
`data-theme` attribute is honoured by the CSS and nothing in the console ever sets it, while the
till has a toggle for it — and the header identity block, which is the "header/identity/avatar" half
of item 17. All three are additive.

## Stage 6, part two: two things the console knew and never said (2026-09-09)

Item 17 lists "dark mode" and "the header/identity/avatar work" among Stage 6's subjects. Both turned
out to be the same shape of gap as the motion token: the capability was already there and nothing
reached it.

### The theme the stylesheet supported and the console never chose

`tokens.css` has matched `[data-theme="dark"]` and `:not([data-theme="light"])` since P6. Nothing in
the console ever set the attribute. The till (`ui/`), reading the byte-identical copy of that same
file, has had a toggle in its status bar all along. So the operator watching a kitchen screen could
pick a palette and the operator running the business could not.

Three states rather than a toggle, and this is the part with a test. "System" is a real answer — an
operator whose laptop switches at sunset wants the console to switch with it — and it is the only
correct default, because choosing light or dark on a first run overrides a preference the viewer has
already expressed to their operating system. That makes "system" the state that *removes* the
attribute rather than setting a third value: the stylesheet's dark rule is
`:root:not([data-theme="light"])`, so `data-theme="system"` would still match it and an operator on a
light machine asking to follow their system would be handed dark. The till's toggle has the mirror of
this gap — it flips between dark and light and can never get back to following the system.

Applied from `main.tsx` before `render`, not in a `createEffect`. `App` sets `<html lang>` in an
effect and that is fine, because a late `lang` is invisible; a late `data-theme` is a flash of the
palette the operator did not choose, on every single load.

### The identity it fetched on every load and used for one thing

`GET /admin/whoami` has been called on mount since Track G1. Its answer fed exactly one decision:
which nav entries to hide. So the console knew who you were and never told you — on a product where
four roles see four different navs, an operator who could not find a screen had no way to tell
whether that was the role or the screen, and an operator with two accounts had nothing at all to say
which one a tab was signed in as.

### Why one menu instead of two more buttons

The header had eight controls and wrapped to a second row under `md`. Identity, appearance, language
and sign-out are one subject — "this is me, and this is how I want the console" — and the convention
everywhere is to put them behind the avatar. Folding in the locale switch and the sign-out button
makes this a net *reduction* of one header control while adding two capabilities. Both folded
controls are set-once preferences that persist per browser, which is what makes a click acceptable;
a control used during a task would not belong there.

The identity block is absent rather than skeletal when `whoami` has not answered or has failed. The
signal cannot tell those apart, and widening it to a three-state panel would be modelling with no
consequence, because both render the same thing. What matters is that everything else in the menu
works without an identity: the theme, the language and the way out do not depend on knowing who you
are, and the moment an operator most needs to sign out is the moment something has gone wrong.

### Escape, and a helper that was private for no reason

`useEscape` lived inside `kit.tsx`, where the modal and the drawer could see it and nothing else
could — so the three dropdowns in the header had no way out but tabbing back to the trigger. Same
shape as `lib/errors.ts` in Stage 5: a helper visible to a few files, so everyone else went without.
It moved to `lib/escape.ts` and all three dropdowns have it.

It went to `lib/` rather than being exported from `kit.tsx` for a mundane reason with a measured
cost, which is the next section.

### The 14 kB regression, and the guard that now catches it

The account menu wanted one status pill and imported `StatusBadge` from `components/kit.tsx`. That
is a correct import; it typechecks; every test passed; every screen worked. It also moved the entire
CRUD kit — every table, modal, drawer, pager and confirm dialog — out of its lazy chunk and into the
bundle every first visit downloads.

| | before | after the import | after the fix |
| --- | --- | --- | --- |
| shell chunk | 50.6 kB (16.0 gzip) | **64.9 kB (19.6 gzip)** | 55.0 kB (17.1 gzip) |
| `kit` chunk | 10.2 kB, lazy | **gone — merged in** | 9.7 kB, lazy |

The only evidence was a chunk name disappearing from a build log nobody diffs. `StatusBadge` moved
to `components/ui.tsx`, where a dependency-free pill belongs, and its twenty-one importers were
repointed.

The fix is not the interesting part, because the next component to want one thing from the kit will
do this again. `dashboard/tests/shell-bundle.test.ts` walks the module graph from `main.tsx` through
static imports only — the set that lands in the first paint — and fails if anything in it imports a
module meant to load lazily. It is derived rather than listed, because a hand-maintained list of
"the shell's modules" goes stale on the first new component and then passes forever. It also pins
that the eager graph reaches exactly three screens: `Login`, `Setup` and `AcceptInvite`, the ones an
unauthenticated visitor can reach, which `App.tsx` imports eagerly on purpose so that signing in
does not wait for a round trip.

Verified by reinstating the bad import and watching it fail with
`components/AccountMenu imports components/kit`.

### What Stage 6 has left

Iconography — the nav icons deferred from #261 — and nothing else. Typography, colour, spacing,
elevation, motion, dark mode and the header work are done.

## Stage 6, part three: the icons, and how they got here (2026-09-09)

The last item. #261 collapsed the nav and deliberately left the icons out, with the reason recorded
at the time: "thirty emoji chosen by me would be decoration the visual system pass would redo".
That still holds, and it is worth spelling out why, because the tempting shortcut is the bad one.

### Why not simply draw them

An icon earns its place by letting an operator stop reading the word — they learn the shape and go
straight to it. That only works if the set is *consistent*. Thirty glyphs at thirty different stroke
weights and optical sizes are visual noise, and noise does not merely fail to help: it makes the two
or three genuinely recognisable icons harder to pick out, because the eye has more shapes to reject.
Hand-drawing a coherent set of thirty is a designer's job. Hand-drawing an incoherent one would have
been worse than the plain text it replaced.

### Why not import an icon package

That is the ordinary answer, and `AGENTS.md` §2 forbids it without an ADR merged first — correctly,
because a runtime dependency is a supply chain, and this one would have been added for decoration.

### What was done instead

The geometry is **transcribed** from Lucide's published SVGs (ISC, 2077 icons) by a generator, and
the glyphs the console uses — thirty-six at the time, thirty-one after the group headings gave
theirs up — are checked in as source in
`dashboard/src/components/icons.tsx` with the licence notice retained. No entry in `package.json`,
nothing in the lockfile, nothing in `node_modules`, nothing for Dependabot or `deny.toml` to
consider — and only what is drawn ships. The one thing not to do is hand-edit a `d` attribute: the
value is a transcription, and a transcription that has been touched is a drawing with a false
provenance.

The generator is a fifty-line Python script; the reproducible part is the two commands and the
mapping. To regenerate against a newer Lucide, outside the repository:

```
npm pack lucide-static@<version>
tar xzf lucide-static-<version>.tgz
```

then, for each name in `ICON_NAMES`, take the child elements of `package/icons/<name>.svg` verbatim
— every `<path>`, `<line>`, `<circle>`, `<rect>` — and emit them as the JSX body of that glyph. The
wrapper `<svg>` in `Icon` carries every shared attribute (the viewBox, `fill: none`,
`stroke: currentColor`, the 2px weight, the round joins), so a glyph in the file is only geometry.
Every one of the thirty-six was checked back against its source element-by-element and
attribute-by-attribute before the tarball was deleted; that check is what makes "transcribed" a
claim rather than a hope. Deleting a glyph needs no tarball — the five that went were removed
whole, and the orphan check is what said which five.

Real elements rather than `innerHTML`: the generated JSX typechecks, renders through Solid's
compiler like any other markup, and is reviewable in a diff.

### Where the icon lives in the model

On the screen, in `state/screens.ts` — the table the router, the nav, the breadcrumb and the palette
all read. `Screen.icon` is a required `IconName`, so a screen added without one is a compile error
rather than the single gap in a column of thirty. `IconName` reaches `screens.ts` as an
`import type`, so the union is checked without the state layer taking a runtime dependency on a
component.

`NAV_GROUPS` entries carried one too, until the accordion (see *The nav, rewritten* below) took the
icons off the group headings — so the set is now exactly one glyph per screen, and the five that
only the headings drew were deleted rather than left as orphans.

### The cost, measured

| | shell chunk |
| --- | --- |
| before the icons | 55.0 kB (17.1 gzip) |
| after 36 glyphs | 67.5 kB (20.9 gzip) |

3.8 kB gzipped on a first visit, and it belongs in the shell rather than a lazy chunk because the nav
renders on every authenticated screen — deferring it would mean the nav paints without icons and
then reflows. The CSS did not change at all: the icons use `h-4 w-4 shrink-0`, utilities the tree
already had.

### What is tested, and what is not

Not tested: that every screen has an icon, and that the name resolves to a glyph. Both are
compile-time facts (`Screen.icon` is a required `IconName`; `GLYPHS` is a `Record<IconName, …>`), and
a runtime assertion of either could only ever pass.

Tested, because each has a failure nothing else would catch:

- **The icons stay silent.** Every glyph rides beside a visible label, so the label is the accessible
  name and `aria-hidden` is on the wrapper. Add a `<title>` to a glyph — the obvious "helpful"
  change — and every nav entry announces its name twice, which a sighted reviewer cannot see.
- **No glyph is orphaned**, in either direction. A vendored glyph nobody draws is bundle cost with no
  benefit, and deleting a screen would leave one behind silently.
- **No two glyphs share geometry**, which would mean a transcription took the wrong source — an icon
  that looks plausible in the wrong place rather than one that looks broken.

One imprecision found while writing this: `shell-bundle.test.ts` counted `import type` as a runtime
edge, and `state/screens.ts` type-imports `IconName` from a component. `verbatimModuleSyntax` erases
those entirely, so the guard would have reported a bundle cost that does not exist — and worse, would
have fired on a future type-only import from `kit.tsx`. It now excludes them, verified both ways: a
type-only import of `kit` passes, a value import of it fails.

## Stage 6 is done

All seven subjects of item 17: typography (already clean), spacing (already clean), colour (already
clean), elevation, motion, dark mode, iconography, and the header/identity work. Two were broken
rather than missing, one gate was auditing the wrong palette, one repo rule overruled a judgement
call of mine, and one 14 kB regression was caused and caught inside the stage.

That closes the plan's six stages. What remains outside them is recorded in the roadmap rather than
here: Stage 1c (D1 per-admin login, which changes an authentication boundary and needs an ADR first),
the twenty-seven remaining copies of the `ApiError` ternary (mechanical, not a defect), and bulk
actions — which are on the owner's checklist but which no screen has row selection for today, so
they are new capability rather than cleanup, and they are where an admin console does damage at
scale. That one is a question for the owner, not a default to pick.

## The nav, rewritten: three questions it could not answer (2026-09-09)

Reported by the owner, in their words: the left nav's active dropdown is unclear and too long, and
you cannot see which tab is open. Three separate faults, and each was measurable rather than a
matter of taste.

### What was actually wrong

**The open entry and the hovered entry were the same colour.** The entry an operator was standing on
carried `activeClass="bg-surface-raised font-semibold"`. Every entry carried
`hover:bg-surface-raised`. In the light palette `--surface-raised` is `oklch(0.995 …)` against a
`--surface` of `oklch(1 0 0)` — a half-percent step in lightness, which is at the edge of visible on
a good monitor and gone on a shop's. So the question "which screen am I on" was answered by a tint
the pointer produced anyway, plus a font weight.

**The open group and the closed group were the same too.** Both headings were `text-ink-muted`, both
`font-medium`, both the same size. The whole difference was one character: `▾` or `▸`.

**And nothing bounded the nav.** `<main>` had `overflow-y-auto`; the nav had nothing. Six groups
could all be open at once — thirty entries, around 1200px — so on a laptop the nav made the *page*
tall and the page's own content went under the fold.

### What was done

- **The open entry is an accent tint.** Two new tokens, `--selected` and `--selected-ink`, in all
  three palettes; the pair is gated as text by `scripts/wcag-contrast.mjs` (7.33:1 light, 9.03:1
  dark). Not a side stripe: this tree bans a coloured left border as an accent (it reads as a nested
  scrollbar and it moves the text). Hover moved to `bg-canvas`, so the two states are different
  grounds rather than two versions of one.
- **Which state is drawn is read from the screen table, not from the link.** `<A>`'s `activeClass`
  matches on a path *prefix*, so `/stores/new` used to light Stores up as well and the nav claimed
  two open screens. The nav now compares `screenIdAtPath` against the entry's id, which is exact.
  `aria-current` still comes from the router, which already used an exact match — so the visible
  state and the announced state now agree.
- **The open group is told apart three ways at once**: ink from muted to full, weight from medium to
  semibold, and one chevron turned rather than two swapped. A closed group holding the open screen
  wears a dot, labelled *Contains the open screen* — its entries are `hidden`, so without the
  heading saying it the accordion could put an operator somewhere the nav did not admit to.
- **One group open at a time** (`lib/nav-groups.ts`). That is what makes the nav a fixed, short
  shape — the headings plus at most one group's entries — however many groups the console grows. The
  remembered answer became a single key, with `null` for "I closed the lot" and `undefined` for "the
  operator has never said", which is the state the containment rule answers. The old stored shape (a
  boolean per group) and a key naming a group that no longer exists both read as "nothing
  remembered", because a stale key must degrade to a working nav rather than to a nav with nothing
  open.
- **From `md` up the shell is the viewport**: the nav and the page scroll in their own boxes. Below
  `md` nothing is bounded, because there the nav is a disclosure that pushes the page down, and
  squeezing the page into a shrinking box instead would be a different and worse control.
- **Density, without giving up touch.** Group headings are 48px below `md` — where a heading is
  tapped — and 32px from `md` up, where a mouse does not need 48. Entries gained the touch minimum
  they never had below `md` (they were 40px everywhere, which is under the 48 the tokens declare)
  and tightened to 36px above it.

The honest cost: reaching a screen in another group is a click on that heading and then the entry,
where before it could be one click if that group happened to be open. The command palette is the
one-click path for an operator who knows where they are going, and it does not care about groups.

### The regrouping — six categories became eight

Two of the six were sized by how the console was built rather than by what an operator does with it.
"Master data" held eleven entries: the menu, the floor plan, the kitchen stations, the staff roster,
the reason codes, the stores. That is not a category, it is everything that is not a report — and a
category whose contents nobody can predict is worse than none, because you read all thirty names
every time.

Two of them also filed screens under headings that invited the wrong conclusion, which is the more
expensive failure:

- **Subject requests** sat under Settings. It is the instrument that erases or exports a named
  customer's data under Decree 13 (ADR-0076). Nobody looks for that beside a store's opening hours,
  and "a setting" is exactly what it must not read as. It is now under **Compliance**, with the audit
  trail — the other thing an inspector asks for.
- **People** sat beside **Admins** under a heading about access. People are shop staff with PINs on a
  till; admins are console users with a password and a role over the whole tenant. Filing them
  together invites the belief that adding a person grants console access. They are now two groups
  apart: People is Operations, Admins is Access.

| Group | Entries |
| --- | --- |
| Overview | store overview, reports, alerts |
| Menu & pricing | menu, layout, media, channels & payments, campaigns, tax rates |
| Operations | floor, kitchen stations, inventory, reason codes, people |
| Stores & devices | stores, fleet, devices, activation, OTA, reconciliation |
| Settings | configuration, store settings, translations |
| Access & integrations | admins, API keys, webhooks |
| Compliance | audit, subject requests |
| My account | my sessions, my security |

Six entries is the ceiling now, where the largest was eleven, and `tests/nav-groups.test.ts` holds
both that and the arithmetic: every screen filed exactly once, and `newStore` — reached through
Stores, not the sidebar — the only screen deliberately unfiled. (UX Phase 2 regrouped the nav by
what HQ does and added `OPENED_FROM`, the screens opened from another one: see
[`ui-ux.md`](ui-ux.md) §5.)

One consequence worth naming: on `/stores/new` no group is open, because the wizard is in no group.
That is the honest answer rather than a bug — no nav entry corresponds to the wizard, so marking one
would be a lie — and eight short headings is a usable nav. It is asserted rather than left to chance.

---

# Wave 4 — the console as an end user sees it (2026-09-14)

**Status** Approved by the owner on 2026-09-15; **PR-1 delivered**, PR-2 next.
**Decisions** D1–D8 recorded below (owner, 2026-09-14). **Baseline** `main` @ `0980d31`,
dashboard `pnpm build` green, 200 tests / 30 files.

| PR | State |
| --- | --- |
| PR-1 · What the console says wrong | **Delivered** — V10 V11 V12 V13 V15 V17, F1 F2 F3 F12; 216 tests / 34 files |
| PR-2 · Visual foundation | **Delivered** — D1 D2 D3, V1 V2 V3 V7; 218 tests / 34 files |
| PR-3 · The kit, completed | **Delivered** — D5 D6, V16 V20, and V19 on the Stores table; 229 tests / 36 files. Five of the planned components; see the delivery note below for the four that moved to PR-4/PR-6 |
| PR-4 · One way to create | **Delivered** — D4, V4, ADR-0121 §6; 230 tests / 36 files |
| PR-5a · Which node is stale (backend) | **Delivered** — F6, F7; 477 cloud tests |
| PR-5b · `PublishBar` + the hub's stale-node card | Next — F13, F4 |
| PR-6 … PR-8 | Planned, in the order below |

**One measurement corrected.** D2 estimated "three weights, about 150 kB". Google serves Noto Sans
as one *variable* file per subset covering every weight, so what shipped is six files and 331 kB in
the repository — but `unicode-range` means a reader downloads only the subsets on screen: **36 kB for
an English console, 50 kB for a Vietnamese one**, which is better than the estimate on the number
that matters. `dashboard/public/fonts/README.md` carries the per-file table.

Wave 3 fixed the console from the code outwards. Wave 4 started from the other end: the real
console was run against a local `pos_cloud` (three fictional stores, one seeded with a full
tree, one never published), 42 screenshots were taken across 30 screens in light, dark and phone
width, and the result was scored as a user who knows UX would score it. The verdict, in one
line: **clean but not beautiful, usable but not easy** (3.1 / 5 across ten dimensions). The
findings, the component spec and the debate are in the review artifact ("Một Đợt Phát Hành",
v2); this section is the part that has to live in the repository — what was decided, what will
be done, in which order, and what makes each step green.

## 4w.0 Decisions taken (owner, 2026-09-14)

| # | Question | Decision |
| --- | --- | --- |
| D1 | Brand red is both the primary and the destructive button | **Neutral primary.** This is a framework, not a brand site. `--primary` becomes a neutral ink; red is danger only; `--accent` is a per-fork brand token (logo, focus ring, nav tint). |
| D2 | Typeface | **Noto Sans, self-hosted**, subset Latin + Vietnamese + Cyrillic + Greek via `unicode-range` (~150 kB total, one request each on first use). Thai / Devanagari / Arabic packs ship with the country module that needs them; CJK falls back to system fonts. `tabular-nums` on every numeric column. |
| D3 | 48 px buttons everywhere | **Two scales.** Till 48 / 56 unchanged; console 40 default, 32 in rows and toolbars. `docs/ui-ux.md` §2 is amended in PR-2. |
| D4 | Two ways to create a store | **One "New store" → wizard**, with a "skip key and installer, create the record only" step. |
| D5 | Refresh buttons | **No Refresh button anywhere.** Every mutation re-reads its own resource; live screens (hub, fleet, alerts, OTA, reconcile) revalidate on window focus and every 30–60 s. The resource helper lands per screen inside PR-3 rather than as a separate wave. |
| D6 | Get-started card | **Collapses** to a one-line strip once one step is done. |
| D7 | Step-budget ceilings | **Set in PR-8, as each flow's measured cost** — a no-regression ratchet rather than the expected round 4 / 6 / 3. Five of the seven flows land at or under D7's numbers; two do not, and the reason is recorded below and in `dashboard/scripts/step-budget.mjs`. |
| D8 | Where a scheduled publish is converted to an instant | **On the cloud**, from the store's published `locale.timezone` and `business_date_cutoff` (option O2). Edge-side conversion (O3) is deferred to the B·W7 line of the roadmap. |

### The clarifications behind five of the decisions

Five of the eight were not a plain "agree with the recommendation"; the owner asked a question
first, and the answer is what the decision rests on. Recorded here so the decision can be
re-read with its reason, not only its outcome. The questions were asked in Vietnamese and are
paraphrased.

**D1 — "This is a POS core framework: keep the colours generic so anyone can use it, and do
not centre it on one brand."** Agreed, and it goes further than the recommendation (which had
been to keep the brand red as primary). The primary button becomes a neutral ink; red is kept
for warnings and destructive actions only. The brand colour becomes one token, `--accent`, that
each fork sets for itself and that is used on the logo, the focus ring and the selected nav
tint — never on a button. The framework default for it is a quiet blue-grey. This is what
`docs/ui-ux.md` already promised: per-tenant branding means changing tokens, not components.
PR-2 splits `--primary` from `--accent`; the buttons on all 32 screens follow automatically.

**D2 — "Which typeface covers the most countries? This is a core framework."** Noto Sans, the
family built for exactly that purpose ("no tofu": no empty box in any script). Self-host the
Latin, Latin-extended, Vietnamese, Cyrillic and Greek subsets in three weights (about 150 kB);
`unicode-range` means the browser downloads only the scripts on screen. Each country module
brings its own script pack when it needs one — Thai, Devanagari, Arabic, each 50–150 kB, loaded
only when the console or a store uses that locale. CJK is not bundled (several MB per weight);
it falls back to the system font (Yu Gothic, Hiragino, Noto CJK on Android), whose Latin glyphs
are close enough to Noto not to jar. Noto Sans has tabular numerals, which the tables and KPIs
lack today. Inter was not chosen because it covers Latin, Cyrillic, Greek and Vietnamese only —
no Thai, no Indic, no Arabic — a dead end for a framework that already ships VN, JP and IN
modules.

**D5 — "Why does it not refresh itself? Why a Refresh button at all?"** The owner is right: the
button should not exist. It exists because thirty screens each hand-wrote their own data
loading and none re-reads after a save. The fix is at the root: after every Save or Publish the
screen re-reads exactly what it changed; the live screens (Fleet, Alerts, OTA, the hub)
revalidate when the tab regains focus and every 30–60 seconds. Result: no Refresh button
anywhere, and no interim "fold them into one icon" step. Plan change: the resource helper does
not wait for PR-6; it lands with PR-3, screen by screen — whichever screen is touched loses its
Refresh button at the same time.

**D7 — "What is counting clicks for?"** It is a gate in CI, not a reporting metric. The
repository already has a script that measures seven core admin flows
([ADR-0109](adr/0109-counting-the-taps-an-operator-makes.md)). Once a ceiling is set, anyone who adds an
"Are you sure?" box to the price-change flow turns the build red immediately — daily work
cannot get slower by degrees without anyone noticing. Today the ceilings are empty, so the
script only prints the counts. The real question is therefore only "when to set the numbers".
Answer: in PR-8, after `PublishBar` and releases have actually shortened the flows; set now,
every publish flow would be red for the reason this wave already knows. Expected ceilings
4 / 6 / 3 (create / publish / find).

**Delivered in PR-8, and the expected numbers did not survive contact.** The measurement the
gate had been printing since Q7 says: price change 8, shop online 1, provisioning 5, machine
replacement 4, cohort publish 4, alert acknowledgement 2, capability publish 3. Two of those
cannot reach D7's ceilings without giving something up that the wave deliberately built:

* **Provisioning is 5 against a create ceiling of 4.** The wizard's three steps are a dependency
  order — the store must exist before a key can be scoped to it, and the key must exist before the
  installer can embed it. Reaching 4 means not scoping the key to its store.
* **The price change is 7 against a publish ceiling of 6.** PR-8 removed the one removable tap
  (the publish card now starts on the menu you opened, instead of asking which menu a second time).
  The seventh is **Publish** itself, and dropping it means publishing on save — which is the
  safeguard the flow is measured to protect, not overhead.

So the ceilings shipped are each flow's measured cost. That keeps D7's stated purpose intact —
adding a tap to a core flow turns the build red and the new number has to be argued into the
file — and drops only the roundness of 4 / 6 / 3, which no evidence supported. Where a flow
already sits at or under D7's number, the ratchet *is* D7's number.

**D8 — "Does a scheduled publish follow each store's edge machine, or the cloud's config for
that edge's timestamp?"** The cloud, not the edge clock. Today the cloud holds one absolute
instant typed by the admin on the admin's machine; at that instant it activates the new
version, and the edge pulls it within 30 seconds with no notion of time of its own. The
decision (option O2): the admin enters "00:00 local" or "start of business day"; the cloud
converts it per store using the timezone already declared for that store in Store settings
(`locale.timezone` and `business_date_cutoff`), so each store gets its own instant; the cloud
activates at that instant; the edge pulls as usual. The edge machine's clock takes no part —
deliberately, because a machine clock can be wrong, and a store that is offline at that moment
still receives the right version when it reconnects. The later option (O3), where the edge
switches on its own clock even while offline, needs the edge to hold two versions at once and
touches an architectural rule; it is deferred to the B·W7 line of the roadmap.

## 4w.1 What the run found — the twenty findings, by kind

Three kinds, because they need three different fixes and the order below depends on telling
them apart.

**Says the wrong thing (fix in PR-1, no design needed).**

- V10 · A store nobody has published to answers `404` from `configVersions`, and the get-started
  card shows "Could not check" in red. Not a failure; an empty list.
- V11 · Fleet and OTA compute online / in-sync with their own strings; the hub uses
  `lib/posture.ts`. The same box can be "Online" in one place and "Last seen 2 h ago" in another.
- V12 · Three background tasks (`alert_evaluator`, `archive_retention`,
  `scheduled_publish_activator`) show their snake_case key on Fleet — no label.
- V13 · Breadcrumb on console-level screens (Alerts, Audit, Admins, My security) still names a
  tenant and store that the screen ignores.
- V15 · Store settings never loads the published `locale` / `store_profile`; every open shows
  framework defaults (VND, Asia/Ho_Chi_Minh, cutoff 04:00) even for a store that runs something
  else. Saving from that screen silently overwrites the published values.
- V17 · Channels & payments still says "Choose a store above to publish" — the store picker is
  in the top bar now.
- F1 / F2 / F3 / F12 · Get-started's "config" step links to the raw Configuration screen instead of
  Store settings; the wizard's next step does the same; Activation never says "one code per box"
  ([ADR-0118](adr/0118-one-credential-per-box-and-the-cloud-learns.md)); Configuration shows the raw JSON editor
  first and "Publish a level" as a peer, where the JSON is the advanced path.

**Looks unconsidered (fix in PR-2 / PR-3, needs the decisions above).**

- V1 · 28 solid danger buttons across the run; red is primary, destructive and brand at once.
- V2 · No `max-width` on any screen; forms stretch to 1440 px.
- V3 · 48 px buttons in table rows; the Stores table is 1.5× the height it needs.
- V4 · Three create patterns still live side by side (header button → FormPanel; "Add…" card;
  wizard link) — ADR-0121 §6 is half-finished.
- V5 · Thirty Refresh buttons on thirty screens.
- V6 · Three shapes of empty state (inline sentence, muted card, full `EmptyState`).
- V7 · Emoji as header icons on eleven screens; the icon set from Stage 6 covers them.
- V8 · No chosen typeface; the console renders differently on every OS.
- V9 · Phone width clips eight tables with no horizontal scroll container.
- V14 · Technical details (ULIDs, ETags) open inline and push the row down.
- V16 · Hub KPIs are plain paragraphs; nothing is a number at a glance.
  *(Closed: `KpiTile` on the hub in PR-3, and **PR-8** finished it — `FormSection` and
  `StickyActions` landed with Store settings as their caller, which is exactly where PR-4's
  correction sent them.)*
- V18 · `DataTable` has one density; no compact rows, no card mode below `md`.
- V19 · Row actions are five inline buttons; no kebab.
- V20 · Date and time inputs are bare `<input type="date">` with no timezone hint.

**Missing a function (PR-5 → PR-7, needs a contract change).**

- F6 · A config version does not record which node it published; nothing can answer "which
  nodes of this store are stale".
- F7 · Prerequisite rules (tax before menu, locale before anything) exist only in the batch
  publish ([ADR-0122](adr/0122-a-store-group-is-a-delivery-cohort.md)); a single publish can
  still be made out of order.
- F8 / F9 / F10 / F17 · No release: nothing groups several nodes to several stores under one
  schedule, reports node × store, or converts "Monday 04:00 at each store" into per-store
  instants (D8).
- F11 / F13 / F15 / F16 · No generic preview before publish; twenty hand-made publish buttons
  instead of one `PublishBar`; no CSV import for items; no cross-entity search.
  *(F13 closed in PR-5; **F11 closed in PR-8** — `POST /admin/config/preview` compiles any node the
  cloud's node table knows and the bar shows the diff before the write. **F15 closed in PR-8** — the
  item master imports over ADR-0075's dry-run-first rail, round-tripping the export's own columns.
  **F16 closed in PR-8** — the palette searches shops and items by name; the employee roster is
  excluded as a T1 call, so people are still found on the People screen behind its own permission.)*

## 4w.2 The plan — eight PRs, in dependency order

Each PR is one unit: open → CI green → merge → next. The order is by *which one uses which*,
not by importance: PR-2 sizes the buttons before PR-3 builds `RowActions` from them; PR-3 has
`Toolbar` before PR-5 builds `PublishBar` into it; PR-5 knows which node is stale before PR-7
can say what a release is waiting on. PR-1 is first because it fixes what is actually wrong and
depends on nothing. Every PR keeps `cd dashboard && pnpm build` green (tsc · i18n lint · i18n
parity · contrast · installers · step-budget · vitest · vite) and adds the tests named under it.

### PR-1 · What the console says wrong (no contract change, no migration)

Depends on: nothing. Size: 1–2 days.

1. `api/client.ts` — `configVersions` returns `[]` on `404` (V10). Test: stubbed `fetch` →
   empty list, get-started shows "not yet" rather than "Could not check".
2. `screens/Fleet.tsx`, `screens/Ota.tsx` — presence and config badges from
   `lib/posture.ts` (`onlineVerdict`, `configVerdict`); drop the local `online` / `inSync`
   strings (V11). Three task labels added to `TASK_LABELS` (V12).
3. `components/Shell.tsx` — breadcrumb omits tenant / store when the matched screen is
   `tenantScoped: false` (V13). Test in `shell-nav.test.tsx`.
4. `screens/StoreSettings.tsx` — on open, `api.effectiveConfig(tenant, store)`; hydrate the
   `locale` and `store_profile` fields from it, reset to defaults first when the store changes;
   one muted line: "Running now: published <date>" or "Nothing published — framework defaults
   shown" (V15). New `tests/store-settings.test.tsx`.
5. `lib/get-started.ts`, `screens/NewStore.tsx` — the config step and the wizard's next step
   both open Store settings; hint names the four publishes in order (Store settings → Tax
   rates → Menu → People) (F1 interim, F2). Update `wizard-next-steps.test.tsx`.
6. `screens/Activation.tsx` — one sentence: one code activates one box (F3).
7. `screens/Config.tsx` — the raw JSON editor moves under a `<details>` "Advanced"; "Publish a
   level" stays first (F12).
8. `i18n/en.json`, `i18n/vi.json` — keys for all of the above; copy fix on Channels (V17).
9. `CHANGELOG.md` `[Unreleased]` · this section's status line.

### PR-2 · Visual foundation (decide once, change in one place)

Depends on: nothing (parallel with PR-1). Size: 1–2 days.

1. `styles/tokens.css` — `--primary` split from `--accent` (D1); a danger hue that is not the
   brand red; `--measure` (65 ch) for running text; `tabular-nums` utility.
2. `styles/app.css` — `@font-face` for self-hosted Noto Sans subsets with `unicode-range`
   (D2); fallback stack; files under `dashboard/public/fonts/` with a size gate.
3. `components/ui.tsx` — `Button` gains `size: sm | md | lg` (32 / 40 / 48) and variants
   `primary | secondary | ghost | danger-ghost`; solid `danger` allowed only inside
   `ConfirmDialog` (V1, V3).
4. `PageHeader` — `actions` slot, one-line description, `Icon` from the Stage 6 set instead of
   emoji (V7).
5. `Shell.tsx` — `max-width` on `main` per screen kind: forms `~72 ch`, tables full (V2).
6. `docs/ui-ux.md` §2 — till 48 / 56, console 40 / 32 (D3).
7. Gates: `visual-tokens.test.ts` refuses a solid danger class outside `ConfirmDialog`;
   `wcag-contrast` re-run on the new hues; bundle-size guard extended to the font files.

### PR-3 · The kit, completed — and applied so it does not drift

Depends on: PR-2. Size: 3–4 days.

1. New in `components/kit.tsx`: `Tabs`, `KpiTile`, `Toolbar`, `RowActions` (kebab),
   `FormSection` + `StickyActions`, `DateField` / `DateRange` / `DateTime` (with the store's
   timezone shown, V20), and one `EmptyState` as the only empty-state shape (V6).
2. `DataTable` — `density: compact` at 44 px rows; card mode below `md` (V9, V18);
   `TechnicalDetails` moves into the row kebab (V14, V19).
3. Apply: Catalog / wizard / Alerts → `Tabs`; hub → `KpiTile` (V16); ~25 tables → `Toolbar` +
   `RowActions` (the 28 solid danger buttons become kebab entries); Store settings →
   `FormSection`; Reports / Campaigns → `DateField`.
4. `lib/resource.ts` — `createAdminResource`: load · error · refetch after mutation · ETag ·
   skeleton; revalidate on focus and on an interval for live screens. Migrated **per screen as
   that screen is touched above**, and that screen's Refresh button is removed at the same time
   (D5, V5).
5. Get-started collapses to a one-line strip once one step is done (D6).
6. Gates: `empty-state.test`, `tabs.test`, `kit-adoption.test` (no `Card title=add|create`, no
   solid button inside a table row, no `t("action.refresh")` on a migrated screen).

**Delivered (2026-09-15), and what moved.** Shipped: `Tabs`, `KpiTile`, `RowActions`, `DateField`,
`DateRange`, `lib/resource.ts`, the get-started fold (D6), the Refresh buttons removed from six
screens with Alerts revalidating on focus and on a timer, and `kit-adoption.test.ts` — which is the
reason four planned components are **not** here. That gate fails the build when a kit export has no
caller, and `Toolbar`, `FormSection`, `StickyActions` and `DateTime` have none until the screens
that want them are rebuilt: `Toolbar` is PR-6's (it wraps the screens moving onto the resource
helper), `FormSection` and `StickyActions` are PR-4's (the "Add…" cards becoming `FormPanel`), and
`DateTime` is PR-7's (a release's effective moment is the first field that needs a store's timezone
printed beside it). A component library that ships ahead of its screens is a library nobody reads,
so they land with their callers rather than as speculative exports.

Also deferred, deliberately: `DataTable`'s `density: compact` and its card mode below `md` (V9,
V18), moving `TechnicalDetails` into the row kebab (V14), and the rest of the `RowActions` sweep —
**V19 is applied to the Stores table here, not to the other ~25**, which is where the plan's "~25
tables" line lands. All four are changes to the table every list screen already renders, and PR-6
rewrites how those screens read their data — doing both at once would put a layout change and a
data-flow change in the same diff. They go with PR-6.

**Caught up (2026-09-16).** V9 and V18 are closed: below `md` a row is a card, and `density:
compact` exists for reference grids. `Toolbar` landed with its three callers at the same time —
Audit, Reports' X/Z panel and Catalog → Items, which had each rolled the same filter row by hand,
and which is the "screens that want them" this note was waiting on.

**V19 is closed at three tables, not twenty-five, and the "~25" line above is retired.** The sweep
was attempted mechanically and the result was measured before it was kept. Of the 22 rows in the
console that render an action cell:

- **16 carry two verbs** — almost always Edit plus Archive/Restore. V19's case is a row "whose
  widest column is its verbs", counted at up to five; a row with two is not that row. A kebab there
  costs a tap to reach *either* verb and saves a few pixels of width. Left inline.
- **3 more carry three or more but lead with the row's own primary action** — Catalog → Menus opens
  with "Open placements", which is step 3 of the flow D7 measures. Folding a row's primary action
  into a menu is not what `RowActions` is for (its own docstring lists Edit, Archive, Revoke,
  Details, Resend — all secondary), and here it would have cost the price flow a tap that the step
  budget cannot see, which is [#432](https://github.com/buitrungtuan-4ps/pos-framework-4ps/issues)'s
  blind spot exactly. Left inline.
- **3 qualify and are folded**: Campaigns (Edit · Vouchers · Delete), Reason codes (Edit · Retire ·
  Delete) and Store groups (Edit · Edit shops · History · Archive). Stores' shop table was already
  folded in PR-3.

The finding was written when rows did carry five verbs. Waves since have moved most of that weight
into drawers and detail panels, so the premise expired before the sweep ran. **The rule to apply
from here is three or more *distinct* verbs, none of them the row's primary action** — counting
`<Button>` elements overcounts, because one verb that reads "Archive" or "Restore" is two elements
behind a `Show`.

**Still open: `TechnicalDetails` into the row kebab (V14)**, which is now a smaller job than it
looked — it only applies where a kebab exists, which is four tables.

`createAdminResource` is on Alerts only. The helper is the deliverable here; the migration is
per-screen and explicitly PR-6's, as §Sequencing already said.

Two items in this section were already true and needed no code. **V6** — every screen that renders a
`DataTable` already passes the kit's `EmptyState`; there is no second empty-state shape left to
unify. And the planned gates `empty-state.test` / `tabs.test` are one file, `kit-adoption.test.ts`:
a test that asserts every kit export has a caller subsumes "the screens use `EmptyState`" and "the
screens use `Tabs`", and it catches the next component to drift rather than only these two.

### PR-4 · One way to create (finishes ADR-0121 §6)

Depends on: PR-3 (`RowActions`, `Toolbar`). Size: 1–2 days.

1. `People.tsx`, `Floor.tsx` — the "Add…" cards become `FormPanel` opened from the header.
2. `Stores.tsx` — one "New store" that opens the wizard; the wizard gains a "create the record
   only" step (D4, V4); the Organisation card shrinks and "Archive organisation" moves to a kebab.
3. `tests/authoring-controls.test.ts` (gate U3) extended to the three screens.

**Delivered (2026-09-15).** All three, plus the Refresh buttons D5 left on People and Floor. Two
notes on what turned out differently from the plan.

*The wizard already had the step.* Its second page carried "Skip for now", which is exactly D4's
"create the record only" — a registry row, no key, no installer. What was missing was that the
button did not say so, and that the Stores screen offered a second button doing the same thing with
no warning at all. So the work was to delete the duplicate and rename the survivor: "Skip the key —
create the record only", with a line saying the store exists but cannot sync or trade until a key is
issued from its own row. The Stores header's Create is a link to the wizard now, and its `FormPanel`
is an edit panel.

*The U3 gate had a blind spot, and this is what closed it.* `authoring-controls.test.ts` stood down
as soon as a screen had any panel — and People and Floor had one each (a Drawer for roles, a Modal
for PINs) while still carrying an "Add employee" / "Add area" card permanently open under the table.
That is the owner's original report, unchanged, passing a gate written for it. The new check reads
the `Card`'s **message key**: a title naming an add or a create, on a card holding a field
primitive, is a violation. Syntactic on purpose — rewording the English cannot defeat it.

**Correction to PR-3's delivery note.** It said `FormSection` and `StickyActions` would land with
PR-4. They have not: the two panels this PR opens hold one and two fields, and a section header over
a single field is furniture. The form that wants them is Store settings, whose remaining V16 work is
**PR-8**'s; they go there, with their caller, or not at all.

### PR-5 · Which node is stale (small backend, unlocks everything after)

Depends on: PR-3 (`Toolbar`). Size: 4–5 days. Backend can start while PR-2 / PR-3 are in
progress.

1. `crates/pos-cloud` config tree + `store-postgres` — `node_key` recorded on every published
   version (additive migration); `GET /admin/stores/{id}/config/nodes` returns, per node:
   published version, held version, last author edit (F6). `routes.txt` additive; snapshot and
   `openapi-admin` regenerated.
2. Prerequisite rules from ADR-0122 applied to single-node publish as well (F7); refusal names
   the missing prerequisite.
3. `PublishBar` in the kit — target · state · preview when available · Publish — modelled on
   Configuration's; replaces the hand-made publish blocks on 13 screens (F13). Gate: no
   `api.publish*` call from a screen file.
4. Hub Configuration card lists the stale nodes; get-started step 5 becomes four sub-lines;
   "needs republish" flag on the hub and in the config tree (F4).
5. Tests: `publish-bar.test`, `config-nodes` route test, prerequisite refusal test.

**Split into 5a (backend, delivered 2026-09-15) and 5b (console).** The two halves have no shared
file and different review surfaces — one is Rust and a wire contract, the other is thirteen screens
— so they land separately. **5a** is items 1 and 2: the node keys recorded on every published
version, `GET /admin/stores/{id}/config/nodes`, and the §7 prerequisites applied to the single-store
publish path. **5b** is items 3 and 4: `PublishBar` and the hub's stale-node card.

Three notes on what 5a turned out to be.

*No migration.* The plan said "additive migration". The config tree is persisted as **one JSON
document** (`config_trees.state`, migration 0004), so an added optional field needs no DDL at all —
and a version written before it deserialises with an empty node list, which every read treats as
"this version says nothing about any node" rather than "this version touched none". That
distinction is the whole feature: the alternative reading would tell an operator their menu had
never been published.

*`routes.txt` is the edge's, not the cloud's.* The additive-route gate covers `/api/*`
([ADR-0111](adr/0111-a-second-origin-may-address-the-edge.md)); an `/admin` route is documented in
`docs/openapi-admin.json`, which this PR does rather than adding the route to the coverage-debt
list.

*Held version stays where it already is.* The plan wanted published, held and last-author-edit per
node. Published is per node and is here. **Held** is one value for the whole store and is already on
the fleet read that every screen asking this question has loaded — returning it again per node would
be a second copy to keep in step. **Last author edit** is not a cloud read at all in 5b's design: the
screen doing the publishing already holds its own entity's `updated_at`, so `PublishBar` compares
that against this route's `at_ms`. No new query, no 13-way mapping from node to authoring table.

### PR-6 · The data layer, finished

Depends on: PR-3, per screen. Size: 1–2 weeks, incremental (runs alongside PR-4 / PR-5).

**Scope correction, found at implementation.** This section said "every *remaining* screen", which
assumed PR-3 had put some screens on the helper. It had not: `createAdminResource` shipped with a
test file and **no caller**, and 37 of the 41 screens still hand-rolled their own `createSignal`
pair. The six PR-3 counted as migrated had dropped their Refresh button by hand-writing a `load()`
— D5's behaviour without D5's helper. So the work is *all* the screens, and it splits in two:

- **PR-6a — the screens an operator watches.** Media, Reconcile, My sessions, Admins, Activation.
  `failureOf` lands with them (a screen cannot narrow `state()` inline, so without it every caller
  repeats the same re-check to reach the message), and the orphan gate widens from
  `components/kit.tsx` to `lib/` — the gap the helper itself walked through.
- **PR-6b — the store's operational nodes.** Reason codes, Stations, Floor. Read and publish
  control together, because both edits touch the same lines.
- **PR-6c — the rest of the authoring screens.** The catalog set, Inventory, Campaigns, Layout,
  Store groups, Channels, Config, Store settings, People, Fleet, Audit. Same two edits each, plus
  the table work PR-3 deferred: `Toolbar`, the rest of the `RowActions` sweep, `DataTable` compact
  density and card mode (V9, V18), `TechnicalDetails` into the kebab (V14).

Three screens need a judgement rather than a migration, and they are called out so they are not
done by reflex: **Reports**' Refresh is really "run this date range" and wants a name, not a
deletion; **Ota** primes three forms from three reads, so its reads have side effects a plain swap
would drop; **People**'s roster is paged, debounced and sequence-numbered by hand, so the swap has
to preserve an ordering guard the helper provides differently.

1. Every screen onto `createAdminResource`; the last Refresh buttons go with them.
2. Gates: no `t("action.refresh")` on a migrated screen; no `createSignal` for load / error state in
   `screens/`; every export of `components/kit.tsx` **and** `lib/resource.ts` has a caller.

### PR-7 · Releases (scheduled publish across nodes × stores)

Depends on: PR-5. Size: 1–2 weeks.

1. **ADR first** (per `AGENTS.md` §2): a release = `nodes[] × (store | group)`, now or at a
   wall-clock time; the cloud converts the wall-clock time to a per-store instant from that
   store's published `locale.timezone` and `business_date_cutoff` (D8, option O2); the snapshot is
   taken at schedule time; states draft → scheduled → applying → applied | partial.
2. `crates/pos-cloud/src/scheduling.rs`, `http.rs`, migration — `/admin/config-releases` (create,
   list for tenant, cancel, report node × store) (F8, F9, F10, F17). *Delivered on that path rather
   than `/admin/releases`: the OTA artifact upload held the shorter one. It has since moved to
   `/admin/ota/releases`, where ADR-0088 §4 always said it was, but the config path keeps the
   qualifier — among config nodes it is the only release there is, but `/admin` carries both kinds.*
3. Console — `Releases.tsx` (publish centre, by store) and `Calendar.tsx` (by tenant);
   `PublishBar` gains "Add to a release"; the wizard asks group + country and offers "as the
   group" (L1–L4).
4. Tests: activator converts the same wall-clock time to two instants for two timezones;
   partial report; cancel before activation.

### PR-8 · Finish

Depends on: PR-5, PR-7. Size: 1 week.

1. F11 generic preview before publish · F15 CSV import for items (dry-run → apply, as
   Translations does; prices are T2 — the import log carries no clear-text price) · F16
   cross-entity search in the command palette · the rest of V16.
2. Step-budget ceilings 4 / 6 / 3 set in `dashboard/scripts/steps` so gate A4 starts refusing
   (D7).

## 4w.3 Rhythm and what "approved" means

About 5–7 weeks for one person; 3–4 weeks for two (backend starts PR-5 while the front end does
PR-2 / PR-3). Nothing here is a big bang: every merged PR leaves the console better than the one
before it. If only two PRs could be done, they would be PR-1 and PR-2 — fix what is said wrong,
and decide the colour and the button — the two things a user sees first and the two cheapest.

Approval of this section means: start PR-1 and PR-2 (they are independent), in that order on
one branch or in parallel on two; the rest follow in the order above. A change to the order or
the scope is a change to this section first.
