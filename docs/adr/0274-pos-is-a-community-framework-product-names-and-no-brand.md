# ADR-0274 — POS is a community framework: product names and no brand

**Status** Accepted 2026-12-16 under the owner's approval of Phase 7 (2026-12-16) · **Owner** @maintainers-architecture ·
**Date** 2026-12-16 · Phase 7 · Amends [ADR-0002](0002-one-binary-per-tier.md)'s binary count ·
Relates to [ADR-0010](0010-naming-standard.md), [ADR-0112](0112-print-agents.md),
[ADR-0147](0147-pos-station-is-a-tauri-shell-over-the-edge.md), [ADR-0170](0170-repository-layout-code-naming-and-size-rules.md),
[ADR-0273](0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)

## Context

The framework's eight systems go by up to seven names each: the store server is "edge", "box",
"store PC", "hộp của cửa hàng" and "端末"; the console is "back office", "dashboard" and "Quản trị";
"Terminal" means a till in one screen and a card reader in another; the print agent reads "Máy in
đại diện" ("representative printer") in Vietnamese. Titles, placeholders, fixtures and installer
display names carry one restaurant company's brand. On 2026-12-16 the owner decided that the
framework is a **community framework** with plain "POS" names and no brand, and approved the
naming proposal with "POS Station" renamed "POS Desktop".

## Options considered

1. **Keep the brand and the current names.** A fork inherits another company's name in its
   console title and receipts' test data, and users keep meeting seven words for one thing.
2. **Rename everything, identifiers included.** Breaks the over-the-air update, the stored device
   keys and the archives of every fielded store, and breaks the repository's additive-only rule
   for routes, events, permissions and settings.
3. **New names for everything a person reads; technical identifiers stay** (chosen).

## Decision

1. **Product names.** Each system has one name, "POS" + an English noun, kept untranslated in
   every language, with one fixed descriptive phrase per language for screens that explain it:

   | Name | vi phrase | ja phrase | Retired in text | Identifier kept |
   |---|---|---|---|---|
   | **POS Cloud** | Máy chủ trung tâm | センターサーバー | cloud (bare), đám mây, control plane | `pos-cloud`, `pos_cloud`, `cloud.toml` |
   | **POS Cloud** region (e.g. VN1) | Vùng dữ liệu | リージョン | cell, country cell | `cell_id`, `deploy/cells/*.env` |
   | **POS Console** | Trang quản trị | 管理画面 | back office, dashboard, bảng điều khiển, バックオフィス | `dashboard/`, `/admin/*` |
   | **POS Store Server** | Máy chủ cửa hàng | ストアサーバー | edge, box, store PC, store binary, hộp, máy cửa hàng, 店舗PC, 端末 | `pos-edge`, `/var/lib/pos-edge`, `POS_EDGE_*`, `pos-edge-version` |
   | **POS App** | Phần mềm bán hàng | POSアプリ | till app, POS client, operator UI | `ui/`, `/api/*`, `/ws` |
   | **POS Desktop** | Bản cài cho máy tính | デスクトップ版 | POS Station, POS Terminal | `apps/pos-station`, `pos-station` binary, `com.pizza4ps.pos-station`, `MODE_STATION`/`MODE_TERMINAL` |
   | **POS Mobile** | Bản cài cho điện thoại, máy tính bảng | モバイル版 | (none; planned) | (none yet) |
   | **POS Print Agent** | Dịch vụ in | 印刷サービス | print agent (bare), tác nhân in, Máy in đại diện, プリントエージェント | `pos_print_agent`, `pos-print-agent.service`, `/api/print*` |
   | **POS QR Order** | Gọi món qua QR | QRオーダー | guest page, QR ordering, self-order | `/qr/`, `/v1/qr/*`, `qr_ordering_enabled` |

