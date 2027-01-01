// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The menu read route (roadmap-v3 slice E5,
//! [ADR-0063](../../../../docs/adr/0063-store-menu-catalog.md)).
//!
//! `GET /api/menu` serves the store's **own** price book from the live
//! [`EdgeSession`](crate::app::EdgeSession) the config-pull rebuilds — the same catalogue an inbound
//! order is repriced against ([ADR-0064](../../../../docs/adr/0064-edge-order-in.md)). Until this route
//! the in-store UI carried a hardcoded list of six pizzas, so publishing a menu from the console
//! changed every channel *except* the till in front of the guest.
//!
//! # The rate comes with the item, and its absence is not a zero
//!
//! A line the till sends carries the tax rate shown to the guest at the moment of the sale, so the
//! route resolves each item's class against the store's rate table for its sales channel and hands
//! the rate over with the price. A class with **no row** yields `None`, never zero:
//! [`TaxRateTable::rate_for`](pos_proto::locale::TaxRateTable::rate_for) is explicit that a missing
//! rate is a configuration error, and quietly charging no tax on an unclassified item is the kind of
//! bug found by an audit rather than a test. The till shows such an item as unsellable instead.
//!
//! # Two store facts ride along with the price book
//!
//! `tips_enabled` and `accepted_tender` are published configuration the till has to obey, and until
//! this route carried them the till obeyed neither. Both were live in the session and read by
//! nobody: the edge refused a tip on a store with the capability off
//! ([`decide_bill`](pos_core::decision::decide_bill)) and refused a method outside
//! `accepted_tender`, but the till had no way to know, so it offered the action and the refusal
//! landed as a `400` in front of the guest. Worse for tips: with no entry field at all, `tip_amount`
//! was zero on every payment a real store took, whatever the capability said.
//!
//! They ride here rather than on a route of their own because they are the same *kind* of fact as a
//! price — published from the console, resolved for this store, refreshed when the price book is —
//! and because the till already reads this route on load, so nothing new has to be called or
//! authorised. `GET /api/session` was the other candidate and is the wrong one: it answers *who is
//! signed in on this device*, which is per-device identity with a per-sign-in lifetime, and hanging
//! store-wide published configuration off it would conflate the two.
//!
//! **Only what has a reader.** The session carries ten capability flags and the till could be handed
//! all of them; the rest would arrive with no reader, which is the failure this repository has
//! shipped repeatedly (`docs/roadmap-v3.md` Cadence). A flag joins this response in the change that
//! consumes it, and B5.3 is where the rest arrive with their gates.
//!
//! `seats_enabled` is the third, and arrived under that rule rather than around it: the seat picker
//! that reads it ships in the same change.
//!
//! `tables_enabled` and `kds_enabled` are the fourth and fifth, and arrive under it too. They are
//! the two flags that decide what the till *is*: `docs/ui-ux.md` §3 says the store profile decides
//! the starting screen and the flow — *"same components, different assembly, not three
//! applications"* — and until these rode here the till had no way to be anything but a
//! table-service application. It landed every store on a floor plan and offered every store a
//! kitchen board, including the ones that have neither.
//!
//! `tip_percents` and `split_ways_max` are published settings rather than flags, and arrived under
//! the same rule: the pay screen's tip row and its even split read them in the changes that added them
//! ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)).
//! So did `walk_in_channel`, which the counter reads to know which book a walk-in is sold from, and
//! `check_before_payment`, which the pay screen reads to refuse a payment the edge would refuse,
//! and `part_payments`, which it reads to offer taking a bill in parts.
//!
//! Empty until the cloud publishes a menu — a store never guesses a price (ADR-0063).
//!
//! # A channel may be named
//!
//! `?channel=SALES_CHANNEL_TAKEAWAY` serves that channel's price book, with its tax rates, as the
//! edge prices an order on it ([`EdgeSession::menu_for`](crate::app::EdgeSession::menu_for)). The
//! counter reads the book of the channel its walk-ins open on this way, so the price on a button is
//! the price the line is charged at. With no channel named the route serves the store's own channel,
//! as it always has.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use pos_core::capability::Capability;
use pos_core::decision::Actor;
use pos_proto::campaign::PublishedSchedule;
use pos_proto::ids::{CourseId, MenuItemId, ModifierGroupId, TaxClassId};
use pos_proto::menu::{
    MenuCourse, MenuEntry, MenuModifierAssignment, MenuModifierGroup, MenuOption,
};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::{SalesChannel, WireEnum as _, locale::TaxRateTable, text::DisplayName};

use crate::app::Edge;
use crate::http::{bad_request, error_response, parse_ulid};
use pos_edge_app::store::EdgeStore;

mod combo;
mod offered;

use offered::{OfferedOrderType, OfferedSource, offered_sources, offered_types};

