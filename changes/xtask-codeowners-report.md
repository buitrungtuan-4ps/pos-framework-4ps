---
kind: added
---
- **`cargo xtask codeowners` reports review ownership.** It checks that `CODEOWNERS` names an owner
  for every path `AGENTS.md` §6 says needs an owner's review, and `just preflight` runs it. With
  `--github <owner/repo>` it also prints the default branch's protection through one read-only
  `gh api` call. It never edits branch protection (ADR-0284).
