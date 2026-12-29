# Documentation index

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-10-13

Every document in this repository, filed by what you want from it ([Diátaxis](https://diataxis.fr/)):
to **learn** by doing, to **get a task done**, to **look something up**, or to **understand why**.
The English documents are the single source of truth.

To find the files a change touches, start from the **[repository map](repository-map.md)**.

## Tutorials: learn by doing

| Document | Purpose |
|---|---|
| [guides/quickstart.md](guides/quickstart.md) | For the person setting up a deployment: an empty server to a first sale in eleven steps on one page, and where people get stuck |
| [guides/first-30-minutes.md](guides/first-30-minutes.md) | For a partner: from a console account to a first test sale seen in the reports, in 30 minutes, with a Vietnamese summary |
| [guides/start-from-zero.md](guides/start-from-zero.md) | From a fresh clone to a sale on your laptop, then the cloud on a real server |
| [guides/bring-a-store-online.md](guides/bring-a-store-online.md) | From an empty store machine to a till taking money, driven from the console |

## How-to guides: get a task done

| Document | Purpose |
|---|---|
| [repository-map.md](repository-map.md) | To make a kind of change: the files to edit and the gate that checks each |
| [guides/README.md](guides/README.md) | Index of the task-shaped guides, and the two tiers they assume |
| [guides/write-an-adapter.md](guides/write-an-adapter.md) | Connect an external system to a port, proven by the contract suite |
| [guides/add-a-country-module.md](guides/add-a-country-module.md) | Add a country's tax-invoice rules and locale pack in three edits |
| [guides/add-a-business-area.md](guides/add-a-business-area.md) | Where each part of a new area goes, which ADRs come first, and reason codes followed through every tier |
| [guides/add-a-setting.md](guides/add-a-setting.md) | Add a setting a store may run differently: its ADR, field, register entry, edge reader and words |
| [guides/run-the-simulator.md](guides/run-the-simulator.md) | Drive a virtual fleet through the real decisions |
| [guides/integrate-with-the-api.md](guides/integrate-with-the-api.md) | For a third party: get a credential, call `/v1`, receive webhooks |
| [guides/appliance.md](guides/appliance.md) | Turn a stock Debian or Ubuntu PC into a store appliance |
| [guides/pos-station.md](guides/pos-station.md) | Install and run POS Desktop, the store's desktop app |
| [guides/replace-a-store-box.md](guides/replace-a-store-box.md) | Replace a dead store PC, or take over with a spare |
| [guides/data-subject-requests.md](guides/data-subject-requests.md) | Fulfil an access or erasure request, including in the backups |
| [deploy-runbook.md](deploy-runbook.md) | Fork, set secrets, and reach a live console with no command typed on the server |
| [go-live.md](go-live.md) | Fork to a trading store, in order, with each stop that needs a person |
| [fork-checklist.md](fork-checklist.md) | Every value a fork must configure, and where each one belongs |
| [release-runbook.md](release-runbook.md) | Build and sign an edge release, and what never touches a runner |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | From zero to a reviewable pull request |
| [../changes/README.md](../changes/README.md) | Write a pull request's change file |
| [../deploy/README.md](../deploy/README.md) · [../deploy/edge/README.md](../deploy/edge/README.md) · [../k8s/README.md](../k8s/README.md) | Run a cloud cell on one VPS, run the edge as a service, or use the optional Kubernetes lane |
| [guides/write-an-adapter.md](guides/write-an-adapter.md) · [guides/add-a-country-module.md](guides/add-a-country-module.md) | Generate an adapter or a country with `cargo xtask new`, ([the old template](../templates/adapter-template/README.md) is to be removed) |

## Reference: look something up

| Document | Purpose |
|---|---|
| [pos-spec.md](pos-spec.md) | What the product does: business behaviour, and the event catalogue (§18) |
| [naming-and-api.md](naming-and-api.md) | How to name anything: JSON, URLs, database, events, permissions, code and files |
| [ui-ux.md](ui-ux.md) | How every screen must behave |
| [languages.md](languages.md) | The UI languages the till and the console support, the register and its check, the languages country modules declare, and the fallback to `en` |
| [glossary.md](glossary.md) | Restaurant and framework vocabulary |
| [configuration.md](configuration.md) | Every setting a store may run differently (generated) |
| [permissions.md](permissions.md) | The permission matrix and its default roles (generated) |
| [state-machines.md](state-machines.md) | Every state machine's transition table (generated) |
| [openapi.json](openapi.json) · [openapi-admin.json](openapi-admin.json) · [openapi-edge.json](openapi-edge.json) · [openapi-device.json](openapi-device.json) | The `/v1` integrator, `/admin` console, till and store-box APIs (generated, [ADR-0177](adr/0177-openapi-is-the-route-map.md)) |
| [generated/crate-graph.md](generated/crate-graph.md) | The workspace crates by layer, what each depends on, and what depends on it (generated) |
| [generated/route-map.md](generated/route-map.md) | Every route the four OpenAPI documents describe: its handler, who may call it, the permission it needs and the handler's file (generated, [ADR-0177](adr/0177-openapi-is-the-route-map.md)) |
| [generated/adr-index.md](generated/adr-index.md) | The ADRs nothing in the code cites, and any citation of an ADR that does not exist (generated). `cargo xtask gen-docs --adr-citations [ADR-NNNN]` prints which files cite each ADR |
| [snapshots/](snapshots/) | The published contracts: [events](snapshots/events.txt), [permissions](snapshots/permissions.txt), [settings](snapshots/settings.txt), [capabilities](snapshots/capabilities.txt), [edge routes](snapshots/routes.txt), [acts](snapshots/actions.txt), [screen components](snapshots/components.txt), [config nodes](snapshots/config_nodes.txt). Each is generated, and CI refuses a removal |
| [capacity-and-reliability.md](capacity-and-reliability.md) | Sizing numbers, load limits, and the failure and recovery matrix |
| [quality-model.md](quality-model.md) | The ISO/IEC 25010 quality characteristics, what the product promises for each, and the gate that holds it |
| [data-residency.md](data-residency.md) | Where each class of data rests and when it crosses a border, the mechanisms that make it visible, and what waits for a second cell. Not legal advice |
| [gate-register.md](gate-register.md) | The gates only a person, a credential, hardware or an outside body can clear |
| [production-readiness.md](production-readiness.md) | The open list between the tree and a shop that takes money |
| [security-review.md](security-review.md) · [security-review-ws-d.md](security-review-ws-d.md) | The pre-production security review, and the ops-hardening pass |
| [isms/README.md](isms/README.md) | ISO/IEC 27001 ISMS documents, AI-drafted and awaiting the ISMS lead's review: scope, policies, risk, SoA, registers, incident, continuity, people, audit, pentest scope |
| [security-review-overhaul.md](security-review-overhaul.md) | Phase 9's security review of every surface roadmap-v4 added: the guest page, the kiosk, the gateway, webhooks, delivery intake, the NATS wake, CEL limits, personal custom data and the tab label |
| [real-hardware-gates.md](real-hardware-gates.md) | The pilot's real-hardware gates (P13 to P17): the kiosk lockdown, 10 ms on the NUC and on phones, resource ceilings and peak load, with how to run each. Awaiting hardware |
| [wcag-contrast-audit.md](wcag-contrast-audit.md) | The measured contrast ratio of every design token |
| [metrics/baseline-2026-10.md](metrics/baseline-2026-10.md) | The size and shape of the code before the standardisation work |
| [metrics/pilot-2026-10.md](metrics/pilot-2026-10.md) | What the reporting pilot, phase 4 of the standardisation work, cost and changed |
| [metrics/crates-2026-10.md](metrics/crates-2026-10.md) | What the first crates of phase 6 cost and changed |
| [metrics/crates-2026-10-close.md](metrics/crates-2026-10-close.md) | The same for phase 6's whole crate split, at its close |
| [metrics/till-latency-2026-10.md](metrics/till-latency-2026-10.md) | Tap to paint in the till, and the edge round trip, before ADR-0173 |
| [metrics/till-latency-2026-10-after.md](metrics/till-latency-2026-10-after.md) | The same figures after it |
| [metrics/ci-2026-10-phase3.md](metrics/ci-2026-10-phase3.md) | What CI costs after phase 3 (CI runs what a change affects), against the baseline |
| [metrics/till-latency-2026-11-baseline.md](metrics/till-latency-2026-11-baseline.md) | Every till act against 10 ms, at full speed and with the CPU slowed 4× (emulated), and where the slowest three spend their time |
| [metrics/package-push-2026-11-phase-1-exit.md](metrics/package-push-2026-11-phase-1-exit.md) | Phases 0 and 1's exit record: the decisions and baselines, and a package version pinned in the console running on a real edge in 118 ms at p95, timed on every merge |
| [metrics/till-latency-2026-11-phase-2-exit.md](metrics/till-latency-2026-11-phase-2-exit.md) | Phase 2's exit proof: every till act against ADR-0208's gate at 2×, on CI and locally, and the replays green normally and on two CPUs |
| [metrics/till-boot-2026-12-phase-6.md](metrics/till-boot-2026-12-phase-6.md) | The till's boot to an interactive floor at 4×, warm and cold, before and after phase 6 took the rare screens and the inactive languages out of its entry: a cold boot about a ninth faster, a warm reload unchanged |
| [metrics/guest-2026-12-baseline.md](metrics/guest-2026-12-baseline.md) | The guest page's first load before the region work: the first dish on screen at p75 on Slow 4G with 96 dishes, and the weight of each file, against ADR-0324's 2.5 s trigger |
| [metrics/guest-2026-12-regions.md](metrics/guest-2026-12-regions.md) | The guest page's first load after the region work and step 5.3, beside the baseline: 3.7 s at p75 on Slow 4G with 96 dishes (3.2 s behind gzip), above ADR-0324's 2.5 s trigger, and the own files 93 B under ADR-0327's ceiling |
| [metrics/guest-2026-12-ssr.md](metrics/guest-2026-12-ssr.md) | The guest page's first load with the menu drawn by the cloud (ADR-0330): 1.3 s at p75 at the store address on Slow 4G with 96 dishes, uncompressed and behind gzip, under the 2.0 s target; the old `/qr/` address unchanged at 3.9 s (3.4 s behind gzip), and the first Add button usable at 3.6–3.8 s |
| [metrics/custom-data-2026-11-phase-3-exit.md](metrics/custom-data-2026-11-phase-3-exit.md) | Phase 3's exit proof: a custom object type designed, synced, entered on a till, reported and printed, and a test that a personal value reaches no event and no log |
| [metrics/console-designers-2026-11-phase-4-exit.md](metrics/console-designers-2026-11-phase-4-exit.md) | Phase 4's exit record: HQ builds and publishes a package in the console's designers with no JSON or CEL typed, and a test that the preview draws exactly what the till draws |
| [metrics/gateway-functions-2026-11-phase-5-exit.md](metrics/gateway-functions-2026-11-phase-5-exit.md) | Phase 5's exit record: a till's lookup and a delivery order both go through the gateway, and a partner places an order through the public API; functions deferred by ADR-0216 |
| [metrics/templates-2026-11-phase-6-exit.md](metrics/templates-2026-11-phase-6-exit.md) | Phase 6's exit record: the six business-type templates each sell end to end in every country, with what ADR-0218 to ADR-0224 shipped and what is left for phases 7 to 9 |
| [metrics/countries-2026-11-phase-7-exit.md](metrics/countries-2026-11-phase-7-exit.md) | Phase 7's exit record, which is partial: Vietnam's and Japan's legal acceptance suites pass, India's only partly, and publishing a store's invoice symbol blocks the pilot. It lists what ADR-0225 to ADR-0229 shipped, the owner's decisions (Vietnam first, many vendors, the issue schedule), and what is still unverified against a real sandbox |
| [metrics/devices-2026-11-phase-8-exit.md](metrics/devices-2026-11-phase-8-exit.md) | Phase 8's exit record: a card completes through the terminal port against the fake, the edge's container image, kiosk behaviour on any Windows edition, what is not verified without real hardware, and the owner's open decisions (the terminal vendor, the device purchases) |
| [metrics/pilot-readiness-2026-11-phase-9.md](metrics/pilot-readiness-2026-11-phase-9.md) | Phase 9's pilot-readiness record for Milestone 2: a go/no-go checklist, green, amber or red with evidence, what blocks the pilot, and an AI-generated recommendation for the owner's decision |
| [../CHANGELOG.md](../CHANGELOG.md) | What changed, when, and the upgrade notes |
| [../SECURITY.md](../SECURITY.md) · [../MAINTAINERS.md](../MAINTAINERS.md) | Reporting a vulnerability; who owns which area |
| [../packages/shared/README.md](../packages/shared/README.md) | The design tokens and the scripts both front ends share, and how they reach them |
| [../packages/package-renderer/README.md](../packages/package-renderer/README.md) | The renderer of a package screen, which the till draws with and the console previews with |
| [../packages/ui-kit/README.md](../packages/ui-kit/README.md) | The kit components a user outside `ui/` draws (the package renderer's `Button`), kept once |
| `README.md` in every workspace crate, for example [pos-core](../crates/pos-core/README.md), [pos-edge](../crates/pos-edge/README.md), [store-sqlite](../crates/adapters/store-sqlite/README.md) | One crate each: what it is, what it owns, its workspace dependencies and dependents, entry points, governing ADRs, how to test it |
| [../ui/README.md](../ui/README.md) · [../dashboard/public/fonts/README.md](../dashboard/public/fonts/README.md) · [../countries/vn/README.md](../countries/vn/README.md) · [../countries/jp/README.md](../countries/jp/README.md) · [../countries/in/README.md](../countries/in/README.md) | The till's front end, the console's self-hosted typeface, and each shipped country module |

## Explanation: understand why

| Document | Purpose |
|---|---|
| [architecture.md](architecture.md) | How the system is built, and why each choice was made |
| [design-principles.md](design-principles.md) | SOLID, KISS, DRY and YAGNI as checkable rules for this codebase |
| [engineering-guide.md](engineering-guide.md) | The machinery behind the rules: branching, CI, releases, testing, governance |
| [plans/README.md](plans/README.md) | What a plan is, and its template; [plans/standardisation.md](plans/standardisation.md) is the active one, and [plans/till-store-data.md](plans/till-store-data.md) is done |
| [adr/README.md](adr/README.md) | Every architecture decision with its reasoning, numbered in the order taken, and the status rules |
| [roadmap-v4.md](roadmap-v4.md) | The current roadmap: the customization overhaul, its phases, decisions and gates |
| [roadmap-v3.md](roadmap-v3.md) | The previous roadmap: what it delivered; its open items moved to v4 |
| [roadmap.md](roadmap.md) | The original phase plan (P1–P13) and each phase's exit criterion |
| [cloud-admin-ux-plan.md](cloud-admin-ux-plan.md) | The console overhaul plan (roadmap v2) and what it found |
| [dependency-review-2026-09.md](dependency-review-2026-09.md) | The September 2026 assessment of every open dependency update |
| [../AGENTS.md](../AGENTS.md) | The rules every change follows, human or AI |
| `AGENTS.md` in [`crates/pos-core`](../crates/pos-core/AGENTS.md), [`pos-proto`](../crates/pos-proto/AGENTS.md), [`pos-edge`](../crates/pos-edge/AGENTS.md), [`pos-cloud`](../crates/pos-cloud/AGENTS.md), [`adapters`](../crates/adapters/AGENTS.md), [`ui`](../ui/AGENTS.md), [`dashboard`](../dashboard/AGENTS.md), [`xtask`](../xtask/AGENTS.md) and [`.github`](../.github/AGENTS.md) | Each directory's own rules, gates and first reads. They add to the root file and never override it |
| [archive/README.md](archive/README.md) | The original Vietnamese design documents (`archive/vi/`): frozen, not maintained |
