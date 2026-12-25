# ADR-0312 — The order screen's menu is arranged in the catalog and drawn per device class from the package

**Status** Accepted 2026-12-25 under the owner's decision 9 ("A, và cho cấu hình hết": fast ordering
for real menus, all of it configurable, nothing hard-coded); decision 2 amended by [ADR-0321](0321-the-tills-frame-is-bounded-and-what-the-operator-sees-follows-the-device-class.md) · **Owner** @maintainers-architecture ·
**Date** 2026-12-25 · Extends [ADR-0066](0066-cloud-catalog.md) (the `layout` node),
[ADR-0288](0288-a-display-category-may-have-a-parent.md),
[ADR-0190](0190-a-screen-is-drawn-from-the-package.md) and
[ADR-0201](0201-the-till-runs-on-every-device-class.md) · Relates to
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0189](0189-a-store-runs-a-package-version-hq-pins.md),
[ADR-0208](0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md),
[ADR-0304](0304-the-staff-phone-app-is-pos-desktops-mobile-build-over-the-same-till.md)

## Context

A real menu has 80–120 dishes. The order screen already shows one display category at a time,
picked from a row of tabs, when the console has arranged a layout (`ui/src/screens/Order.tsx`, F15).
What it draws around that was fixed in the till's code: on a terminal the menu is a single column
20rem wide beside a bill that takes the rest of the screen; on a phone the bill sits above the menu,
so every added dish pushes the menu down and the waiter scrolls past the bill to add the next one
(round-2 walk, scenarios 3, 3t and 3p; decision B of the staff-phone walk). The owner decided that
the screen becomes fast for real menus and that every choice involved is configuration:

- which categories exist, their order, which items each holds and in what order;
- the tile size and the number of columns, per device class;
- whether the bill is a column beside the menu or a bar at its foot, per device class;
- the category the screen opens on, and an optional row of favourites;

each at the override levels the repository already has. What the repository already has:

- **The catalog's presentation tier** (ADR-0066 entities 11 and 12, ADR-0288): display categories,
  nested up to four levels, and per-channel layout buttons with a `sort`, edited on the console's
  sales-screen tab (`dashboard/src/screens/Layout.tsx`) and compiled into the `layout` node with the
  store's menu. A category's order is derived, not authored: siblings come in the order of the
  smallest button `sort` beneath them.
- **The screen designer** (ADR-0190, ADR-0201, ADR-0209): a package's screens are trees of catalogued
  components with literal properties, with a variant per device class, edited and previewed in the
  console. The order screen is already drawn from it (`order_layout`, `order_column`, `order_menu`,
  `menu_buttons`), but none of those components takes a property.
- **The settings register** (ADR-0160): typed values at tenant, brand, store-group or store scope.
  Which package version a store runs is itself a set of settings (`package.*`, ADR-0189).

There is no per-country scope. A value that differs by country is set on a store group holding that
country's stores; nothing in this decision differs by country.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. A settings node for every presentation choice (`order_screen.terminal_columns`, `…phone_bill`, …) | One place, every scope | Duplicates the screen designer, which already varies a screen per device class; a list of settings per device class grows with every class |
| B. A new "order screen designer" in the console | Tailored editing | A second designer for one screen; two places a screen's look is decided |
| C. **What the menu holds in the catalog's layout; how it is drawn as properties of the order screen's components in the package; the two choices that name catalog data (opening category, favourites) as settings** | Each choice lives where its kind already lives; per device class for free; per store through the package and settings scopes; additive everywhere | Three places to look, each already documented; a store that wants only a different column count runs its own package version |
| D. Favourites as a flag on each item | Simple to tick | No order among favourites; a flag per item per channel; not reusable as a tab |

Option **C**.

## Decision

1. **What the menu holds stays in the catalog's layout.** Categories, which items each holds, and
   their order are the display categories and layout buttons of ADR-0066 and ADR-0288, unchanged.
   **A display category gains an authored order**: `sort`, a whole number, `0` by default. Siblings
   compile in ascending `sort`, then by the order they compile in today (the smallest button `sort`
   beneath them, then id), so a tenant that sets no `sort` compiles exactly the plan it compiles
   today. Storage is one additive column (`catalog_display_categories.sort integer NOT NULL DEFAULT
   0`); the admin API takes `sort` on create and update (absent keeps the stored value) and returns
   it. The console's sales-screen tab reorders a level's categories by dragging, as it reorders
   buttons. The compiled plan's list order is the order; `pos-proto` does not change. A store sees
   only what its published menu sells: the till already hides a button whose item is not on the
   store's menu and a category with nothing left to sell.

