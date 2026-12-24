---
kind: fixed
---
- **A first bootstrap writes a `cloud.toml` the cloud can read on any box.** The template's comments
  quoted words in backticks, which the shell ran as commands while writing the file: on a box with
  ImageMagick installed, `stream` pasted its usage text into `cloud.toml` and `pos_cloud` refused to
  start. The backticks are now escaped, and `deploy/tests/cloud-toml-reconcile.sh` runs a whole first
  bootstrap and fails if the template runs anything.
