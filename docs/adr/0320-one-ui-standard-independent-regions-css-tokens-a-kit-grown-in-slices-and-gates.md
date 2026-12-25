# ADR-0320 — One UI standard: independent regions, CSS tokens, a kit grown in slices, and the gates that hold it

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal (v2, in full)
· **Owner** @maintainers-architecture · **Date** 2026-12-25 · Extends
[`docs/ui-ux.md`](../ui-ux.md) §2 · Relates to
[ADR-0007](0007-in-house-vs-dependency.md), [ADR-0109](0109-counting-the-taps-an-operator-makes.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0170](0170-repository-layout-code-naming-and-size-rules.md),
[ADR-0172](0172-eslint-checks-the-front-ends.md), [ADR-0190](0190-a-screen-is-drawn-from-the-package.md),
[ADR-0203](0203-a-component-reads-its-own-data.md),
[ADR-0208](0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md),
[ADR-0224](0224-self-order-is-a-guest-page-and-a-kiosk.md),
[ADR-0273](0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)

## Context

The back end has an architecture; the three front ends (till `ui/`, console `dashboard/`, guest
`guest/`) have nothing above one token file. The round-3 walk found the defects that follow from
that: a primary action scrolled off-screen, a chooser opening below the fold, a tap whose result is
not visible ("no silent tap" fails on every scenario walked), 113 spellings of a button, 24
arbitrary values and 17 numeric `z-*` utilities, two words for one meaning, a focus ring the same
hue as danger (`--accent` `oklch(0.55 0.16 25)` beside `--danger` `oklch(0.55 0.19 25)`), and JS
restating breakpoints that Tailwind 4 does not emit. "Islands" was proposed as the model; the
reviews tested it per surface.

## Options considered

| Topic | Options | Chosen |
|---|---|---|
| Rendering model | A. Islands (server HTML, partial hydration) · B. **Independent regions** in the existing SPAs | B. No render server exists in `pos_edge` or `pos_cloud`; nothing on a till screen is static; the till needs one shared projection; 10 ms taps leave no room for hydration |
| Token source | A. JSON + generator · B. **CSS, split by consumer** | B. No build step; the guest page serves the same file |
| Kit | A. A shared package built first · B. **Built inside vertical slices, promoted on the third occurrence** | B. `docs/design-principles.md`'s rule of three; value sooner |
| Overlay behaviour | A. In-house focus trap · B. A headless library · C. **Native `<dialog>`, `popover`, `inert` first** | C. The platform is the stronger standard and adds no dependency |

## Decision

1. **Independent regions, not islands, for the till and the console.** A screen is a set of
   regions; each owns its data subscription (ADR-0203), its loading, empty and error states, and its
   failure (a `Region` error boundary). An update repaints only the region whose data changed. The
   guest page is a static shell with framework-free client regions. A server-rendered static menu
   document with client islands is **deferred, with a trigger**: its own ADR is written only if, after
   the client-region work, the first dish is still later than **2.5 s at p75 on a throttled Slow-4G
   profile** (96-dish fixture, recorded under `docs/metrics/`). HTML fragments injected by script are
   never used.
2. **Tokens stay CSS, in three files** under `packages/shared/styles/`: `palette.css` (every colour
   and shadow, light and dark, plain properties), `scale.css` (target sizes, layout sizes, z-layers,
   motion, density sets per device class, text scale), `theme.css` (Tailwind 4 `@theme`, utilities,
   variants). `tokens.css` imports the three, so no import path breaks. Primitive values appear only
   in `palette.css`; screens use semantic utilities.