/// The store's price book, as the in-store UI reads it.
///
/// The capability flags are flat and stay flat. `struct_excessive_bools` is a good lint about
/// *arguments* — four positional bools at a call site is a bug waiting to happen — and this struct
/// is never constructed positionally: it is serialized, and each flag is named on the wire by a
/// field a till reads by name. Grouping them under a `capabilities` object is the shape B5.3 will
/// want when the rest arrive, and it is **not available now**: `tips_enabled` and `seats_enabled`
/// are already published, and `AGENTS.md` §2 forbids removing or renaming a published field —
/// nesting them would do exactly that to every till that has not updated yet (ADR-0111's
/// one-directional version rule is what makes an old device safe, and only while this is additive).
/// When a sixth flag needs a reader, the answer is a *new* nested object beside these, with these
/// deprecated rather than moved.
#[expect(
    clippy::struct_excessive_bools,
    reason = "a serialized response whose fields are named on the wire, and whose published flags \
              cannot be regrouped without removing them — see above"
)]
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct MenuResponse {
    /// The store's currency — every amount below is in it.
    currency: CurrencyCode,
    /// The items, in the order the store published them. Each rate is already resolved for the
    /// channel a walk-in sale arrives on, so the till never picks a channel of its own.
    items: Vec<MenuItemResponse>,
    /// Whether this store takes tips (§10 `Capability::Tips`, authored on the `capabilities` node).
    ///
    /// The till shows no tip entry when this is false, which is the difference between a guest being
    /// offered something the edge will refuse and the action simply not being there.
    tips_enabled: bool,
    /// Whether this store assigns items to seats (§10 `Capability::Seats`, authored on the
    /// `capabilities` node, and **off by default** — most counters have no seats to speak of).
    ///
    /// Joins this response in the change that consumes it, which is the rule this module's header
    /// sets: `seat` has ridden `sales.order_line.added` and `LineDraft` since they were written, the
    /// add route has accepted it all along, and nothing has ever set it — because the till had no way
    /// to know whether the store wanted to be asked.
    seats_enabled: bool,
    /// Whether this store runs table service (§10 `Capability::Tables`, **on** by default).
    ///
    /// The one flag that decides what the till's home screen is. A counter cafe has no floor plan,
    /// and `Capability::PayFirst` is declared incompatible with this one in the capability model's
    /// own validity rules — so a store with it off being shown a room full of tables it does not
    /// have is not a cosmetic problem, it is the till describing a different shop.
    tables_enabled: bool,
    /// Whether fired lines reach a kitchen display (§10 `Capability::Kds`, on by default).
    ///
    /// Rides with `tables_enabled` because it answers the same question about the same screen: a
    /// destination in the status bar that leads to a board this store does not run is an offer the
    /// store cannot honour, which is the same failure `tips_enabled` was added to stop.
    kds_enabled: bool,
    /// The payment methods this store accepts, as their wire names, or `None` when the store
    /// restricts nothing and every method is on ([ADR-0080](../../../docs/adr/0080-channels-and-tender.md)).
    ///
    /// `None` rather than "all seven listed" so the till can tell "no restriction published" from "a
    /// restriction that happens to allow everything" — and so a method added to the enum later is
    /// accepted by an unrestricted store without a config change.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    accepted_tender: Option<Vec<&'static str>>,
    /// The tip keys the pay screen offers, each a whole percentage of the bill, in the order the
    /// store's `tender_keys` node names them: a key set to `0`, or to a percentage an earlier key
    /// offers, is left out
    /// ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    /// decision 2). `[5, 10, 15]` until a store sets its own, and empty when no key is left, which
    /// the till takes as no tip row at all.
    ///
    /// Beside `tips_enabled`, which still decides whether the till asks for a tip at all. A till
    /// older than the field ignores it, and a till reading an edge older than the field offers the
    /// three keys it always did.
    tip_percents: Vec<u8>,
    /// The most guests the pay screen's even split offers, from the store's `tender_keys` node
    /// (ADR-0160 decision 2): it offers every number from two up to this one. `6` until a store sets
    /// its own, at most `12`. A till reading an edge older than the field offers two to six.
    split_ways_max: u8,
    /// The channel the counter opens a walk-in on, from the store's `counter` node (ADR-0160
    /// decision 2): `WALK_IN_CHANNEL_TAKEAWAY` until a store sets its own, `WALK_IN_CHANNEL_DINE_IN`,
    /// or `WALK_IN_CHANNEL_ASK`, where the cashier asks each guest. A value the edge cannot read is
    /// sent as takeaway, the channel it opens such a store's walk-ins on.
    ///
    /// The counter shows a walk-in the book of the channel it opens on. A till older than the field
    /// ignores it, and a till reading an edge older than the field shows the takeaway book, the
    /// channel that edge opens every walk-in on.
    walk_in_channel: &'static str,
    /// The active order types the counter offers on a new order, the store's `default` first, from
    /// its `order_channels` node
    /// ([ADR-0260](../../../../docs/adr/0260-order-types-and-sale-sources-are-published-lists.md)):
    /// the three built-ins until it lists its own. A till older than the field ignores it, and a
    /// till reading an edge older than the field offers eat in and take away as before.
    order_types: Vec<OfferedOrderType>,
    /// The sources the till may record beyond its own, `SALE_SOURCE_POS`: the store's active
    /// custom sources, empty until it lists one.
    sale_sources: Vec<OfferedSource>,
    /// Whether the store takes payment only once a check showing what the bill now comes to has
    /// been printed, from its `billing` node
    /// ([ADR-0218](../../../../docs/adr/0218-a-printed-check-is-an-event-every-till-sees.md)): `false`
    /// until a store turns it on. The pay screen refuses such a payment before it paints, with the
    /// edge's own `CHECK_REQUIRED`; a till reading an edge older than the field takes it as `false`
    /// and the edge still refuses.
    check_before_payment: bool,
    /// How the store stands with its country
    /// ([ADR-0390](../../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)
    /// decision 3): `COUNTRY_ACTING`, `COUNTRY_NOT_CARRIED` where this release has no rules for the
    /// published one, or `COUNTRY_NONE` where none is published and no bill opens. The till says the
    /// last two on every screen.
    country_standing: &'static str,
    /// Whether a manager may ask HQ to correct a paid bill whose e-invoice was issued: `true` under
    /// every `einvoice.invoiced_correction` route but `INVOICED_CORRECTION_HQ_ONLY`, the default
    /// ([ADR-0250](../../../../docs/adr/0250-a-store-learns-a-correction-decision-on-its-einvoice-node.md)
    /// decision 5). The till offers the request only where this says so.
    may_ask_hq_correction: bool,
    /// Which ways the till offers to enter a discount, a `DISCOUNT_ENTRY_*` token from the store's
    /// `billing` node
    /// ([ADR-0314](../../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)
    /// decision 5): `DISCOUNT_ENTRY_AMOUNT_AND_RATE` until a store narrows it. A till reading an edge
    /// older than the field offers an amount only, as before.
    discount_entry: &'static str,
    /// The most milliseconds between two keystrokes of one barcode scan, from the `scan` node
    /// ([ADR-0222](../../../../docs/adr/0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)
    /// decision 2): 50 until a store sets it. A till reading an edge older than the field uses 50.
    scan_keystroke_window_ms: i64,
    /// Whether a weighed item's weight may be typed by hand, from the `weighing` node
    /// ([ADR-0223](../../../../docs/adr/0223-a-weighed-item-is-priced-by-its-weight.md)): `false`
    /// until the store's country pack or the store turns it on, and on a till reading an older edge.
    weighing_manual_entry: bool,
    /// The least net grams a weighed line may carry: 1 until a store sets it.
    weighing_min_grams: u32,
    /// Whether the store sells by barcode (`barcode_enabled`), which turns on the till's scan
    /// listener and its code index (decision 7).
    barcode_enabled: bool,
    /// Whether the store pays first (`pay_first_enabled`): settling an order with no table sends
    /// its unsent lines to the kitchen
    /// ([ADR-0222](../../../../docs/adr/0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)
    /// decision 6), so the till does not ask to send them before payment.
    pay_first_enabled: bool,
    /// Whether the store keeps bar tabs (`tabs_enabled`), which shows the till's tabs list
    /// ([ADR-0221](../../../../docs/adr/0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md)).
    tabs_enabled: bool,
    /// Whether staff may type a guest's label on a tab: tabs on and the store's `tabs.guest_label`
    /// on, which the cloud writes only with a recorded confirmation (ADR-0221 decision 2).
    tab_guest_label: bool,
    /// Whether staff may type a delivery order's recipient: the store's `counter.delivery_recipient`
    /// on (ADR-0265). The till then asks for a name, phone and address on a delivery order, kept on
    /// the store only.
    delivery_recipient: bool,
    /// Whether the store takes a bill in parts, one payment at a time, from its `billing` node
    /// ([ADR-0220](../../../../docs/adr/0220-a-bill-takes-its-payments-one-at-a-time.md)): `true`
    /// until a store turns it off. The pay screen offers its even split only where it is on; a till
    /// reading an edge older than the field offers none, since that edge takes no part payment.
    part_payments: bool,
    /// Every modifier group any item above attaches, listed once
    /// ([ADR-0127](../../../../docs/adr/0127-modifier-groups-reach-the-edge.md)).
    ///
    /// Empty on a store that has published none, which is every store until the console attaches
    /// one — and the till then asks nothing, exactly as it did before this field existed.
    modifier_groups: Vec<ModifierGroupResponse>,
    /// Whether this store groups its lines into courses (§10 `Capability::Courses`, on by default).
    ///
    /// The flag that decides whether the till offers a course control at all. A counter that fires
    /// everything at once has no starters to send, and `POST /api/orders/{id}/fire/{course_id}`
    /// refuses a store with this off — so offering the control there would be an action the edge
    /// will not honour, the same failure `tips_enabled` was added to stop.
    courses_enabled: bool,
    /// The courses any item above goes out on, **in service order**
    /// ([ADR-0130](../../../../docs/adr/0130-a-course-is-something-the-catalog-names.md)).
    ///
    /// Joins this response in the change that consumes it, which is the rule this module's header
    /// sets: the course picker that fires "starters away" is in this change, and the compiled book
    /// has carried these only since the change before it.
    ///
    /// Already sorted, ties broken by id, by the cloud compiler. A till must render them in the
    /// order given and must not sort them again: the sequence is the entity's whole meaning, and a
    /// screen that rebuilt it from a filtered list is how "main" ends up before "starter".
    ///
    /// Empty on a store that has published none, which is every store until the console authors
    /// one — and the till then offers no course control, exactly as it did before this field.
    courses: Vec<CourseResponse>,
}

