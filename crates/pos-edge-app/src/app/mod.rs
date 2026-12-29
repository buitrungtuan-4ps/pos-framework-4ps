// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The application layer: load → decide → apply → publish.
//!
//! This is the thin layer [ADR-0013](../../../../docs/adr/0013-async-strategy.md) says each binary
//! owns. For every command it: **loads** the aggregate's current state from the projection,
//! **decides** with the synchronous `pos-core` spine ([`decide_table`](pos_core::decision::decide_table) and its siblings), **applies**
//! the decision by writing the wire events it maps to inside one store transaction, and — only after
//! the commit — **publishes** the change to every device over the fan-out and folds it into the
//! projection. A rolled-back transaction therefore prints nothing, tells no device, and changes no
//! screen.
//!
//! [`Edge`] is generic over the store `S`, so the same loop runs against `pos-fakes` in a test and
//! `store-sqlite` on a real machine — static dispatch, no `dyn`
//! ([ADR-0013](../../../../docs/adr/0013-async-strategy.md)). It wires the **table floor cycle** (seat,
//! clean) and the **order line** (add, fire); the bill and shift families follow the identical shape.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};

use pos_core::inventory::StockProjection;
use pos_proto::TableState;
use pos_proto::ids::{
    BillId, DeviceId, MenuItemId, OrderId, OrderLineId, PackageVersionId, ShiftId, TableId,
};
use pos_proto::money::Money;
use pos_proto::time::{BusinessDate, Timestamp};

use crate::auth::Lockout;
use crate::clock::SystemClock;
use crate::fanout::Fanout;
use crate::idgen::EdgeIdGenerator;
use crate::lease_state::CurrentStanding;
use crate::line_notes::LineNotes;
use crate::receipt::ReceiptAuthority;
use crate::sntp::ClockStatus;
use crate::sync_status::SyncStatus;

mod authority;
mod bills;
mod composition;
mod config_wake;
mod custom_data;
mod device_reads;
mod erasures;
mod error;
mod floor;
pub mod flows;
mod kitchen;
mod orders;
mod package;
mod projection;
mod publish;
mod quiet;
mod receipt_fields;
mod record_slip;
mod records;
mod requests;
mod roster;
mod session;
mod shifts;
mod turn;
mod views;

pub use bills::{
    CardAsk, CardOutcome, CardRefusal, CardResolution, CheckPrinted, CorrectionRequested,
    DiscountAsked, ParkedCard, PaymentTaken, TakenPayment, VoidedBill,
};
pub use config_wake::{ConfigDelivery, ConfigWakeReport, ConfigWakeStanding, WAKE_SAMPLES_MAX};
pub use custom_data::{CONSENT_FIELD_PREFIX, CustomDataView};
pub use device_reads::{DEVICE_READS_MAX, DeviceRead, DeviceReads};
pub use error::{AppError, Approval};
pub use orders::{Recipient, TabLabel, WeighFrom};
pub use package::{PackageRefusal, PackageStanding, RefusedPackage};
pub use receipt_fields::{PersonalOnPaper, PrintedField, PrintedObjects, PrintedValue};
pub use record_slip::{FRESH_SLIPS_MAX, RecordSlipCopy};
pub(crate) use records::fee_records;
pub use records::fee_records_in;
use records::{
    BillRecord, LineRecord, LiveSnapshot, OrderOrigin, OrderSnapshot, PaidBill, SettleDrawer,
    SettledReceipt, ShiftRecord, StaffDecision, StaffStanding, another_till, is_till,
};
pub use requests::{AskedFor, NewRequest, REQUEST_SECRET_BYTES, Received};
pub use roster::{RoleIds, StaffAuth, StaffRoster, StoreIdentity};
pub use session::EdgeSession;
pub use views::{
    BillCheckView, BillView, BumpView, BuyerDetails, CashMovement, ChannelLine, ClosedDrawers,
    CombinedReport, CounterOrderLine, CounterOrderOpened, CounterOrderView, DrawerFigures,
    DrawerView, DrawersView, FiredLine, HandoverSlip, InAppTotal, IssuedInvoiceRef, LineDraft,
    LineView, LiveOrderLine, LiveOrderView, MAX_SETTLED_LISTED, OrderLineChoice, OrderRecording,
    PreBill, RecallView, ReceiptCopy, ReceiptLine, SettledBillView, SettledVoidView, ShiftHeader,
    ShiftReport, ShiftView, ShiftX, StoreX, TabView, TableView, Takings, TenderTotals, TillScope,
    TransferView, WaitingLine, XFigures,
};

