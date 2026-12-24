---
kind: changed
---
- **The first super-admin enrols in the browser.** `bootstrap.sh` now prints, beside the one-time
  setup token, the address to use it at (`https://<DOMAIN>/setup`) and where to sign in afterwards
  (`https://<DOMAIN>/login`), and the deploy runbook and Start from zero lead with that page instead
  of a `curl` command. They also stop pointing a browser at `/admin/login`, which is the sign-in
  API, not a page.
