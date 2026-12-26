# ADR-0334 — The kit's promoted components live in `packages/ui-kit`, which the package renderer may import

**Status** Accepted 2026-12-26 under the owner's delegated review of 2026-12-26 · **Owner** @maintainers-architecture · **Date**
2026-12-26 · Extends [ADR-0209](0209-the-console-previews-a-screen-with-the-tills-renderer.md)
decisions 1 and 2 · Carries out [ADR-0320](0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)
decision 5 · Relates to [ADR-0170](0170-repository-layout-code-naming-and-size-rules.md)

## Context

- ADR-0320 decision 5 grows the kit in `ui/src/kit/` and moves a component to `packages/ui-kit/` in
  the pull request where its **third occurrence** adopts it. Migration step 2.9 names that
  occurrence for `Button`: the package renderer's `action_button` (`packages/package-renderer/src/base.tsx`)
  writes its own primary, secondary and danger button, a second spelling of what the kit's `Button`
  writes. The till's screens, the till's package screens and the console's preview would then draw
  one button.
- ADR-0209 decision 1 lets the renderer import `solid-js` and `packages/shared`, **nothing else**,
  and decision 2 has the cloud image and the `dashboard` CI job copy only `dashboard/`,
  `packages/shared/` and `packages/package-renderer/`. So `base.tsx` cannot reach `ui/src/kit`, and
  no rule yet lets it reach `packages/ui-kit`.
- `packages/shared` imports no package (ADR-0170 decision 1), so a Solid component cannot live there.

## Options considered

1. **Copy the kit `Button`'s classes into `base.tsx`.** Two spellings of one button again, which is
   what the kit exists to end; nothing would keep them equal.
2. **Put `Button` in `packages/package-renderer/`.** The till's screens would import a package
   renderer to draw a button, and the renderer's directory would stop having one job.
3. **`packages/ui-kit/`** (chosen), the directory ADR-0320 decision 5 already names.

## Decision

1. **`packages/ui-kit/` holds a kit component once a user outside `ui/` adopts it** (the renderer
   or the console; uses inside `ui/` share `ui/src/kit` and never need the package, however many),
   under the kit's rules (pure, no words, `class` for placement only, state as `data-*`, `data-step`
   and `data-outcome` from props). It imports `solid-js` and `packages/shared`, nothing else, resolved from the front
   end that builds it, as the renderer is: no `package.json` dependencies, no `node_modules`, no
   third-party package. A promoted component lives once: its `ui/src/kit` file goes in the same pull
   request and `xtask mirrored-files` holds it there. A file the component imports moves with it:
   `press.ts` goes with `Button`, and `MenuTile` and `ReasonList` (and any kit component that later
   paints a press) import it from the package.
2. **The renderer may import `packages/ui-kit`** as well as `solid-js` and `packages/shared`. The kit
   never imports the renderer.
3. **Both front ends build it alone.** `deploy/Dockerfile` and the `dashboard` job's isolated build
   copy `packages/ui-kit/` beside the other two; `xtask impact`, `affected` and `code-stats` treat it
   as they treat `packages/package-renderer/`; each front end's Tailwind `@source` and the till's
   `css-vars` scan it. The kit gallery stays in `ui/` and photographs a promoted component from its
   new place.
4. **`Button` moves first**, with `action_button` drawn by it. `Button` gains one optional
   `data-action-id` prop, written as `data-step` and `data-outcome` already are, which `base.tsx`
   passes; `ui/unit`'s package tests and `shape.tsx` keep finding the button by it. No wrapper
   element and no spread of arbitrary attributes. The preview-shape fixture is rewritten by its
   generator in that pull request, since the button's DOM changes on purpose. `Sheet` and
   `Money` move when a user outside `ui/` adopts each: `base.tsx` draws neither today.
5. **The code pull request also changes**: `ui/` and `dashboard/` `vite.config.ts` and
   `vitest.config.ts` (resolve and dedupe `solid-js` for `packages/ui-kit` as for the renderer); a
   `CODEOWNERS` line `/packages/ui-kit/ @maintainers-architecture`; the console's bundle budget
   (`dashboard/scripts/bundle-budget.mjs`), lowered or held, raised only under its own rule; the tap
   perf gate at 2× and the full till replay (ADR-0209 decision 6); and `docs/ui-ux.md`,
   `docs/repository-map.md` and the renderer's README.
6. **`action_button` keeps two behaviours it has today.** An unknown `variant` from a package still
   draws as `secondary`: `base.tsx` maps it before passing `kind`, whose type stays the kit's three.
   And a long label **wraps, never truncates**: `Button` gains an optional `wrap` prop (off by
   default, so the till's own buttons keep one line and their height), which `base.tsx` sets. The
   button grows from its minimum height and no word is cut: a package's words come from any country
   in any language, and a cut label can hide what an act does. The code pull request tests it with
   the longest label of any language in the catalogues, at the narrowest device class.

## Consequences accepted

- A third directory under `packages/`, with its own README, and a change to `pr.yml`, which takes
  the owner's review.
- A package screen's action buttons take the kit `Button`'s look and press on the till and in the
  console's preview: padding goes from `px-4` to `px-3`, a secondary button's label is no longer
  bold (`font-semibold` stays on primary and danger), and the press is painted from `data-pressed`.
- Wrapping costs one class and no measurable bytes, but a package screen's row of buttons may differ
  in height by language; truncation would keep the row even and lose the words.
- ADR-0209's import and copy lists grow by one directory; its other decisions stand.