/// Milliseconds in a day, for turning a retention period in days into a cutoff instant. No leap
/// seconds and no daylight saving: a retention window is a duration, not a calendar walk, and being
/// an hour out twice a year on a 365-day window changes nothing anyone can observe.
const MILLISECONDS_PER_DAY: i64 = 24 * 60 * 60 * 1_000;

/// The range a store's [`EdgeSession::event_log_days`] may take
/// ([ADR-0145](../../../../docs/adr/0145-the-edge-keeps-events-until-synced-and-n-days-old.md)): the
/// one the cloud refuses a publish outside, from the `retention` node's own type
/// ([`pos_proto::retention`]). The edge ignores a value outside it that arrives anyway, keeping what
/// it had.
pub use pos_proto::retention::EVENT_LOG_DAYS;

/// The order type and the sale source an order recorded on its opening, either absent
/// ([ADR-0260](../../../../docs/adr/0260-order-types-and-sale-sources-are-published-lists.md)).
type SaleTokens = (
    Option<pos_proto::sale_channel::SaleToken>,
    Option<pos_proto::sale_channel::SaleToken>,
);

/// The in-memory projection: the current state of each aggregate, folded from the event log.
///
/// Durable truth is the event log in the store; this is a cache rebuilt at boot and updated as
/// decisions apply, so a screen is answered without replaying events per request. This slice tracks
/// tables, the order each table holds, and each line's state; the bill and shift aggregates join it
/// as their flows land.
///
/// It holds the orders still open and those that ended in the last two days
/// ([`Self::forget_ended`]), so it does not grow with every order the store has sold.
#[derive(Debug, Default)]
struct Projection {
    tables: HashMap<TableId, TableState>,
    table_orders: HashMap<TableId, OrderId>,
    lines: HashMap<OrderLineId, LineRecord>,
    /// The channel each order came in on (roadmap **B1.2**), so a bill is taxed at the rate its own
    /// order came in on rather than at whatever [`EdgeSession::sales_channel`] happens to be
    /// store-wide. A session-wide channel is a store-wide constant, so a store serving more than one
    /// channel taxed **every** order at the session's rate: a takeaway order settled on a store
    /// whose session said dine-in got dine-in tax, and the only symptom was a wrong figure on a
    /// receipt. `sales.order.opened` has carried a `channel` since P5; nothing read it back, because
    /// there was nowhere to read it into.
    ///
    /// The value is `Option` because the channel is not always knowable: an `UNSPECIFIED` or
    /// unrecognised token from a newer sender records as `None`, and the caller falls back to the
    /// session channel rather than guessing a variant and taxing a bill at a rate nobody chose.
    ///
    /// The guest count `sales.order.opened` also carries is kept apart, in [`Self::guest_counts`].
    orders: HashMap<OrderId, OrderOrigin>,
    /// The guest count each open order recorded when it opened, where one was given: the fact a
    /// package's "guest count first" guard reads ([ADR-0192](../../../../docs/adr/0192-a-flow-is-a-graph-of-steps-the-edge-re-checks.md)
    /// decision 4). Folded from `sales.order.opened`, dropped when the order closes.
    guest_counts: HashMap<OrderId, u16>,
    /// The package version each open order opened under, where it opened under one: its flows and
    /// guards are that version's until it closes (ADR-0192 decision 5). Dropped when it closes.
    package_versions: HashMap<OrderId, PackageVersionId>,
    /// The catalogue act that opened each open order, where one did: an order entered a flow its
    /// opening act starts ([ADR-0244](../../../../docs/adr/0244-a-flows-guards-apply-to-the-orders-it-governs.md)).
    /// Folded from `sales.order.opened`, dropped when the order closes.
    opening_acts: HashMap<OrderId, pos_proto::ActionKey>,
    /// The subject each open delivery order names as its recipient
    /// ([ADR-0215](../../../../docs/adr/0215-a-delivery-order-names-its-vendor.md) decision 3): the
    /// id only, which the delivery slip reads the record by. Dropped when the order closes.
    recipients: HashMap<OrderId, pos_proto::ids::SubjectId>,
    /// The vendor each open delivery order came through (ADR-0215 decision 1): what decides,
    /// against the `vendors` node, whether it waits for staff and which vendor is answered.
    /// Dropped when the order closes.
    order_vendors: HashMap<OrderId, pos_proto::ids::VendorId>,
    /// The order type and sale source each open order recorded on its opening
    /// ([ADR-0260](../../../../docs/adr/0260-order-types-and-sale-sources-are-published-lists.md)
    /// decision 4), which its bills are reported by. Dropped when the order closes.
    order_tokens: HashMap<OrderId, SaleTokens>,
    /// Each open order from outside the store whose quoted price differed from the store's menu
    /// past its vendor's tolerance ([ADR-0248](../../../../docs/adr/0248-a-delivery-order-is-priced-paid-and-reconciled-as-the-app-sold-it.md)
    /// decision 1), for the till to flag. Kept while the edge runs: the intake record keeps it for
    /// good. Dropped when the order settles, closes or is refused.
    price_flagged: HashSet<OrderId>,
    /// The number of each open bar tab
    /// ([ADR-0221](../../../../docs/adr/0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md)),
    /// folded from `sales.order.opened`. Dropped when the tab settles, closes or is refused, so it
    /// holds no more than the store's open orders.
    tabs: HashMap<OrderId, u64>,
    /// Who opened each open order, from its `sales.order.opened` envelope: what keeps a kiosk to
    /// the orders it opened itself
    /// ([ADR-0224](../../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 4).
    /// Dropped as [`Self::tabs`] is, so it holds no more than the store's open orders.
    openers: HashMap<OrderId, pos_proto::ids::EmployeeId>,
    /// The orders a member of staff has confirmed or refused
    /// ([ADR-0116](../../../../docs/adr/0116-the-qr-hold-is-derived-and-it-gates-firing.md)), folded
    /// from `sales.order.confirmed_by_staff` and `sales.order.rejected_by_staff`.
    ///
    /// This is the *only* mutable part of the hold, and it is append-only: an order enters the map
    /// once and never leaves it. The hold itself is not stored — it is derived from this map, the
    /// order's origin, and the live `qr` policy, so turning the policy off releases every held
    /// order at once instead of leaving a stored flag to be cleared one order at a time. A stored
    /// boolean is how the reported answer and the enforced answer drifted apart before.
    staff_decisions: HashMap<OrderId, StaffDecision>,
    /// Orders that ended owing nothing (`sales.order.closed`): a table released with nothing sold
    /// on it (ADR-0163), and a guest order staff refused. A closed order is not live, whatever lines
    /// it still names. A guest's order that joined the table's (`sales.table.merged`, ADR-0160
    /// item 2) ends here too: its lines are owed on the order they joined.
    closed_orders: HashSet<OrderId>,
    /// Each settled bill's receipt as the settle recorded it, for printing a copy (ADR-0164). Folded
    /// from the log like the rest, so it holds what the log holds and no more.
    settled: HashMap<BillId, SettledReceipt>,
    /// The last number issued under each e-invoice symbol, and the bills an invoice was issued for
    /// (ADR-0225), folded from `fiscal.invoice.issued`. A store numbers under one symbol a year.
    invoices: projection::Invoices,
    /// What each bill's tenders put on it and the shift its settle was stamped with (ADR-0184), so
    /// a void after payment gives back what was taken. Folded from the log, as `settled` is.
    paid: HashMap<BillId, PaidBill>,
    /// The shifts of the drawers each bill that is still open took a payment into
    /// ([ADR-0220](../../../../docs/adr/0220-a-bill-takes-its-payments-one-at-a-time.md) decision
    /// 5), so none of them closes under it. Dropped when the bill settles or is voided.
    part_paid: HashMap<BillId, Vec<ShiftId>>,
    /// The payments each bill that is still open has taken, for every till's read (ADR-0220
    /// decision 3). Dropped with `part_paid`, so it holds no more bills than are open.
    taken: HashMap<BillId, Vec<TakenPayment>>,
    /// The card attempt each open bill is parked on, its outcome unknown (ADR-0230 decision 2):
    /// one at most per bill, since a parked bill takes nothing else. Dropped with `taken`.
    parked_cards: HashMap<BillId, Vec<ParkedCard>>,
    /// The card attempts the terminal is being asked about now, which no replay makes (ADR-0353).
    asked_cards: bills::AskedCards,
    /// What firing has consumed, folded from each fire's `stock_movements` (§8).
    ///
    /// Until roadmap B1.1 those movements were computed by `decide_line` and **thrown away**, so
    /// the one place §8's arithmetic ran had no reader at all. They land here now.
    ///
    /// It is a running consumption total, not yet an inventory: nothing seeds it with what the
    /// store actually received, so on-hand reads negative until the flagged goods-in/stocktake
    /// slice lands. That is deliberate and safe — [`EdgeSession::item_sellable`] is the auto-86
    /// decision and it has no production caller, so nothing 86s a trading store's menu from these
    /// figures. What the fold buys today is that the consumption is real and testable rather than
    /// discarded, and that goods-in has something to seed.
    stock: StockProjection,
    bills: HashMap<BillId, BillRecord>,
    /// Every bill each order has had, oldest first, so a second bill on one order is refused
    /// (ADR-0093). See [`Projection::bill_for_order`] for why this has to be explicit.
    ///
    /// A list, because one order can have several: the parts of a split, the bill a cashier opens
    /// again after voiding the wrong one (ADR-0128). This was a single pointer to the last bill
    /// opened, and nothing moved it when that bill was voided, merged away, or settled while a
    /// sibling part still owed. That stranded a table whose bill was voided, refused every split
    /// part's settle after the first, and kept a paid order on the live list after a merge.
    order_bill_ids: HashMap<OrderId, Vec<BillId>>,
    /// The last check printed for each order that still owes, and for each part of a split bill
    /// (ADR-0218 decision 2), folded from `billing.check.printed`. Dropped when the order closes or
    /// is paid in full, so it holds at most one entry per open order and part.
    checks: HashMap<(OrderId, Option<BillId>), projection::CheckMark>,
    shifts: HashMap<ShiftId, ShiftRecord>,
    /// The shift each drawer has trading or counted: the store's one drawer under `None`, a till's
    /// under its `TERMINAL` entry's id (ADR-0167 decision 2). Cash lands on a drawer's shift, and
    /// every event minted while the store's is open carries its id. A drawer leaves when its shift
    /// closes, so this holds at most one entry per drawer the store keeps.
    open_shifts: HashMap<Option<DeviceId>, ShiftId>,
    /// The shift each drawer closed last, which a handover may take over (ADR-0187 decision 2). One
    /// entry a drawer, as `open_shifts`.
    last_closed: HashMap<Option<DeviceId>, ShiftId>,
    /// The lines a station has bumped (marked prepared, `kitchen.ticket.bumped`). Tracked apart from
    /// [`OrderLineState`] because a bump is orthogonal to the line's order state (a fired line is
    /// still "fired" once made); this is what lets a second KDS agree that a ticket is done.
    ///
    /// Each with the time of its bump, which a recall names (ADR-0364 decision 5). A line bumped
    /// again while it is here keeps its first time.
    bumped_lines: HashMap<OrderLineId, Timestamp>,
    /// The latest bumps, oldest first, so the kitchen read finds the paid orders whose bump can
    /// still be recalled without walking every bump (ADR-0364 decision 7). Cut to the longest time a
    /// store may set and to `MAX_RECENT_BUMPS`; a recalled or repeated bump may leave
    /// an entry, which `bumped_lines` then disagrees with.
    recent_bumps: VecDeque<(Timestamp, OrderLineId)>,
    /// The orders a delivery vendor was told are ready and that were then recalled: it is not told
    /// again, and their ticket says so (ADR-0364 decision 10). Few: only such an order enters.
    told_ready: HashSet<OrderId>,
    /// The items staff have marked sold out (86) at this store, until somebody restores them
    /// (`inventory.item.sold_out`, `inventory.item.restored`). An in-store override on top of the
    /// published menu's own availability: the kitchen runs out mid-service, and the console is not
    /// where anybody is standing. Folded from the log, so a restart keeps them. Bounded by the
    /// menu: only an item on it can be marked, and one a later publish drops keeps its mark,
    /// harmlessly, until it is back on the menu to be restored.
    sold_out: HashSet<MenuItemId>,
    /// Each order's lines, in id order: the index every order-scoped read walks.
    ///
    /// Until it existed those reads filtered `lines` — every line the store had sold since it was
    /// installed — so a store got slower with age, and did it holding the lock every sale takes. At
    /// thirty thousand settled orders `GET /api/orders/live` took ~60 ms and an add-line from a
    /// second device waited behind it for as long (finding F2). Written by [`Self::add_line`], and
    /// by [`Self::merge_order`], the one way a line changes order, which moves it here and on its
    /// record together.
    ///
    /// Id order rather than insertion order because every reader sorted by id — the bill's rounding
    /// residual and the receipt's row order depend on it — and the two differ after a restart whose
    /// clock stepped back.
    order_lines: HashMap<OrderId, Vec<OrderLineId>>,
    /// The orders still owing money — [`Self::open_orders`]'s rule, held exactly rather than
    /// recomputed by a scan: at least one line, no bill or a bill that has not settled, not
    /// refused by staff, and not ended by a bill voided after payment (ADR-0184).
    ///
    /// Recomputed for one order by [`Self::refresh_live`] whenever an input to that rule changes —
    /// a line added, a bill opened, a bill's state moved, a staff decision — and never simply
    /// inserted on the first line and removed on settle: voiding an order's only bill before it is
    /// paid puts it back, so an order can leave the set and come back. Voiding it after payment
    /// does not: that sale has ended, and its correction is a new one.
    live: BTreeSet<OrderId>,
    /// Paid orders without a table whose kitchen is not done: at least one fired line no station
    /// has bumped ([ADR-0161](../../../../docs/adr/0161-a-paid-order-without-a-table-stays-on-the-kitchen-board-until-it-is-done.md)).
    /// Each maps to its newest such line's fire time, which dates it for the end of the day.
    ///
    /// Kept by [`Self::refresh_live`] from the same inputs as `live`, and from a fire, a void and
    /// a bump, so no read scans for it. Bounded by [`MAX_COOKING`], and cut to the current
    /// business day by [`Edge::kitchen_orders`].
    cooking: BTreeMap<OrderId, Timestamp>,
    /// Each object's and each custom record's non-personal custom values and the subject holding
    /// its personal ones (ADR-0194 decision 3), folded from `data.custom_field.set` and
    /// `data.custom_record.changed`. Bounded by its own limits.
    custom: projection::CustomData,
}