/// One sellable item, priced and taxed as this store sells it.
#[expect(
    clippy::struct_excessive_bools,
    reason = "a serialized response whose flags are independent facts named on the wire, and whose \
              published ones cannot be regrouped without removing them, as `MenuResponse`'s"
)]
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct MenuItemResponse {
    /// The item's identifier, which a line names.
    menu_item_id: MenuItemId,
    /// The name to show the guest, already in the store's display language.
    display_name: DisplayName,
    /// The store's price per unit.
    unit_price: Money,
    /// The tax class, carried onto the line.
    tax_class_id: TaxClassId,
    /// The rate for that class on this channel, or `None` when the store's table has no row —
    /// a configuration error the till surfaces rather than papers over with zero.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    tax_rate: Option<Ratio>,
    /// The modifier groups the till must ask about before this item is sold
    /// ([ADR-0127](../../../../docs/adr/0127-modifier-groups-reach-the-edge.md)).
    ///
    /// Ids, not copies: the groups themselves are listed once on the response below, because one
    /// "Size" group attached to forty pizzas would otherwise be forty copies of the same rule on
    /// every menu read.
    modifier_group_ids: Vec<ModifierGroupId>,
    /// The course this item goes out on, or absent for an item on none (ADR-0130).
    ///
    /// An id, not a name: the courses are listed once on the response below, for the reason the
    /// modifier groups are. The till reads it to group an order into starters, mains and desserts,
    /// and to know which lines a fire-by-course will send.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    course_id: Option<CourseId>,
    /// Whether the item can be sold right now. An item present but 86'd is shown and refused, not
    /// hidden, so staff can see why it cannot be ordered.
    available: bool,
    /// Whether staff marked it sold out at this store, which `available` already accounts for.
    /// Carried apart so a till can offer to restore it: an item the console published as
    /// unavailable is not the till's to bring back.
    sold_out: bool,
    /// The barcodes a till indexes to resolve a scan without asking the edge
    /// ([ADR-0222](../../../../docs/adr/0222-items-carry-barcodes-and-plus-and-a-counter-can-pay-first.md)
    /// decision 2). Absent where the item has none; the edge still prices the line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    barcodes: Vec<String>,
    /// The PLU a cashier keys for it, one to five digits.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    plu: Option<String>,
    /// The bounds of the price a cashier types for an open-price item (decision 4).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    open_price: Option<pos_proto::item_codes::OpenPrice>,
    /// Whether it is sold by the kilogram, its price per kilogram and its line in net grams
    /// ([ADR-0223](../../../../docs/adr/0223-a-weighed-item-is-priced-by-its-weight.md)): the till
    /// weighs it rather than adding one. `false` on a till reading an edge older than the field.
    sold_by_weight: bool,
    /// Whether it sells as a line of its own. `false` for an item offered only as an option, which
    /// the edge refuses as a line (`ITEM_NOT_SELLABLE`), so the till keeps it off the grid.
    standalone: bool,
    /// This item's own rules for its groups (ADR-0291 decision 4): its minimum and maximum, and the
    /// options it prices or preselects differently. A group not listed keeps its own rule.
    modifier_assignments: Vec<AssignmentResponse>,
    /// The weekly windows it is sold in, in the store's local time
    /// ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
    /// decision 3): a weekday mask (Monday = bit 0) and a half-open span of local minutes that may
    /// wrap past midnight. Absent means always. Outside every window `available` is `false` and the
    /// edge refuses a line for it as `ITEM_NOT_SELLABLE`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    availability: Vec<PublishedSchedule>,
    /// What kind of item it is, an `ITEM_KIND_*` token: `ITEM_KIND_COMBO` for a combo, whose
    /// groups are its slots
    /// ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
    /// Absent for a standard item, and from an edge older than the field.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    kind: Option<String>,
    /// For a combo, the rule for voiding one of its dishes, resolved: the combo's own
    /// `combo_component_void`, else the store's `locale.combo_component_void`, as a
    /// `COMBO_COMPONENT_VOID_*` token that is never `UNSPECIFIED` (ADR-0295 decision 9). A till
    /// offers "void this dish" only under `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT`.
    /// Absent on every item that is not a combo.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    combo_component_void: Option<&'static str>,
}

