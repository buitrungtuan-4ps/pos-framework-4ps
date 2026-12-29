# Glossary

**Status** Accepted · **Owner** @maintainers-domain · **Last reviewed** 2026-12-25

## Product names

POS is a community framework with no brand ([ADR-0274](adr/0274-pos-is-a-community-framework-product-names-and-no-brand.md)). Each system has one name, kept in English in every language; the phrase is what a screen says when it explains the name. The identifier is what code, paths and published APIs keep.

| Name | vi phrase | ja phrase | Identifier | Retired words (not in screens or docs) |
|---|---|---|---|---|
| **POS Cloud** | Máy chủ trung tâm | センターサーバー | `pos-cloud`, `pos_cloud`, `cloud.toml` | cloud (bare), đám mây, control plane |
| **POS Cloud region** (VN1, JP1) | Vùng dữ liệu | リージョン | `cell_id`, `deploy/cells/*.env` | country cell |
| **POS Console** | Trang quản trị | 管理画面 | `dashboard/`, `/admin/*` | back office, dashboard, bảng điều khiển, バックオフィス |
| **POS Store Server** | Máy chủ cửa hàng | ストアサーバー | `pos-edge`, `/var/lib/pos-edge`, `POS_EDGE_*`, `pos-edge-version` | edge, box, store PC, hộp, máy cửa hàng, 店舗PC, 端末 |
| **POS App** | Phần mềm bán hàng | POSアプリ | `ui/`, `/api/*`, `/ws` | till app, POS client, operator UI |
| **POS Desktop** | Bản cài cho máy tính | デスクトップ版 | `apps/pos-station`, `pos-station`, `com.pizza4ps.pos-station` | POS Station, POS Terminal |
| **POS Mobile** | Bản cài cho điện thoại, máy tính bảng | モバイル版 | (planned) | |
| **POS Print Agent** | Dịch vụ in | 印刷サービス | `pos_print_agent`, `pos-print-agent.service`, `/api/print*` | tác nhân in, Máy in đại diện, プリントエージェント |
| **POS QR Order** | Gọi món qua QR | QRオーダー | `/qr/`, `/v1/qr/*`, `qr_ordering_enabled` | guest page, self-order |

**Device roles** in POS App, named for the job: Quầy thu ngân / Till / レジ (`DEVICE_CLASS_TERMINAL`) · Máy cầm tay / Handheld / ハンディ (`DEVICE_CLASS_TABLET`, `DEVICE_CLASS_PHONE`) · Màn hình bếp / Kitchen Display / キッチンディスプレイ (`/kds`) · Màn hình ra món / Pass Display / デシャップ (`/expo`) · Kiosk tự gọi món / Self-order Kiosk / セルフオーダー端末 (`/kiosk`) · Màn hình khách / Customer Display / カスタマーディスプレイ (specified).

**One word, one meaning:** **Terminal** is a card payment terminal (Máy quẹt thẻ / 決済端末, `terminal_reference`), never a till. **Station** is a kitchen station (Trạm bếp / キッチンステーション, `StationId`), never the desktop app. **Edge** is a code word only. `cargo xtask i18n` refuses the retired words and any brand in the till's and the console's catalogues.

## Screen words

One concept has one word on every screen: the till, the console and the guest page. Vietnamese is written in the new tone-mark style, with the mark on the main vowel of an open `oa`, `oe` or `uy` (**hóa**, **xóa**, **khóa**, **thủy**, **tùy**; never *hoá*, *xoá*), and *qu* keeps its own (**quý**).

| Concept | en | vi | ja | Not |
|---|---|---|---|---|
| A dish that has run out | Sold out | **Hết món** | 品切れ | Out of stock, Hết hàng, 売り切れ |
| Send to the kitchen, and its done state | Send to kitchen → Sent to kitchen | **Gửi bếp → Đã gửi bếp** | 厨房へ送信 → 厨房へ送信済み | Báo bếp, Đã báo bếp, Fired |
| The list of dishes | Menu | **Thực đơn** | メニュー | Menu (in vi) |
| The till's nav overflow on a phone | More | **Khác** | その他 | Menu, Thêm (*Thêm* means add, nothing else) |
| Dishes meant to reach the table together | Course | **Lượt món** | コース | Theo món (*by dish*), Theo phần |
| The class that decides a tax rate | Tax class | **Nhóm thuế** | 税区分 | Hạng thuế, Loại thuế |
| A guest ordering from the table's QR code | QR ordering | **Gọi món bằng QR** | QR注文 | Đặt món qua QR, Gọi món QR |
| Cash into or out of a drawer that is not a sale or a refund | Paid in, Paid out | **Thu ngoài bán hàng, Chi ngoài bán hàng** | 入金, 出金 | Thu tiền (*taking a payment*), Nộp tiền vào |
| Stop offering an entry, keeping it readable | Retire | **Ngừng dùng** | 廃止 | Ngưng dùng |
| One entry of a kind of data a package adds | Record | **Bản ghi** | 記録 | レコード |
| The kitchen, its screens, tickets and staff | Kitchen | **Bếp** | 厨房 | キッチン |
| The chain a store belongs to | Chain | **Chuỗi** | チェーン | Đơn vị, Khách thuê |
| Every store and the state it is in | Fleet | **Đội cửa hàng** | 店舗の状態 | Đội tàu |
| A bill | bill | **hóa đơn** | (no rule) | hoá đơn |

