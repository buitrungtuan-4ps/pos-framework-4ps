# `link-nats`

**Layer** `tool` · **Owners** @maintainers-cloud

## What it is

An empty package. `.github/workflows/main.yml` still runs `cargo test -p link-nats`, and fails if no package has that name.

## Owns

Nothing.

## Depends on / used by

- **Depends on** (workspace crates): no workspace crate.
- **Used by** (workspace crates): no workspace crate.

## Entry points

None.

## Rules

- Put no code here. Delete it with the workflow's steps that start a broker ([ADR-0363](../../docs/adr/0363-events-reach-the-cloud-over-https-only-and-a-cell-runs-no-bus.md)).

## How to test

```bash
cargo test -p link-nats --features integration
```
