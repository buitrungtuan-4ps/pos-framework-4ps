---
kind: added
---
- **The till's component gallery is checked on every pull request that touches the UI.** The new
  `kit-visual` job photographs each specimen on three device classes in both themes, inside the
  pinned Playwright image, and compares the photos with baselines committed in `ui/kit-baselines/`.
  `pnpm kit` runs the same check locally (it needs Docker), and `pnpm kit --update` rewrites the
  baselines. A pull request that changes a baseline must have a `kit-baselines: <why>` line in its
  body (ADR-0329).