2. **How it is drawn is the package's, per device class.** The order screen's catalogued components
   take properties, edited in the screen designer and varied per device class by the screen's
   variants (ADR-0201). A store runs the package version its `package.*` settings name, at any
   scope (ADR-0189):

   | Component | Property | Kind | Values |
   |---|---|---|---|
   | `order_layout` | `bill` | token | `side`: the bill is a column beside the menu where the screen is wide enough (the terminal breakpoint) and above it otherwise; `bar`: a bar at the screen's foot, saying what is on the bill, opens the bill as a sheet over the menu |
   | `order_layout` | `bill_width` | token | `narrow`, `medium`, `wide`: the bill column's width beside the menu (20, 24 or 28 rem); the menu takes the rest |
   | `menu_buttons` | `columns` | int | `1` to `6`: columns of the menu's grid |
   | `menu_buttons` | `tile_size` | token | `compact`, `regular`, `large`: a tile's height and text size |
   | `menu_buttons` | `favourites` | bool | whether the favourites row (decision 3) is drawn |

   **An absent property is what the till drew before** for the variant's device class: the bill
   beside the menu on a terminal (`1fr` bill, `20rem` menu) and above it on a phone, a bar on a
   tablet; one column on a terminal, three on a tablet, two on a phone; regular tiles; the
   favourites row drawn when the store names one. So a published package that predates the
   properties draws as it does today.

3. **The opening category and the favourites row name catalog data, so they are settings.** A new
   node, `menu_screen`, with two settings at tenant, brand, store-group and store scope:
   `default_category_id`, the top-level display category the screen opens on, and
   `favourites_category_id`, a display category whose buttons are drawn as a row above the tabs on
   every tab and which is then not offered as a tab itself. Both default to none: the first tab, and
   no favourites row, which is today. An id that names no category in the store's plan, or one with
   nothing left to sell, reads as none. Their value is a new setting shape, **a display category**
   (`SETTING_KIND_DISPLAY_CATEGORY`: a ULID string or `null`), so the console's Settings screen edits
   both with a picker of the tenant's display categories and no code for either. The edge reads the
   node and hands both to the till on its layout read (`GET /api/layout`), additively.

4. **The default package changes the default look.** The default package (what a store with no pin
   runs, ADR-0189) gives the order screen a variant per device class: on a **terminal**, the bill
   beside the menu at `medium` width and three columns; on a **tablet**, the bill as a bar and three
   columns; on a **phone**, the bill as a bar and two columns. The phone's bar is decision B of the
   staff-phone walk, taken by the owner. The category tabs stay at the top of the menu while it
   scrolls.

5. **Speed.** Only the picked category's buttons are drawn (F15). Columns are one inline style on the
   grid, and the properties are read once per mounted tree. The order screen stays inside the
   10 ms tap budget (ADR-0208); the pull requests implementing this measure it with
   `ui/perf/gate.mjs` before and after.

6. **Compatibility.** Additive only: `docs/snapshots/components.txt` gains properties and tokens,
   `docs/snapshots/settings.txt` gains two entries, the admin catalog API and the edge's layout read
   gain optional fields. No event, no permission and no `PROTOCOL_VERSION` changes. A till older than
   a property ignores it; an edge older than the node sends neither id, and the till opens on the
   first tab with no favourites row.

## Consequences accepted

- A layout change (categories, order, favourites' contents) is a menu publish; a presentation change
  (columns, tiles, bill) is a package version pinned at a scope; the opening category and the
  favourites category are settings. The console documents each where it is edited.
- A store that wants, say, two columns on a terminal where its chain uses three runs a package
  version of its own. The console writes a package pin at tenant scope only today (ADR-0189); a
  narrower pin is written through the settings API until the console offers it.
- The phone's bill moves one tap away (the bar), in exchange for a menu that never moves while
  dishes are added. Phone replays that read the bill open it first.
- There is no per-country scope; a chain that wants a different look per country uses store groups.
