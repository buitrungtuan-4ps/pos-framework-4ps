# `packages/ui-kit` — the kit components a user outside `ui/` draws

**Owner** @maintainers-architecture · [ADR-0334](../../docs/adr/0334-the-kits-promoted-components-live-in-packages-ui-kit-which-the-package-renderer-may-import.md)

The kit grows in `ui/src/kit/` (ADR-0320 decision 5). A component moves here, once, in the pull
request where a user outside `ui/` adopts it: the package renderer (`packages/package-renderer/`),
which the till and the console's preview share, or the console. Uses inside `ui/` never need it.

| File | What it is |
|---|---|
| `src/Button.tsx` | The till's button: three kinds, two heights, the press, `busy`; `wrap` for a label the till does not write, and `data-action-id` for a package's act. The renderer's `action_button` draws with it |
| `src/press.ts` | `createPress`: the pressed state from `data-pressed`, which every kit component that paints a press imports from here |

## Rules

- **The kit's rules** (`docs/ui-ux.md` §2): pure, no words of its own, `class` for placement only,
  state as `data-*`, `data-step` and `data-outcome` from props.
- **It imports `solid-js` and `packages/shared`, nothing else**, resolved from the front end that
  builds it (`resolve.dedupe` in each front end's Vite and Vitest configs, the `paths` entry in its
  `tsconfig.json`): no `package.json`, no `node_modules`, no third-party package. It never imports the
  renderer.
- **No copies.** `cargo xtask mirrored-files` fails if a file here goes missing or its old copy
  reappears in `ui/src/kit/`.
- **Both front ends build it alone**: the cloud image (`deploy/Dockerfile`) and the `dashboard` CI
  job's isolated build copy it beside `packages/shared/` and `packages/package-renderer/`; each
  front end's Tailwind `@source` and the till's `css-vars` scan it; `xtask impact`, `affected` and
  `code-stats` treat it as they treat the renderer.

## How to test

From `ui/`: `pnpm test` (`unit/kit-button.test.ts`, and the renderer's `unit/package-*.test.ts`),
and `pnpm kit`, which photographs each component from here in the gallery (`Button/*`,
`PackageButton/longest-labels`). From `dashboard/`: `pnpm test` (`tests/preview-matches.test.ts`).