/// One course, as the till offers it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct CourseResponse {
    /// The course's identifier, which an item above names and a fire-by-course sends.
    course_id: CourseId,
    /// The name to show, already in the store's display language — the same resolution the item's
    /// and the group's names get ([ADR-0074](../../../../docs/adr/0074-localization-and-tax.md)).
    display_name: DisplayName,
    /// Where it falls in the service sequence, ascending.
    ///
    /// Carried as well as pre-sorted, because a screen that filters the list still needs to know the
    /// gaps, and rebuilding the order from position in a filtered list is how one screen disagrees
    /// with another about what comes first.
    sort: i32,
}

/// One modifier group, as the till asks it.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct ModifierGroupResponse {
    /// The group's identifier, which an item above names.
    modifier_group_id: ModifierGroupId,
    /// The name to show, already in the store's display language — the same resolution the item's
    /// own name gets ([ADR-0074](../../../../docs/adr/0074-localization-and-tax.md)).
    display_name: DisplayName,
    /// How many choices a guest must make. **Zero means optional**; the till has no separate
    /// `required` flag to disagree with this number, and neither does the book.
    min_select: u16,
    /// How many choices a guest may make at most.
    max_select: u16,
    /// The items offered as choices. Each is an ordinary item in `items` above, with its own price
    /// — which is how a large pizza costs more than a small one without a second pricing concept.
    member_menu_item_ids: Vec<MenuItemId>,
    /// The options with what belongs to each link, in display order, each priced for this channel
    /// already ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
    /// decision 10). Empty for a group authored before options, whose members price as their items.
    options: Vec<OptionResponse>,
    /// How the chosen options add up: a `GROUP_PRICING_MODE_*` token (`SUM`, `MAX`,
    /// `AVERAGE_ROUND_UP`); `UNSPECIFIED` reads as `SUM`.
    pricing_mode: String,
    /// Each choice is 1/N of one item (half-and-half): the ticket prints "½".
    split: bool,
    /// Preset notes, printed for the kitchen and not on the guest receipt.
    kitchen_only: bool,
}