The terms register, [`packages/shared/i18n/terms.json`](../packages/shared/i18n/terms.json), holds these words and the tone-mark style, and `cargo xtask i18n` fails a catalogue that drifts from them ([languages](languages.md#words-used-the-same-way-everywhere)).

## Terms

| Term | Meaning |
|---|---|
| **Tenant → Brand → Store** | Three-level ownership tree. Configuration inherits downwards and may be overridden at each level |
| **Edge** | Code word for **POS Store Server**: the `pos_edge` runtime and the machine it runs on. Not necessarily in the shop: see **Edge placement** |
| **Edge placement** | Where a store's edge runs — `IN_STORE`, `HOSTED_BY_OPERATOR` or `HOSTED_BY_PLATFORM` ([ADR-0110](adr/0110-edge-placement-is-a-deployment-axis.md)). It decides what a store can *promise*: [ADR-0001](adr/0001-offline-first-store-autonomy.md)'s offline guarantee belongs to `IN_STORE` alone. Always the two words or the field name `edge_placement`, never a bare "placement" — that word already names a menu item's position on a channel (`MenuPlacement`) and a store's OTA rollout group |
| **Cloud** | Code word for **POS Cloud**: the control plane (`pos_cloud`) plus PostgreSQL, NATS and object storage |
| **Print agent** | **POS Print Agent**: the device that owns a printer's transport and writes the bytes the edge rendered ([ADR-0112](adr/0112-print-agents.md)). A printer plugged into a till is unreachable from a box that is not in the shop, so an approved device may name a `TERMINAL` whose agent opens the transport for it. The edge still renders every byte and still owns the queue; the agent claims a job under a lease and acknowledges it. Once its claim says it carries one, a job may be a kick, which opens the drawer wired to a USB printer it writes ([ADR-0167](adr/0167-a-till-has-its-own-cash-drawer.md)). `pos_print_agent` is the binary |
| **Cell** | One complete, independent cloud deployment, named by a cell id (`vn1`, `jp1`) rather than a country, and the home of the tenants the signed cell directory maps to it ([ADR-0179](adr/0179-cells-the-directory-and-the-front-door.md)). `cloud.toml`'s optional `[cell]` section names it; without one, the deployment is the one cell `default`. Given a signed directory file, a cell checks it, answers from it, and redirects a request for a tenant homed elsewhere there (`302` for a browser, `307` for an API, never `301`) |
| **Outbox** | Durable local queue of domain events awaiting upload, written in the same transaction as the state change |
| **Lease** | Cloud-issued token proving that a given machine is the single active server for a store; prevents split-brain and duplicate receipt numbers |
| **Ring** | A batch of stores in a staged rollout: canary → wider → fleet |
| **Port / Adapter** | A trait we own / an implementation that talks to one specific external system |
| **Contract test** | A shared test suite that every implementation of a port must pass |
| **86** | Marking an item unavailable, immediately on every device and delivery channel |
| **Course** | A group of items intended to reach the table together |
| **Fire** | Sending items to the kitchen. Inventory is consumed at fire time, not at payment |
| **Bump** | Marking a kitchen ticket complete on the KDS |
| **Expo** | The pass; a screen aggregating bumped items per table for runners |
| **Comp** | An item given free of charge — distinct from a discount (price reduction) and a void (never happened) |
| **BOM** | Bill of materials: the ingredient recipe of a menu item, including per-modifier deltas |
| **Available-to-make** | Sellable quantity of a dish derived from shared ingredient stock: `floor(min(stock[i] / recipe[i]))` |
| **Business date** | The trading day a transaction belongs to, using the store's cut-off (default 04:00) rather than the calendar date |
| **Blind close** | Cash count entered before the system reveals the expected amount |
| **Split item** | A single line divided between two variants, such as a half-and-half pizza, with a configurable pricing rule |
| **Capability flag** | A boolean in the configuration tree that switches a product behaviour on or off, for example `tables_enabled` |
| **Cursor feed** | Pull-based event delivery where the consumer keeps its own position. **Not offered**: there is no public `GET /v1/events`; an integrator receives events by webhook ([integrate with the API](guides/integrate-with-the-api.md), Part 3) |
| **Rollup** | Pre-aggregated table maintained on ingest so dashboards never scan raw events |
| **Fiscalization** | The port and country crates implementing legal invoicing obligations |
| **Subject id** | Reference from an event to a record in the separate personal-data store, so erasure never rewrites the event log |
