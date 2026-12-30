# ADR-0383 — axe-core checks every screen in the browser suites

**Status** Accepted 2026-12-30 (design review, delegated by the owner) · **Owner**
@maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0320](0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)

## Context

- The till, the console and the guest page aim at WCAG 2.2 AA. Tokens' contrast, focus rings, 48 px
  targets and a few names are held by tests of our own. Nothing looks at a whole screen as drawn.
- Faults of that kind were found by hand this month and fixed: a button whose spoken name left out the
  words on it, and a scroll area a keyboard could not reach. Nothing stops the first from coming back.
- `axe-core` runs published WCAG rules on the page in the browser. It is a new third-party development
  dependency, so it needs a record first.

## What was measured

axe-core 4.14.1, in a scratch install outside the repository, on the 4-core development machine while
other work ran:

- **The till:** 60 views (15 screens, terminal and phone, light and dark), **no fault reported**. One check takes
  40 ms (28 to 75), and loading the script into a page 20 ms. The whole walk took 35 s, nearly all of it
  reaching the screens.
- **Planted faults, on a test page:** a button with no name, a name that leaves out the visible words, text
  of low contrast, a field with no label, a broken ARIA value and targets under 24 px were each named. **Missed:**
  a scroll area with nothing focusable in it, and a `div` that acts on a click.
- **Size:** one package with no dependencies, 3.4 MB installed, 0.65 MB loaded into the page under test.
- **Not measured:** the console, the guest page, and a CI runner.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Tests of our own, a rule at a time | Each fault is found by a person first; computing names and contrast as drawn is a library's work |
| B | **`axe-core`, called from the suites we have** | A dependency to update, whose new rules can fail an update |
| C | `@axe-core/playwright` | The same rules behind a wrapper: a second package for a call of one line |
| D | An audit by hand now and then | Says nothing about the change in between |

## Decision

1. **`axe-core` becomes a development dependency of `ui/` and `dashboard/`**, at an exact version. It is never
   imported by `src/` and reaches no store. The version changes only in a pull request made for that, by the UI
   maintainers, when a browser used in the suites is updated or at least once a quarter. A rule a new version adds
   is fixed or switched off by name in that pull request.
2. **Rules:** those tagged WCAG 2.0, 2.1 and 2.2, A and AA (`wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`,
   `wcag22aa`), 68 today. No best-practice rule: those are advice, and would fail changes on taste.
   A rule that is off by default and that a planted fault of decision 4 needs is switched on here by name.
3. **Where:** one walk per front end opens each screen once. Every rule runs on one form and one theme; on the
   other theme only the contrast rule runs, since only colour differs. Not after every step of every replay. The
   till first, then the guest page, then the console.
4. **Any fault fails the suite. There is no baseline.** The till starts at none; a fault the first console or
   guest run finds is fixed before its check is turned on. A rule that is wrong here is switched off by name,
   with its reason beside it. A fixture page holds one of each fault the measurement planted, and a test fails
   unless axe names each of the six it caught.
5. **It replaces nothing.** The tests of our own for 48 px targets, focus and contrast stay, as they are stricter
   or see what axe does not. A scroll area a keyboard cannot reach, and an element that acts on a click without
   being a button, are held by tests of our own, since axe did not name them.

## Consequences accepted

- **CI:** the till's walk adds about 35 s of browser time, spread over three shards: about 12 s each,
  perhaps twice that on a CI runner. The console's and the guest page's are measured, and written here, in the
  pull request that adds them. Above one minute a shard, the walk drops a theme before it drops a screen.
- **Licence:** MPL-2.0, which our policy warns about. It is used unchanged, for tests only, and not distributed. This record
  holds the licence, since `deny.toml` covers Rust crates only.
- **What it does not show:** that a screen can be used with a screen reader or a keyboard. A person still checks that.
- **Without it:** a missing name, a missing label or unreadable text ships until a person finds it, and each fix
  holds only where someone wrote a test for it.
- **Multi-country:** names are checked in the language the walk runs in. **Performance:** none in a store.
- **Rollback:** remove the walk and the dependency. Nothing else depends on them.

## Written as it was built

- **2026-12-30, the till.** `label-content-name-mismatch`, the rule for a name that leaves out the visible
  words, runs by default in 4.14.1 when its tag is asked for. axe-core calls it experimental, so it is also
  switched on by name.
- **2026-12-30, the till.** No fault on its 17 screens and three open sheets, nor on the kiosk's three. On the
  development machine the till's walk takes 5 to 11 s, the kiosk's 2 to 4 s and the fixture page under 1 s:
  less than the 35 s above, since both themes are read on one visit. Not measured on a CI runner.
- **2026-12-30, the guest page.** No fault in its six states (the menu, a dish's choices, the order, a refused
  order, the order sent, no table code), on a phone. The walk takes 2 s on the development machine.
- **2026-12-30, the console.** Two faults on its 45 screens and its sign-in page, fixed before the check was
  turned on: a picker's button was named by its label and not by the choice drawn on it, and **Review & apply**
  was too faint in the dark theme. The walk takes 38 s on the development machine, in the one `console-replay`
  job. Not measured on a CI runner; if it passes a minute there, it drops the dark theme.