/// One option of a group, priced for the channel the menu was read for (ADR-0291).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct OptionResponse {
    /// The option's item, named in `items` above.
    menu_item_id: MenuItemId,
    /// What one of it adds, before the group's pricing mode.
    price: Money,
    /// Chosen before anyone taps.
    preselected: bool,
    /// How many of it one line may take.
    max_quantity: u16,
}

impl OptionResponse {
    fn from_option(option: &MenuOption) -> Self {
        Self {
            menu_item_id: option.menu_item_id,
            price: option.price,
            preselected: option.preselected,
            max_quantity: option.max_quantity,
        }
    }
}

/// One item's own rule for one of its groups (ADR-0291 decision 4).
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct AssignmentResponse {
    /// The group.
    modifier_group_id: ModifierGroupId,
    /// The fewest choices on this item.
    min_select: u16,
    /// The most choices on this item.
    max_select: u16,
    /// Options priced or preselected differently on this item, in place of the group's.
    option_overrides: Vec<OptionResponse>,
}

impl AssignmentResponse {
    fn from_assignment(assignment: &MenuModifierAssignment) -> Self {
        Self {
            modifier_group_id: assignment.modifier_group_id,
            min_select: assignment.min_select,
            max_select: assignment.max_select,
            option_overrides: assignment
                .option_overrides
                .iter()
                .map(OptionResponse::from_option)
                .collect(),
        }
    }
}

impl MenuItemResponse {
    /// Prices one catalogue entry for `channel` against the store's rate table, with its name in
    /// `language`, as a course's and a group's are resolved
    /// ([ADR-0074](../../../../docs/adr/0074-localization-and-tax.md)).
    fn from_entry(
        entry: &MenuEntry,
        rates: &TaxRateTable,
        (channel, language): (SalesChannel, &str),
        sold_out: bool,
    ) -> Self {
        let tax_rate = rates
            .rate_for(entry.tax_class_id, channel)
            .map(pos_proto::locale::TaxRate::as_ratio);
        Self {
            menu_item_id: entry.menu_item_id,
            display_name: entry.localized_name(language).clone(),
            unit_price: entry.unit_price,
            tax_class_id: entry.tax_class_id,
            // An item whose class carries no rate cannot be quoted to a guest, so it is not
            // sellable however the catalogue flags it.
            modifier_group_ids: entry.modifier_group_ids.clone(),
            course_id: entry.course_id,
            available: entry.available && tax_rate.is_some() && !sold_out,
            sold_out,
            tax_rate,
            barcodes: entry.codes.barcodes.clone(),
            plu: entry.codes.plu.clone(),
            open_price: entry.codes.open_price,
            sold_by_weight: entry.codes.sold_by_weight(),
            standalone: entry.standalone,
            modifier_assignments: entry
                .modifier_assignments
                .iter()
                .map(AssignmentResponse::from_assignment)
                .collect(),
            availability: entry.availability.clone(),
            kind: combo::kind_of(entry),
            combo_component_void: None, // the route resolves it against the store's setting
        }
    }
}

impl CourseResponse {
    /// One published course, with its name resolved for the store's display language.
    fn from_course(course: &MenuCourse, locale: &str) -> Self {
        Self {
            course_id: course.course_id,
            display_name: course.localized_name(locale).clone(),
            sort: course.sort,
        }
    }
}