3. **Groups added:** `--focus` (a hue far from `danger`, not overridable by a fork; the contrast gate
   checks ≥ 3:1 on every surface and a minimum hue distance from `danger`); `warning`/`info` with
   inks; `scrim`; four z-layers only (`sticky`, `bar`, `toast`, `lock`; sheets use the top layer);
   layout sizes (`--size-bill-*` at ADR-0312's 20/24/28 rem, sheet, page, measure, guest column);
   target sizes `control` 40, `control-dense` 32, `keypad-key` 56; `--tracking-code`; text roles;
   `--text-scale` (1, 1.15, 1.3, a device preference). Breakpoints are declared in **`@theme static`**
   so the built CSS carries the variables JS reads; JS never restates a token. The dark palette stays
   written twice, held equal by a parity gate, until the guest floor allows `light-dark()`.
4. **"No hardcoding" means a value in UI code is one of six things:** (1) a token; (2) a setting in
   the register with a default (ADR-0160); (3) a package property (ADR-0190); (4) a value the server
   sent with the data (limits, format, refresh interval); (5) a gate or safety threshold written
   beside its check with its source; (6) a never-blank fallback equal to the server's default, marked
   as such. Anything else is a defect.
5. **The kit is built in vertical slices** (Order, then Pay) in `ui/src/kit/`, one component per PR
   with its gallery page, adopted by a screen in the same or the next PR. A component moves to
   `packages/ui-kit/` in the PR where its **third occurrence** adopts it, counted by occurrences of
   the same knowledge. Kit components are pure, take no strings (labels are required props), accept
   `class` for placement only, expose state as `data-*` attributes and render `data-step`/
   `data-outcome` from optional props. The `ui` and `dashboard` lockfiles pin the same `solid-js`.
6. **Overlays are native first.** Sheet and dialog are `<dialog>` with `showModal()`; row menus use
   `popover` where the WebView floor has it, else a small `<dialog>`; the idle lock uses `inert` and
   covers an open dialog. The till uses nothing else. **A third-party headless library (for example
   for a console combobox) needs its own dependency ADR** (AGENTS.md §7, ADR-0007); this record does
   not decide one.
7. **The visibility invariant**, in the replay suite on every device class, at 3 and at 30 bill lines,
   and once with the soft keyboard open: (a) before each declared step, the element carrying its
   `data-step` is fully in the viewport and not inert; (b) after it, the declared `data-outcome`, or
   the element marked `data-changed`, intersects the viewport; (c) any open modal dialog is fully in
   the viewport. Rule (b) is the definition of "no silent tap". The marks already exist and are
   gated by `step-tasks.mjs` (ADR-0109). Known failures land as expected-fail and are removed as fixed.
8. **One word per meaning.** A terms register (`packages/shared/i18n/terms.json`: concept, word per
   language, forbidden variants, verb → state pairs) and a spelling-style rule by pattern (the new
   tone-mark style: *hóa, thủy, khỏe*) are enforced by `cargo xtask i18n` over `ui`, `dashboard` and
   `guest`, and HQ wording overrides (ADR-0273) are checked against the register when saved. The
   first entries, in Vietnamese: **«Hết món»** for a dish that has run out (not «Hết hàng»);
   **«Gửi bếp» → «Đã gửi bếp»** (not «Đã báo bếp»); **«hóa đơn»** (not «hoá đơn»); **«Khác»** for the
   till's nav overflow (not «Menu», which clashes with «Thực đơn», and not «Thêm», which means *add*).
9. **Gates.** The visibility invariant (decision 7); **token-only values** (no arbitrary values, hex,
   numeric `z-*` or inline `style` outside an allowlist) and **positioning only in the kit**
   (`fixed`, `sticky`, `absolute`, `overflow-*`, `h-dvh`… under `ui/src/kit` and `packages/ui-kit`),
   both baselined at today's counts and lowered per screen as it migrates; kit adoption in
   `screens/`; dark parity; the extended contrast gate; a component gallery with visual regression in
   a pinned container; **bundle and payload budgets** (till entry, console entry, guest files, guest
   menu answer) that only ratchet down; and the tap gate (ADR-0208) with a stricter rule for this
   work: **no act ends above 9 ms p50 in CI, and none regresses by more than 1 ms**.

## Consequences accepted

- Every new token, component or variant needs its line in `docs/ui-ux.md` and a gallery entry in the
  same PR; the specification sections follow the code that implements them.
- Baselined lints carry today's debt in numbers that may only fall. A kit component that cannot meet
  the 9 ms rule on the Order slice ships thinner (classes plus helpers) rather than the rule moving.
- Two mechanisms for one dark palette until the guest floor reaches iOS Safari 17.5.
- The guest page keeps two possible futures; the 2.5 s figure is unmeasured until step 5.1 records it.
- No per-tenant runtime theming, design-tool pipeline, animation system, virtualisation in the till,
  or density or orientation settings. The till's frame, sheets and device-class behaviour are
  ADR-0321's; the money symbol is ADR-0322's.
