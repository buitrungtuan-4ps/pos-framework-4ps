# ADR-0332 — The guest page's own files may weigh 18.5 kB gzip, once, for hydration, and the console says which tables still hold old codes

**Status** Accepted 2026-12-26 under the owner's decisions of 2026-12-26 (raise the ceiling once by
512 B for ADR-0330's hydration; have the console prompt a reprint) · **Owner**
@maintainers-architecture · **Date** 2026-12-26 · Supersedes the number in
[ADR-0327](0327-the-guest-pages-own-files-may-weigh-eighteen-kilobytes-gzip.md) decision 1 · Relates to
[ADR-0324](0324-the-guest-page-is-independent-regions-on-a-static-shell.md),
[ADR-0330](0330-the-guest-menu-is-drawn-by-the-cloud-at-a-store-address-that-carries-no-table-token.md),
[ADR-0253](0253-the-console-prints-each-tables-qr.md)

## Context

- ADR-0327 holds the guest page's own files (shell, styles and scripts, `money.js` included, each
  compressed on its own and summed) to **18,432 B gzip**. The ceiling only falls. A change that
  would cross it makes room first, or comes with its own record.
- ADR-0330 decision 6 has the page adopt the menu the cloud drew, without redrawing it. On #1879
  the page's own files are **18,338 B**. With the hydration (branch `ui/guest-ssr-hydrate`) they
  are **18,515 B** by `page.rs`'s test: **83 B over**.
- Room already made in that change:
  - The category chips are anchors, so their click handlers and `scrollIntoView` are gone.
  - `newReference()` no longer has a `Math.random` fallback. Every browser that runs modules has
    `crypto.getRandomValues`.
  - The new comments are trimmed to one line.
  What is left is code and comments that a feature or an explanation needs. ADR-0327 rejected
  stripping comments (its option B) and cutting features (option C).
- ADR-0330 accepted that codes already printed (`/qr/#t=<token>`) get no faster. The owner wants
  the console to prompt a reprint. Nothing today tells the console which tables still hold an old
  code. The cloud cannot tell from the page request, because `/qr/` names no store, but the
  page's own menu read carries the table's token.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep 18,432 B and cut a feature (the currency-decimals fallback, the list wording) | Takes behaviour from guests to pay for a speed-up |
| B | Keep 18,432 B and shorten existing comments | ADR-0327 option B, rejected: code loses its explanations |
| C | Keep 18,432 B and ship hydration later | ADR-0330's target is not reached, and the drawn menu would be redrawn (a double render) |
| D | **Raise once to 18,944 B (+512 B), then only fall** | About 0.5 kB more on a first scan, about 3 ms at Slow 4G's rate |

For the old codes:

| | Option | Against it |
|---|---|---|
| E | A prompt on every store's QR sheet, always | It tells a store that has already reprinted to print again |
| F | **The page at `/qr/` says so on its menu read, and the cloud keeps, per table, when it last did** | One bounded in-memory map, per replica |
| G | The same, kept in PostgreSQL | A table and a migration for an advisory prompt |

**D and F.**

## Decision

1. **The ceiling is 18,944 B gzip** (18.5 × 1024), counted as before. The 512 B are for ADR-0330's
   hydration and the old-address header below. They leave about 400 B for step 5's remaining
   work. From here the ceiling **only falls**, as ADR-0327 decision 2 says. The next raise needs a
   record of its own. Everything else in ADR-0327 and ADR-0324 decision 2 stands.
2. **The gate moves in the hydration pull request.** `OWN_FILES_GZIP_MAX` in `page.rs` becomes
   `18_944`, in the same pull request that spends the bytes, and `docs/pos-spec.md` quotes the new
   figure.
3. **Old codes are reported by the page.** At `/qr/`, and only there, the page sends
   `pos-guest-address: table` on its menu reads. The cloud then records, for the token's table, the
   time it last saw that header. The record is a bounded in-memory map in each replica: at most
   `qr_menu_cache_entries × 16` tables, oldest evicted, lost on restart. It holds a table id and a
   time, no person. The cloud runs one replica (ADR-0003). With several replicas the prompt is
   advisory and may lag, which is accepted.
4. **The console prompts per table.** `GET /admin/floor/qr` gains, additively, `guest_path` on the
   store (ADR-0330 decision 1) and an optional `old_address_seen_time` on each entry where that
   table's code was opened at `/qr/` in the last 14 days. The QR sheet prints the store address.
   Where any table has `old_address_seen_time`, the sheet shows a notice through translation keys
   in `en`, `vi` and `ja` ("These tables still have an old code. Print them again so guests open
   the menu faster"), listing those tables. `docs/openapi-admin.json` is regenerated.

## Consequences accepted

- A first scan may download up to 512 B more gzip. The page's first dish still comes in two waves
  on new codes.
- One header name joins `docs/naming-and-api.md`. It is not a credential and is never logged with
  the token.
- The prompt can miss a table opened only while another replica served it, or before a restart.
  Its job is to nudge a reprint, not to audit.
- No `pos-proto`, event, permission, setting or protocol-version change, and no dependency.