impl ModifierGroupResponse {
    /// One published group, with its name resolved for the store's display language.
    fn from_group(group: &MenuModifierGroup, locale: &str) -> Self {
        Self {
            modifier_group_id: group.modifier_group_id,
            display_name: group.localized_name(locale).clone(),
            min_select: group.min_select,
            max_select: group.max_select,
            member_menu_item_ids: group.member_menu_item_ids.clone(),
            options: group
                .options
                .iter()
                .map(OptionResponse::from_option)
                .collect(),
            pricing_mode: group.pricing_mode.as_wire().to_owned(),
            split: group.split,
            kitchen_only: group.kitchen_only,
        }
    }
}

/// Whose price book the till asks `GET /api/menu` for.
#[derive(Debug, Deserialize)]
pub(crate) struct MenuQuery {
    /// A sales channel's wire token. Read as text and parsed here, so an unknown one is refused
    /// with a sentence rather than the extractor's.
    channel: Option<String>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/menu",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the published menu every till sells from"))),
    params(
        ("If-None-Match" = Option<String>, Header, description = "The ETag of the copy the till holds"),
        ("channel" = Option<String>, Query, description = "A sales channel's wire token. Absent means the store's own channel"),
    ),
    responses(
        (status = 200, body = MenuResponse, description = "The published price book for the channel: its currency, and each item with \
                                      its price, tax and whether it is sold out. \
                                      The ETag tags this body"),
        (status = 304, description = "If-None-Match names the current ETag: nothing changed, and no body is sent"),
        (status = 400, description = "channel is not a sales channel this edge knows, or the query is not one \
                                      this route reads"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed"),
    ),
    tag = "published configuration",
))]
/// `GET /api/menu` — the store's published price book, read from the live session.
pub(crate) async fn menu_catalog<S>(
    State(edge): State<Arc<Edge<S>>>,
    query: Result<Query<MenuQuery>, QueryRejection>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let session = edge.session();
    let named = match query {
        Ok(Query(query)) => query.channel,
        Err(_) => return bad_request("the query string is not one this route reads"),
    };
    let channel = match named.as_deref().map(SalesChannel::from_wire) {
        None => session.sales_channel,
        Some(Some(channel)) if channel != SalesChannel::UNSPECIFIED => channel,
        // Refused, never guessed: the channel sets the price and the tax.
        Some(_) => return bad_request("channel is not a sales channel this edge knows"),
    };
    let menu = session.menu_for(channel);
    let language = session.display_language.clone().unwrap_or_default();
    let items = menu
        .items()
        .iter()
        .map(|entry| {
            let mut item = MenuItemResponse::from_entry(
                entry,
                &session.tax_rates,
                (channel, &language),
                edge.item_sold_out(entry.menu_item_id),
            );
            item.combo_component_void = combo::void_rule(entry, session.combo_component_void);
            // Outside every window it is sold in, it is shown and refused, as an 86'd item is.
            if edge.entry_off_hours(entry, &session.timezone) {
                item.available = false;
            }
            item
        })
        .collect();
    (
        StatusCode::OK,
        Json(MenuResponse {
            currency: session.currency,
            items,
            tips_enabled: session.capabilities.enabled(Capability::Tips),
            seats_enabled: session.capabilities.enabled(Capability::Seats),
            tables_enabled: session.capabilities.enabled(Capability::Tables),
            kds_enabled: session.capabilities.enabled(Capability::Kds),
            accepted_tender: session
                .accepted_tender
                .as_ref()
                .map(|methods| methods.iter().map(|method| method.as_wire()).collect()),
            tip_percents: session.tender_keys.tip_percents(),
            split_ways_max: session.tender_keys.split_ways_max(),
            walk_in_channel: session.counter.walk_in_channel().as_wire(),
            order_types: offered_types(&session.order_channels),
            sale_sources: offered_sources(&session.order_channels),
            check_before_payment: session.billing.check_before_payment(),
            country_standing: session.country_standing().as_wire(),
            may_ask_hq_correction: session.einvoice.invoiced_correction()
                != pos_proto::einvoice::InvoicedCorrection::HqOnly,
            discount_entry: session.billing.discount_entry().as_wire(),
            scan_keystroke_window_ms: session.scan.keystroke_window_ms(),
            weighing_manual_entry: edge.manual_weight_allowed(),
            weighing_min_grams: session.weighing.min_grams(),
            barcode_enabled: session.capabilities.enabled(Capability::Barcode),
            pay_first_enabled: session.capabilities.enabled(Capability::PayFirst),
            tabs_enabled: session.capabilities.enabled(Capability::Tabs),
            tab_guest_label: session.capabilities.enabled(Capability::Tabs)
                && session.tabs.guest_label() == pos_proto::tabs::GuestLabel::On,
            delivery_recipient: session.counter.delivery_recipient()
                == pos_proto::counter::DeliveryRecipient::On,
            part_payments: session.billing.part_payments(),
            // The same resolution the reason-code and QR routes use: the store's language, or the
            // empty string, which every `localized_name` treats as "no translation, use the base".
            modifier_groups: menu
                .modifier_groups()
                .iter()
                .map(|group| ModifierGroupResponse::from_group(group, &language))
                .collect(),
            courses_enabled: session.capabilities.enabled(Capability::Courses),
            // The compiler's order, passed through untouched. Sorting here would be a second place
            // for the service sequence to be decided, and the two would eventually disagree.
            courses: menu
                .courses()
                .iter()
                .map(|course| CourseResponse::from_course(course, &language))
                .collect(),
        }),
    )
        .into_response()
}