/// The most paid orders the kitchen board holds waiting for a bump.
///
/// A store with no kitchen display never bumps, and nothing else would ever empty
/// [`Projection::cooking`]; past this the orders fired longest ago are dropped. A kitchen that
/// really has a thousand paid orders waiting has a bigger problem than its board.
const MAX_COOKING: usize = 1_024;

/// The edge application: the store, the session, and the loop that ties them to `pos-core`.
#[derive(Debug)]
pub struct Edge<S> {
    store: S,
    identity: StoreIdentity,
    /// The live session (menu, tax table, capabilities, locale) an inbound `OrderIn` reprices from
    /// and every command reads. Behind an `RwLock<Arc<…>>` so the config-pull loop
    /// (`pos_edge::config_client`, ADR-0033/ADR-0039) can swap in a rebuilt session while the store is
    /// trading: a reader takes a cheap `Arc` snapshot ([`Edge::session`]) that is coherent for the
    /// duration of its command even if a swap lands mid-flight.
    session_cell: RwLock<Arc<EdgeSession>>,
    clock: SystemClock,
    ids: Mutex<EdgeIdGenerator<SystemClock>>,
    fanout: Fanout,
    projection: Mutex<Projection>,
    /// The package versions open orders still reference, at most four, with their guards compiled
    /// ([ADR-0192](../../../../docs/adr/0192-a-flow-is-a-graph-of-steps-the-edge-re-checks.md)
    /// decision 5). Not folded from events: a version's content comes with the session, so after a
    /// restart an order on an older version is checked under the current one.
    packages: Mutex<flows::Retained>,
    /// The gapless receipt-number authority a settle allocates from (ADR-0025). Injected rather than
    /// derived from `S`, so the one loop runs over the real SQLite store and over the fakes alike.
    receipts: Arc<dyn ReceiptAuthority>,
    /// Whether a replacement machine has taken this store
    /// ([ADR-0123](../../../../docs/adr/0123-a-superseded-box-opens-nothing-new.md)).
    ///
    /// Owned here and lent as one `Arc`, so the config-pull loop that decides it, the four commands
    /// that refuse on it and the response header that reports it are all reading the same value.
    /// `Active` until a pull says otherwise, which is every box that has never been issued a lease.
    standing: Arc<CurrentStanding>,
    /// What the status bar says about the cloud link and the outbox
    /// ([ADR-0137](../../../../docs/adr/0137-a-deep-outbox-warns-and-never-refuses.md)). Written by the
    /// outbox drain and the heartbeat, read by `GET /api/sync`.
    sync: SyncStatus,
    /// What the SNTP probe last measured of this box's own clock (roadmap-v3 PF4,
    /// [`crate::sntp`]). Written by the probe loop `main` starts, read by `GET /api/sync`; a
    /// composition that starts no loop — a test, the on-fakes example — reports it unmeasured.
    clock_status: ClockStatus,
    /// The guest notes of the lines still open, held in memory and nowhere else
    /// ([ADR-0157](../../../../docs/adr/0157-a-guest-note-lives-in-the-stores-memory-for-the-service.md)).
    ///
    /// Beside the projection rather than inside it, because the projection is rebuilt from the log
    /// and a note is precisely what the log does not hold. Locked on its own and never while the
    /// projection's lock is held.
    notes: Mutex<LineNotes>,
    /// Consecutive wrong PINs per person
    /// ([ADR-0030](../../../../docs/adr/0030-pairing-and-offline-auth.md)), shared by the sign-in route
    /// and every manager approval, so a PIN the sign-in screen would have locked cannot be guessed
    /// at an approval prompt instead. Owned here and lent to the sign-in route as one `Arc`.
    pin_lockout: Arc<Lockout>,
    /// The last configuration document refused for its package, written by the config-pull loop
    /// and read by the heartbeat and `GET /api/package` (ADR-0189 decision 6).
    package: PackageStanding,
    /// How configuration reaches the store and how fast (ADR-0195).
    config_wake: ConfigWakeStanding,
    /// Which package version each paired till last read (B7.3), for the heartbeat.
    device_reads: DeviceReads,
    /// The tenant's translation grid, pulled whole beside the configuration (ADR-0043). Empty until
    /// a pull or the copy kept on disk lands.
    labels: RwLock<Arc<crate::labels::LabelGrid>>,
    /// The record each person last saved, whose first slip is the save's own (ADR-0207 decision 5).
    fresh_slips: Mutex<record_slip::FreshSlips>,
    /// The keyed requests being carried out, and the secret they are hashed under (ADR-0354).
    requests: requests::Requests,
    /// Whose turn it is to write: one command at a time (ADR-0346).
    turns: turn::Turns,
    /// The latest this binary's country lets an e-invoice be issued after its sale (ADR-0229
    /// decision 2), which every schedule is clamped to. `None` until [`Edge::limit_invoice_issue`].
    issue_limit: RwLock<Option<pos_proto::einvoice::IssueLimit>>,
    /// The scale beside the till (ADR-0223), read for a weighed line. One that never answers
    /// until a composition gives the edge one with [`Edge::with_scale`].
    scale: Arc<dyn orders::DynScale>,
    /// The card terminal the edge takes a card through
    /// ([ADR-0230](../../../../docs/adr/0230-a-card-is-taken-through-the-terminal-port-and-an-unknown-result-parks-the-bill.md)),
    /// or none, where a card is recorded by hand. Given by [`Edge::with_card_terminal`].
    card_terminal: Option<bills::CardTerminal>,
    /// Whether this binary's country pack forbids a weight typed by hand (ADR-0223 decision 3):
    /// the law, which holds whatever the store's `weighing.manual_entry` says, even a value set
    /// before the store's country was known. Set once at start by [`Edge::forbid_manual_weight`].
    manual_weight_forbidden: std::sync::atomic::AtomicBool,
    /// Whether this binary's country requires a receipt's modifier rows, and if so whether it also
    /// forbids `RECEIPT_MODIFIER_ROWS_OPTIONAL` ([ADR-0298](../../../../docs/adr/0298-the-receipts-modifier-rows-and-the-e-invoices-combo-rows-are-settings-until-legal-answers.md)
    /// decision 1): `None` where it does not require them. Set once at start by
    /// [`Edge::require_modifier_rows`].
    modifier_rows_law: RwLock<Option<bool>>,
}