2. **Device roles** inside POS App are named for the job, in the local language: Quầy thu ngân /
   Till / レジ (`DEVICE_CLASS_TERMINAL`), Máy cầm tay / Handheld / ハンディ (`DEVICE_CLASS_TABLET`,
   `DEVICE_CLASS_PHONE`), Màn hình bếp / Kitchen Display / キッチンディスプレイ (`/kds`), Màn hình
   ra món / Pass Display / デシャップ (`/expo`), Kiosk tự gọi món / Self-order Kiosk / セルフオーダー端末
   (`/kiosk`), Màn hình khách / Customer Display / カスタマーディスプレイ (specified, not built).
3. **Three words have one meaning each.** **Terminal** is a card payment terminal only (Máy quẹt
   thẻ / 決済端末, `terminal_reference`). **Station** is a kitchen station only (Trạm bếp /
   キッチンステーション, `StationId`). **Edge** appears in code and in technical identifiers only,
   never in a screen. A screen does not say box, hộp, đám mây, dashboard or back office.
4. **No brand.** No company's brand appears in a user-visible string, title, placeholder, demo or
   test fixture, installer display name, template or document. Fixtures use neutral names
   ("Demo Pizza", "Example Restaurant", "Cửa hàng mẫu"). The new-store wizard's "VN preset" is
   named for its country ("Mẫu Việt Nam"), not a company.
5. **Identifiers that fielded installs depend on stay**, as legacy identifiers, because renaming
   them breaks running stores or the additive-only rule (AGENTS.md §2):
   - binaries, service names, install paths and environment variables: `pos-edge`, `pos-cloud`,
     `pos_print_agent`, `pos-station`, `/var/lib/pos-edge`, `POS_EDGE_*`;
   - every published route, event, permission, setting, enum and header, held by snapshots;
   - the OS keyring service `pizza4ps-pos-edge`, which holds each fielded store server's device
     key: a new name would orphan the key and force re-activation;
   - the archive magic `P4PSTORE` and the `.p4p` extension of store archives already in object
     storage (ADR-0124);
   - the desktop app identifier `com.pizza4ps.pos-station`, which names its data directory and
     its OS credential entry. The Windows installer has never been fielded, so a later ADR may
     move it before the first fielded install; until then it stays;
   - the GitHub repository name `pos-framework-4ps` and the links that carry it: renaming the
     repository is the owner's action, and GitHub redirects the old links when it happens.

   New identifiers follow `pos-<noun>`, lower case with hyphens (binary, service, image, install
   directory); API names still follow [`docs/naming-and-api.md`](../naming-and-api.md).
6. **Installer display names change**; installer identity follows. POS Desktop's `productName` is
   "POS Desktop" (the Windows installer has never run in the field, so no installed copy is
   orphaned); the publisher is "POS community". Service descriptions read "POS Store Server" and
   "POS Print Agent". The TOTP issuer label shown in authenticator apps reads "POS"; it is a label,
   so authenticators already enrolled keep working.
7. **The glossary is the single source** ([`docs/glossary.md`](../glossary.md)): each name, its
   vi/en/ja phrase and the identifier it maps to. A CI check (`cargo xtask i18n`) refuses a retired
   name or a brand in the till and console catalogues, with the exceptions this table allows
   (for example "payment terminal").
8. **ADR-0002's binary count** is out of date: there are four binaries, not two — `pos-edge`,
   `pos-cloud`, `pos_print_agent` and `pos-station` (POS Desktop). ADR-0002's single-artifact
   principle still holds per tier; this record notes the count without superseding it.

## Not decided here, reported to the owner

- **Copyright and licence.** Source headers ("Copyright (c) 2026 … All rights reserved.
  Proprietary and confidential"), `LICENSE` and [ADR-0009](0009-licence.md) name a company and a
  proprietary, internal-use licence. A community framework needs a licence decision; that is for
  the owner and legal, and nothing here changes a copyright holder or a legal notice.
- **The repository name** and its owner path.

## Consequences

- Renaming changes only what people read; architecture, performance and running stores are
  unaffected, and no store is reinstalled.
- Docs keep the identifier in code font beside the product name where a reader needs both
  ("POS Store Server (`pos-edge`)").
- Japanese descriptive phrases are AI drafts, reviewed with the `ja` catalogues (ADR-0273).
- Older ADRs keep their words: records are immutable, and the glossary maps their terms.