/// What marking an item sold out, or restoring it, answers: the item, and whether it is now sold out.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct SoldOutResponse {
    menu_item_id: MenuItemId,
    sold_out: bool,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/menu/{id}/sold-out",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.item.mark_unavailable"))),
    params(
        ("id" = String, Path, description = "The menu item's id, a ULID"),
    ),
    responses(
        (status = 200, body = SoldOutResponse, description = "Sold out at this store: the `menu_item_id`, and `sold_out` true. \
                                      Marking an item already sold out writes nothing"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "menu",
))]
/// `POST /api/menu/{id}/sold-out` — staff mark an item sold out at this store (86), so every device
/// greys it out and the edge refuses a line for it until it is restored.
///
/// [`Edge::mark_item_sold_out`] carries the rules: `sales.item.mark_unavailable`, no PIN, and a
/// second tap on an item already sold out writes nothing.
pub(crate) async fn mark_sold_out<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    set_sold_out(&edge, actor, &id, true).await
}

#[cfg_attr(feature = "openapi", utoipa::path(
    post,
    path = "/api/menu/{id}/restore",
    security(("till_session" = [])),
    extensions(("x-permission" = json!("sales.item.mark_unavailable"))),
    params(
        ("id" = String, Path, description = "The menu item's id, a ULID"),
    ),
    responses(
        (status = 200, body = SoldOutResponse, description = "Back on sale: the `menu_item_id`, and `sold_out` false"),
        (status = 400, description = "The id is not a ULID"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
        (status = 403, description = "Nobody is signed in on this device, or the sign-in lapsed; or this box \
                                      was superseded by a replacement that holds the store's lease \
                                      (`SUPERSEDED`)"),
        (status = 409, description = "Refused: the person lacks the permission, or the record is not in a \
                                      state the command applies to. `pos-error-reason` names which"),
        (status = 503, description = "The store is unavailable, and nothing was recorded"),
        (status = 500, description = "The edge could not apply the command"),
    ),
    tag = "menu",
))]
/// `POST /api/menu/{id}/restore` — staff bring an item they marked sold out back.
pub(crate) async fn restore_item<S>(
    State(edge): State<Arc<Edge<S>>>,
    Extension(actor): Extension<Actor>,
    Path(id): Path<String>,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    set_sold_out(&edge, actor, &id, false).await
}