/// What [`Edge::open_inbound_order`] opened, and the one acceptance fact the caller must not work
/// out for itself.
///
/// `awaiting_staff_confirmation` is carried here rather than recomputed by the caller because it
/// depends on the store's `qr` guardrail, which the config-pull loop can replace at any moment: two
/// readers of two snapshots can disagree, and when they do, one of them has already been written to
/// a durable ledger row that every later replay of the same reference answers from.
#[derive(Debug, Clone, Copy)]
pub struct InboundOrderOpened {
    /// The order that opened.
    pub order_id: OrderId,
    /// The trading day it opened on.
    pub business_date: BusinessDate,
    /// Whether it waits for a member of staff before the kitchen sees it — the same value written
    /// to the idempotency ledger row in the order's own transaction.
    pub awaiting_staff_confirmation: bool,
    /// What the order's bill will open at, tax and fees included (ADR-0248 decision 4), or `None`
    /// where it cannot be told (a channel this build does not know, a class with no rate).
    pub total: Option<Money>,
}

/// What [`Edge::open_inbound_order`] needs to write the idempotency ledger row in the order's own
/// transaction ([ADR-0064](../../../../docs/adr/0064-edge-order-in.md)): the caller's key and the two
/// acceptance facts the order itself does not carry. `order_id`, `business_date` and
/// `awaiting_staff_confirmation` are the order's own and are filled in by `open_inbound_order`,
/// which answers the last of those through [`EdgeSession::holds_for_staff_confirmation`] and hands
/// it back in [`InboundOrderOpened`] so the acceptance cannot contradict the row; the
/// `queue_number` is reconstructed on a repeat, never stored.
#[derive(Debug, Clone, Copy)]
pub struct IntakeIntent<'a> {
    /// The channel's wire token — the first half of the idempotency key.
    pub sales_channel: &'a str,
    /// The caller's own reference — the second half of the idempotency key.
    pub external_reference: &'a str,
    /// The accepted total, tax and fees included: what the order's bill opens at
    /// ([ADR-0248](../../../../docs/adr/0248-a-delivery-order-is-priced-paid-and-reconciled-as-the-app-sold-it.md)
    /// decision 4). The caller's sum of the lines stands only where that cannot be told.
    pub total: Money,
    /// Whether any line's caller-quoted price differed from the store's.
    pub repriced: bool,
    /// The vendor a delivery order came through, which `sales.order.opened` records
    /// ([ADR-0215](../../../../docs/adr/0215-a-delivery-order-names-its-vendor.md) decision 1).
    pub vendor_id: Option<pos_proto::ids::VendorId>,
    /// The person a delivery order goes to, which `sales.order.opened` names by id only
    /// ([ADR-0215](../../../../docs/adr/0215-a-delivery-order-names-its-vendor.md) decision 3).
    pub subject_id: Option<pos_proto::ids::SubjectId>,
    /// That person's record as the cloud kept it, written to the store's subject store in the
    /// order's own transaction; never in an event or a log.
    pub recipient: Option<&'a pos_ports::subject_store::SubjectRecord>,
    /// The price list the lines were priced from, as the caller's snapshot decided it with
    /// [`EdgeSession::pricing_for_order`], which each line's `sales.order_line.added` records
    /// ([ADR-0302](../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
    /// decision 4); `None` for the channel's own prices.
    pub price_list_code: Option<&'a pos_proto::menu::PriceListCode>,
    /// The session snapshot the caller priced the lines on. The order is decided on it — whether
    /// it waits for staff or joins a table, and how each combo line splits — so a config pull
    /// between pricing and opening cannot record a split that is not the price's (ADR-0302
    /// decision 4). `None` decides on the edge's current session.
    pub priced_on: Option<&'a EdgeSession>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Edge, EdgeSession, LineDraft, StoreIdentity};
    use crate::receipt::InMemoryReceipts;
    use pos_core::billing::Payment;
    use pos_core::decision::Actor;
    use pos_fakes::FakeStore;
    use pos_proto::ids::{DeviceId, EmployeeId, MenuItemId, OrderId, StoreId};
    use pos_proto::menu::MenuCatalog;
    use pos_proto::money::{CurrencyCode, Money, Ratio};
    use pos_proto::quantity::Quantity;
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;
    use pos_proto::{Open, PaymentMethod, SalesChannel};

    pub(in crate::app) fn identity() -> StoreIdentity {
        StoreIdentity::for_store(StoreId::new(Ulid::from_u128(3)))
    }

    pub(in crate::app) fn actor() -> Actor {
        Actor {
            employee_id: EmployeeId::new(Ulid::from_u128(10)),
            device_id: DeviceId::new(Ulid::from_u128(20)),
        }
    }

    pub(in crate::app) fn edge() -> Edge<FakeStore> {
        Edge::new(
            FakeStore::default(),
            identity(),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seeds")
    }

    pub(in crate::app) fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    /// An edge whose store has published its menu, so an item's name resolves.
    ///
    /// `EdgeSession::bootstrap()` carries an **empty** catalogue on purpose — a store sells nothing
    /// to an inbound channel until the cloud publishes one — so a test that wants a name has to
    /// publish one, exactly as a store does.
    pub(in crate::app) fn edge_with_menu() -> Edge<FakeStore> {
        let menu = MenuCatalog::new().with(pos_proto::menu::MenuEntry::new(
            MenuItemId::new(Ulid::from_u128(500)),
            DisplayName::new("Margherita"),
            vnd(150_000),
            EdgeSession::standard_tax_class(),
        ));
        Edge::new(
            FakeStore::default(),
            identity(),
            EdgeSession::bootstrap().with_menu(menu),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seeds")
    }

    pub(in crate::app) fn a_line() -> LineDraft {
        LineDraft {
            menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
            display_name: DisplayName::new("Margherita"),
            quantity: Quantity::ONE,
            unit_price: vnd(150_000),
            line_total: vnd(150_000),
            tax_class_id: EdgeSession::standard_tax_class(),
            tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
            seat: None,
            course_id: None,
            modifier_menu_item_ids: Vec::new(),
            note_present: false,
        }
    }

    /// One already-priced line, in the shape the intake path hands to
    /// [`Edge::open_inbound_order`] — priced by the store, not by the caller.
    fn a_priced_line() -> pos_core::menu::PricedLine {
        pos_core::menu::PricedLine {
            menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
            display_name: DisplayName::new("Margherita"),
            quantity: Quantity::ONE,
            unit_price: vnd(150_000),
            line_total: vnd(150_000),
            tax_class_id: EdgeSession::standard_tax_class(),
            tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
            modifier_menu_item_ids: Vec::new(),
            modifier_display_names: Vec::new(),
            repriced: false,
            modifier_choices: Vec::new(),
        }
    }

    /// Opens a tableless counter order the way a relayed takeaway order arrives: no table, no
    /// signed-in employee, the box's own device id (ADR-0064).
    pub(in crate::app) async fn a_counter_order(edge: &Edge<FakeStore>) -> OrderId {
        edge.open_inbound_order(
            actor().device_id,
            Open::from_known(SalesChannel::Takeaway),
            None,
            &[(a_priced_line(), None)],
            None,
        )
        .await
        .expect("a counter order opens with no table")
        .order_id
    }

    pub(in crate::app) fn cash(minor: i64) -> Payment {
        Payment {
            method: PaymentMethod::Cash,
            tendered: vnd(minor),
            applied_to_bill: vnd(minor),
            tip: vnd(0),
        }
    }
}
