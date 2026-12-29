# ADR-0370 — A country says how a date is written

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Adds a value to the country
pack and to the published `locale` node (`pos-proto`) · Relates to
[ADR-0105](0105-a-country-pack-is-values.md),
[ADR-0136](0136-a-store-publishes-how-it-writes-numbers.md),
[ADR-0322](0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)

## Context

Every date on paper is written `2026-12-28 19:05`, in every country. A guest in Vietnam expects `28/12/2026`.
The country pack says how money is written and says nothing about dates. The console asks the browser, whose
answer depends on the reader's language and, for Thai, uses the Buddhist year: a page could show 2569 beside a
field that takes 2026.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Only fix the calendar the browsers use | Paper stays as it is |
| B | A pattern string in the pack, such as `dd/MM/yyyy` | A small language to parse in Rust and in JavaScript, and easy to write wrong |
| C | **Two values in the pack: order and separator** | Cannot write a month's name or another calendar |

**C.** It is what `number_format` is for money, and it is checked as easily.

## Decision

1. **The pack gains `date_format`**: `date_order` (`DATE_ORDER_YMD`, `DATE_ORDER_DMY`, `DATE_ORDER_MDY`) and a
   `separator`, one of `/`, `-` and `.`; any other is refused. Days and months have two digits and years four, in
   the Gregorian calendar. The time stays `HH:MM`, 24 hours.
2. **It is published on `locale` beside `number_format`** and may be set there per store in the same way. Absent,
   or a value a release does not know, reads as today's `YYYY-MM-DD`.
3. **What a store shows uses it**: paper, the till and the guest page. One shared formatter in
   `packages/shared/format/` and one in Rust are held together by shared test vectors, as money is.
   Paper uses it now, through the Rust formatter. The one in `packages/shared/format/` is built when a till or
   guest screen first shows a date, and is then held to the same vectors.
4. **The console follows its reader's language, not a store**, and always the Gregorian calendar, in what it
   shows and in what it takes.
5. **Nothing stored changes.** Events, the API, exports and file names keep ISO 8601 and the Gregorian year. A
   typed date is sent in that form whatever was shown.
6. **Values proposed**: Vietnam and India `DMY` with `/`, Japan `YMD` with `/`, the template today's form.
   A pack's value is marked unconfirmed until the country's accountant has answered. Until then a tax invoice
   keeps today's form, and other paper uses the value.

## Configuration

`locale.date_format`, from the country pack.

## Consequences accepted

- Receipts change their look where a pack sets the value. Whether each form is right on a tax invoice is **to
  be confirmed by the accountant for each country**.
- A reprint after a pack changes shows the new form on an old receipt.
- Another calendar, Japanese era years and month names are not covered. Each needs a later record.
- The day a till was paired, the one date it shows, stays in the reader's language until then.