async fn set_sold_out<S>(edge: &Arc<Edge<S>>, actor: Actor, id: &str, sold_out: bool) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let Some(menu_item_id) = parse_ulid(id).map(MenuItemId::new) else {
        return bad_request("a menu item id is a ULID");
    };
    let outcome = if sold_out {
        edge.mark_item_sold_out(actor, menu_item_id).await
    } else {
        edge.restore_item(actor, menu_item_id).await
    };
    match outcome {
        Ok(()) => Json(SoldOutResponse {
            menu_item_id,
            sold_out,
        })
        .into_response(),
        Err(error) => error_response(&error),
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::SalesChannel;
    use pos_proto::ids::{MenuItemId, TaxClassId};
    use pos_proto::locale::{TaxRate, TaxRateTable};
    use pos_proto::menu::MenuEntry;
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;

    use super::{MenuItemResponse, ModifierGroupResponse};

    fn class() -> TaxClassId {
        TaxClassId::new(Ulid::from_u128(1))
    }

    fn entry(available: bool) -> MenuEntry {
        MenuEntry {
            available,
            ..MenuEntry::new(
                MenuItemId::new(Ulid::from_u128(500)),
                DisplayName::new("Margherita"),
                Money::new(CurrencyCode::VND, 150_000),
                class(),
            )
        }
    }

    #[test]
    fn an_items_rate_comes_from_the_stores_table_for_its_channel() {
        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let priced =
            MenuItemResponse::from_entry(&entry(true), &rates, (SalesChannel::DineIn, ""), false);
        assert!(priced.available);
        assert!(
            priced.tax_rate.is_some(),
            "a classified item carries its rate"
        );
    }

    #[test]
    fn an_unclassified_item_is_not_sellable_rather_than_taxed_at_zero() {
        // The rule this guards: a class with no row is a configuration error, and quoting the guest
        // zero tax on it is the kind of bug an audit finds. The till shows the item and refuses it.
        let priced = MenuItemResponse::from_entry(
            &entry(true),
            &TaxRateTable::new(),
            (SalesChannel::DineIn, ""),
            false,
        );
        assert!(priced.tax_rate.is_none());
        assert!(!priced.available);
    }

    #[test]
    fn a_rate_published_for_another_channel_does_not_price_this_one() {
        let rates = TaxRateTable::new().with(class(), SalesChannel::Qr, TaxRate::from_percent(10));
        let priced =
            MenuItemResponse::from_entry(&entry(true), &rates, (SalesChannel::DineIn, ""), false);
        assert!(priced.tax_rate.is_none());
        assert!(!priced.available);
    }

    #[test]
    fn an_86d_item_stays_unavailable_even_with_a_rate() {
        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let priced =
            MenuItemResponse::from_entry(&entry(false), &rates, (SalesChannel::DineIn, ""), false);
        assert!(priced.tax_rate.is_some(), "the rate is still reported");
        assert!(!priced.available, "an 86'd item is not sellable");
        assert!(
            !priced.sold_out,
            "and it is the console's, not the till's to restore"
        );
    }

    #[test]
    fn an_item_staff_marked_sold_out_is_unavailable_and_says_why() {
        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let priced =
            MenuItemResponse::from_entry(&entry(true), &rates, (SalesChannel::DineIn, ""), true);
        assert!(!priced.available, "a sold-out item is not sellable");
        assert!(priced.sold_out, "and the till can offer to restore it");
    }

    #[test]
    fn an_item_is_named_in_the_stores_language_as_its_course_and_group_are() {
        // The till shows, and a line captures, the name this route sends: the store's language
        // where the item has it, and its default name where it does not or none is set.
        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let mut translated = entry(true);
        translated
            .display_name_translations
            .insert("vi".to_owned(), DisplayName::new("Pizza Margherita kiểu Ý"));
        let name = |language: &str| {
            MenuItemResponse::from_entry(
                &translated,
                &rates,
                (SalesChannel::DineIn, language),
                false,
            )
            .display_name
        };
        assert_eq!(name("vi"), DisplayName::new("Pizza Margherita kiểu Ý"));
        assert_eq!(name("ja"), DisplayName::new("Margherita"));
        assert_eq!(name(""), DisplayName::new("Margherita"));
    }

    #[test]
    fn a_group_carries_its_options_priced_for_the_channel_and_an_item_its_own_rule() {
        use pos_proto::ids::ModifierGroupId;
        use pos_proto::menu::{
            GroupPricingMode, MenuModifierAssignment, MenuModifierGroup, MenuOption,
        };
        use pos_proto::wire_enum::Open;

        let group_id = ModifierGroupId::new(Ulid::from_u128(9));
        let large = MenuItemId::new(Ulid::from_u128(601));
        let option = MenuOption {
            menu_item_id: large,
            price: Money::new(CurrencyCode::VND, 50_000),
            preselected: true,
            max_quantity: 2,
        };
        let mut group =
            MenuModifierGroup::new(group_id, DisplayName::new("Size"), (1, 1), vec![large]);
        group.options = vec![option.clone()];
        group.pricing_mode = Open::from_known(GroupPricingMode::Max);
        group.split = true;
        let served = serde_json::to_value(ModifierGroupResponse::from_group(&group, ""))
            .expect("serialises");
        assert_eq!(served["pricing_mode"], "GROUP_PRICING_MODE_MAX");
        assert_eq!(served["split"], true);
        assert_eq!(served["kitchen_only"], false);
        assert_eq!(served["options"][0]["price"]["amount_minor"], 50_000);
        assert_eq!(served["options"][0]["preselected"], true);
        assert_eq!(served["options"][0]["max_quantity"], 2);

        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let mut pizza = entry(true);
        pizza.modifier_assignments = vec![MenuModifierAssignment {
            modifier_group_id: group_id,
            min_select: 0,
            max_select: 1,
            option_overrides: vec![MenuOption {
                price: Money::new(CurrencyCode::VND, 70_000),
                ..option
            }],
            allocation_weights: Vec::new(),
        }];
        let item = serde_json::to_value(MenuItemResponse::from_entry(
            &pizza,
            &rates,
            (SalesChannel::DineIn, ""),
            false,
        ))
        .expect("serialises");
        assert_eq!(item["standalone"], true);
        assert_eq!(item["modifier_assignments"][0]["min_select"], 0);
        assert_eq!(
            item["modifier_assignments"][0]["option_overrides"][0]["price"]["amount_minor"],
            70_000
        );
    }

    #[test]
    fn an_items_sale_windows_reach_the_till_and_are_absent_without_any() {
        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let plain = serde_json::to_value(MenuItemResponse::from_entry(
            &entry(true),
            &rates,
            (SalesChannel::DineIn, ""),
            false,
        ))
        .expect("serialises");
        assert!(plain.get("availability").is_none());
        let mut breakfast = entry(true);
        breakfast.availability = vec![pos_proto::campaign::PublishedSchedule {
            days: 0b001_1111,
            start_minute: 360,
            end_minute: 660,
        }];
        let served = serde_json::to_value(MenuItemResponse::from_entry(
            &breakfast,
            &rates,
            (SalesChannel::DineIn, ""),
            false,
        ))
        .expect("serialises");
        assert_eq!(served["availability"][0]["days"], 31);
        assert_eq!(served["availability"][0]["start_minute"], 360);
        assert_eq!(served["availability"][0]["end_minute"], 660);
    }
}
