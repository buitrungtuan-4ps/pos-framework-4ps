---
kind: changed
---
- **`just run-cloud` runs with one PostgreSQL and no config file to write.** With `POS_CLOUD_CONFIG`
  unset it writes a development config once, with fresh secrets, under the target directory, and
  prints the setup token. The old instructions started the Compose stack's PostgreSQL, which is not
  published to the host and needs `bootstrap.sh`'s secrets first, so a fresh clone could not follow
  them (Start from zero).
