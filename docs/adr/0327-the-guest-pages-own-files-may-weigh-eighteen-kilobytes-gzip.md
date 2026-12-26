# ADR-0327 — The guest page's own files may weigh 18 kB gzip, and the ceiling only falls from there

**Status** Accepted 2026-12-25 under the owner's decision of 2026-12-25 (raise the guest page's
own-files ceiling rather than cut the shared formatter or step 5.3) · **Owner**
@maintainers-architecture · **Date** 2026-12-25 · Amends
[ADR-0324](0324-the-guest-page-is-independent-regions-on-a-static-shell.md) decision 2 (the number
only) · Relates to
[ADR-0322](0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)

## Context

- ADR-0324 decision 2 holds the guest page's own files (its HTML, scripts and styles, each
  compressed as a browser fetches it) to **15 kB gzip**. `the_page_stays_within_fifteen_kilobytes_gzip`
  in `crates/pos-cloud/src/qr_http/page.rs` gates it at 15 × 1024 = 15,360 B.
- Measured by that test's own compressor, the files are **14,961 B** on `main` at `91eac5c`, and
  **15,051 B** once step 5.2 (#1851) lands: 309 B under the ceiling.
- ADR-0324 decision 4 requires the page to draw money with the integer formatter and test vectors
  the till shares, `packages/shared/format/money.js` (ADR-0322 decision 4). Served as it is, with no
  build step, that file is **2,316 B gzip** on its own. The page's own `price()` and
  `exponentOf()` that it replaces weigh roughly 0.5 kB gzip inside `guest/ui.js`, so the net cost is
  about 1.8 kB. The formatter cannot fit.
- Step 5.3 of the UI standard (the cart as a sheet opened from the bar, an `aria-live` count and a
  highlight on add, sticky category chips, a search) adds an estimated 1.5 kB gzip on top. It
  cannot fit either.
- About 3.5 kB of the page's raw bytes are comments, served because there is no build step.
  Stripping them would need a build step, which ADR-0324 decision 1 rules out, or would leave the
  code, the shared formatter's included, without the comments that explain it.
- The 5.1 baseline (#1846) measured the first dish at **2,844 ms p75** behind gzip on Slow 4G with
  96 dishes, above ADR-0324 decision 7's trigger of 2.5 s. Most of it is four request waves of
  latency, not bytes; at Slow 4G's 180,000 B/s, 3 kB more costs about 17 ms of transfer.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep 15 kB; the page keeps its own `price()` | Breaks ADR-0324 decision 4 and ADR-0322 decision 4: a fourth formatter the shared vectors do not test |
| B | Keep 15 kB; strip comments from the served files | A build step (against ADR-0324 decision 1), or code with its explanations removed |
| C | Keep 15 kB; drop or split step 5.3 | The cart, count and category work the proposal was approved for does not ship |
| D | **Raise the ceiling to 18 kB gzip, once, and let it only fall** | About 3 kB more to a first scan |

**D.**

## Decision

1. **The ceiling is 18 × 1024 = 18,432 B gzip** for the guest page's own files, measured as
   ADR-0324 decision 2 measures them: each file compressed on its own, summed. The shared formatter
   counts as one of the page's own files once the page serves it. Everything else in ADR-0324
   decision 2 stands: the separate budgets for one language's strings and for the menu answer, and
   the move to a framework only through a new record, past a third stateful flow or 1,200 lines.
2. **It only falls.** A later change may lower the number, never raise it, as for the repository's
   other size ceilings. A change that would cross it makes room in the page first, or comes with
   its own record.
3. **Step 5.3's effect is measured, not assumed.** The 5.1 first-dish measurement is run again
   after step 5.3 lands, with the same script, fixture and profile, and recorded under
   `docs/metrics/` as step 5.8 of the proposal asks. ADR-0324 decision 7's trigger is read from that
   figure.

## Consequences accepted

- A first scan may download up to about 3 kB more gzip, about 17 ms at Slow 4G's rate, before
  any saving step 5.4's parallel reads bring.
- The gate in `page.rs` and the paragraphs that quote 15 kB (`docs/pos-spec.md`, `docs/ui-ux.md`)
  change in a separate pull request after this record merges. No route, wire field, event,
  permission, setting or protocol version changes.
- The room is spent on the shared formatter and step 5.3. The next guest feature that needs bytes
  finds the ceiling close again, and pays for itself.
