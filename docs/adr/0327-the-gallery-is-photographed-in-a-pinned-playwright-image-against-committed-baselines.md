# ADR-0327 — The gallery is photographed in a pinned Playwright image, against committed baselines

**Status** Accepted 2026-12-25 under the owner's approval of the UI standard proposal v2 (step 2.2)
and the owner's choice of committed baselines · **Owner** @maintainers-architecture · **Date**
2026-12-25 · Implements [ADR-0320](0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)
decision 9 ("a component gallery with visual regression in a pinned container") · Relates to
[ADR-0007](0007-in-house-vs-dependency.md), [ADR-0171](0171-ci-runs-what-a-change-affects.md),
[ADR-0170](0170-repository-layout-code-naming-and-size-rules.md)

## Context

The till's gallery (`/__kit`, built outside production) is photographed by `pnpm kit`: every
specimen on three device classes in two themes, 90 PNGs today. Two screenshots compare only when the
same browser build draws them on the same fonts and libraries, so a baseline taken on one laptop
fails on another and on a hosted runner. Until now the baselines were git-ignored and local. ADR-0320
asks for the check in CI, in a pinned container, which is a new infrastructure dependency
(AGENTS.md §7).

## Options considered

| Topic | Options | Chosen |
|---|---|---|
| Image | A. A runner's own Chromium · B. An image we build · C. **The official `mcr.microsoft.com/playwright` image, pinned by digest** | C. Its browsers match the `@playwright/test` version exactly, it is built by the library's maintainers, and a digest cannot move |
| How CI runs it | A. `container:` on the job · B. **`docker run` from one script, `ui/scripts/kit.mjs`** | B. The gallery imports the till's rules module, which `pnpm rules` compiles with the pinned Rust toolchain that the image does not have; and the same script is what a person runs locally, so CI and a laptop take the same photograph |
| Baselines | A. Git-ignored, local · B. A CI artifact or bucket · C. **Committed under `ui/kit-baselines/`** | C. A baseline change is then a reviewable diff in the pull request that causes it (owner's decision) |

## Decision

1. **The image** is `mcr.microsoft.com/playwright:v<version>-noble`, referenced only by its index
   digest (`@sha256:…`), named once in `ui/scripts/kit.mjs`. `<version>` is the `@playwright/test`
   version `ui/pnpm-lock.yaml` resolves; the script refuses to run when the two differ. **The digest
   is bumped** in the pull request that bumps `@playwright/test`: the tag and digest are read from
   the registry (`/v2/playwright/manifests/v<version>-noble`, header `Docker-Content-Digest`), the
   baselines are regenerated in the new image, and the body says so. Nothing bumps it automatically.
2. **Baselines are committed** in `ui/kit-baselines/`, one PNG per specimen, device class and
   theme. They are written **only inside the pinned image**, by `pnpm kit --update`; a baseline made
   on a host is not committed. The directory is held under **10 MiB** (1.2 MB at 90 files today;
   about 80 kB per new specimen) by the CI job; outgrowing it needs a new ADR (another store, or
   fewer combinations), not a raised limit.
3. **The update rule.** A pull request that adds, changes or removes a file under `ui/kit-baselines/`
   carries a line `kit-baselines: <why>` in its body, checked by the CI job, and says the same in its
   `changes/` file or in the `docs/` text it changes. A baseline that matches no specimen fails the
   check; `--update` deletes it.
4. **The threshold.** A specimen fails when more than **0.1 %** of its pixels
   (`maxDiffPixelRatio: 0.001`) differ by more than a per-pixel colour distance of **0.05**
   (`threshold: 0.05`, against Playwright's default 0.2, so a token's colour change is seen). Two runs
   in the same image matched at zero pixels; the margin absorbs anti-aliasing drift between runner
   CPUs. These figures may tighten in any pull request; loosening them needs a new ADR.
5. **What it blocks.** The `kit-visual` job in `.github/workflows/pr.yml` runs when a change is
   classed `ui` or `shared` (ADR-0171), and on every push to `main`. It fails on a difference over
   the threshold, a missing or orphaned baseline, a baseline change without its body line, or the
   size limit, and keeps the diff images as an artifact. It is meant to be a **required check**;
   adding it to branch protection is the owner's step, since agents never change branch protection.
   It does not gate releases, the edge, the console or the guest page.

## Consequences accepted

- About 1 GB of image (compressed) is pulled per run, and the job compiles the rules module; it takes a few
  minutes, in parallel with the other `ui` jobs.
- A person needs Docker to run `pnpm kit`; without it the script says so and stops.
- An intended visual change costs one `pnpm kit --update` and a reviewed PNG diff in the same PR.
- Only the till's gallery is covered; screens and the console are not photographed by this job.
