# Guides

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-09-04

Short, task-shaped guides. Each is meant to be finished in one sitting.

The first is for someone **outside** this system calling it; the rest are for someone running it.

| I want to… | Guide |
|---|---|
| **Go from an empty server to a first sale, on one page** (the person setting up a deployment) | [Quickstart](quickstart.md) |
| **Set up one test store of your own**, from buying the server to the first receipt (owner) | [Set up one test store](set-up-a-test-store.md) |
| **Open a test store and make a first sale in 30 minutes** (partner) | [The first 30 minutes](first-30-minutes.md) |
| **Call the API from another system** (marketplace, ERP, analytics) | [Integrate with the API](integrate-with-the-api.md) |
| Clone the repo and see a sale happen | [Start from zero](start-from-zero.md) |
| Deploy the cloud to a real server | [Start from zero → Part 2](start-from-zero.md#part-2--deploy-the-cloud-to-a-vps-15-minutes), then the [deploy runbook](../deploy-runbook.md) |
| Bring a real store online from the dashboard | [Bring a store online](bring-a-store-online.md) |
| Replace a dead store PC, or take over with a spare | [Replace a store box](replace-a-store-box.md) |
| Turn a stock Debian or Ubuntu box into a store appliance that claims itself | [The store appliance](appliance.md) |
| Run the till as a native app, with a tray on the store PC or the print agent on a second PC | [POS Desktop](pos-station.md) |
| Take a fork all the way to a trading store | [Go live](../go-live.md), and the [gate register](../gate-register.md) it stops at |
| Write an adapter for a new vendor/device | [Write an adapter](write-an-adapter.md) |
| Add a new country (tax, locale, vendors) | [Add a country module](add-a-country-module.md) |
| Let stores run a value differently, from the console | [Add a setting](add-a-setting.md) |
| Add something the business does, across every tier | [Add a business area](add-a-business-area.md) |
| Prove the capacity numbers, run fleet scenarios | [Run the simulator](run-the-simulator.md) |
| Fulfil a data-subject request, backups included | [Data-subject requests](data-subject-requests.md) |

## The one thing to understand first: there are two tiers

This is not one server. It is two programs, and they run in **different places**:

```
  STORE (in the shop)                         CLOUD (one VPS)
  ┌───────────────────────────┐               ┌────────────────────────────┐
  │ pos_edge                  │  events ───►  │ pos_cloud                  │
  │ • the actual selling      │  (outbound    │ • admin + dashboards       │
  │ • SQLite, ESC/POS printer │   only)       │ • config, fleet/OTA        │
  │ • browsers on the LAN     │  ◄─── config  │ • public API, QR ordering  │
  │ • SELLS WITH NO INTERNET  │   (store pulls)│ • never in a sale's path   │
  └───────────────────────────┘               └────────────────────────────┘
```

- **`pos_edge`** is where money is made. It runs on a machine **in the shop** (a mini-PC, Windows or
  Linux) and keeps selling even when the internet is down. It is **not** deployed to the cloud.
- **`pos_cloud`** is the back office. It runs on **one VPS** and manages configuration, fleet
  operations, reporting, the public API, and QR ordering. If it goes down, stores keep selling.

So "deploy to the cloud" brings up `pos_cloud` only. To try the selling side, run `pos_edge`
locally — that is Part 1 of [Start from zero](start-from-zero.md).

## How a guide stays true

A guide marks each block that must keep working with an HTML comment, unseen when rendered, on the
line before its fence. `cargo xtask guides --check`, part of `just preflight`, reads every one:

| Marker | The block holds | Checked |
|---|---|---|
| `<!-- guide:command -->` | What the reader types | Each `cargo xtask new …` line is planned as `--dry-run` plans it, and must be accepted |
| `<!-- guide:verify -->` | What proves the result works | Each line is a `cargo test`, `cargo check` or `cargo xtask` command |
| `<!-- guide:excerpt <path> -->` | Code quoted from `<path>` | Its lines are still in that file, contiguous and verbatim, under one shared indent |

Quote code rather than paraphrase it, so a change to that code fails the check.

`just guides` then does what each guide says, in a scratch worktree of the last commit: the
`cargo xtask new` lines of its command blocks, then its verify steps. Other lines in a command block,
such as cleaning up, are the reader's to run.
