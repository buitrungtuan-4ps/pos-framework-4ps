// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A demo store's configuration document, for `examples/minimal-edge`.
//!
//! Behind the `demo-fixtures` feature, which no shipped binary enables: a real store's roster and
//! price book are authored in the console and synced down
//! ([ADR-0004](../../../docs/adr/0004-cloud-owned-configuration.md),
//! [ADR-0066](../../../docs/adr/0066-cloud-catalog.md),
//! [ADR-0070](../../../docs/adr/0070-people-and-access.md)), so the edge owns neither.
//!
//! # Why this exists
//!
//! [`crate::app::EdgeSession::bootstrap`] seeds an **empty** staff roster and an **empty** price
//! book, which is correct — inventing either would put a fabricated employee or a guessed price on a
//! till that has not synced. But it also meant `just run-edge` could not seat a table: every sign-in
//! was refused, so the paired device never passed the second gate (S0b,
//! [ADR-0084](../../../docs/adr/0084-device-authentication.md)) and every domain route answered
//! `403`. The example that exists to show a contributor the edge working showed a wall.
//!
//! # The seam it uses
//!
//! This module emits a **configuration document**, not a session. The example hands it to
//! [`crate::config_client::session_from_config`] — the same public function a real store's synced
//! config goes through, node for node. There is no second path into the roster and no back door: a
//! fixture that took one would stop proving that the published-config path works, which is the whole
//! value of running the example.

use pos_core::permission::Permission;
use pos_proto::SalesChannel;
use pos_proto::ids::{
    AreaId, CourseId, DeviceId, EmployeeId, MenuItemId, ModifierGroupId, StationId, TableId,
};
use pos_proto::menu::{
    GroupPricingMode, MenuBook, MenuCatalog, MenuCourse, MenuEntry, MenuModifierGroup, MenuOption,
};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use crate::app::EdgeSession;

mod combo;
mod dollars;
mod large_menu;
mod package;
pub use package::custom_data_labels;

/// The badge code the demo store's one employee signs in with.
///
/// A published credential for a store that has no data, listens on loopback and forgets everything
/// on exit. It is printed at start-up rather than left for a reader to find, because a demo whose
/// credential is a scavenger hunt is a demo nobody runs.
///
/// **It carries a letter on purpose.** This was `1001` — four digits — and every browser flow signs
/// in with whatever this const says, so the whole gate typed a badge code that a numeric keypad
/// could enter. A real one need not be: the console's own placeholder for the field reads `e.g.
/// A01`, and a store that stamps `NV01A` on a badge is entering a string. A fixture whose every
/// character is a digit is a fixture that proves the easy half — the same trap the menu prices
/// below describe, in the other half of the till.
pub const DEMO_STAFF_CODE: &str = "A01";

/// The PIN that goes with [`DEMO_STAFF_CODE`].
pub const DEMO_STAFF_PIN: &str = "1234";

/// The manager the `approvals` profile adds ([`approvals`]): a second badge, holding every permission
/// directly, whose code and PIN approve what the demo employee holds only with approval.
pub const DEMO_MANAGER_CODE: &str = "M01";

/// The PIN that goes with [`DEMO_MANAGER_CODE`].
pub const DEMO_MANAGER_PIN: &str = "5678";

/// What the demo employee holds only with a manager's approval on the `approvals` profile: voiding a
/// bill, paid or not, taking more off one than their ceiling allows, and waiving a fee
/// (ADR-0158 decision 4). Taking money off within the ceiling (`billing.discount.apply`) is held
/// directly: it takes no approver, so held only with approval it would hide the discount from the
/// employee altogether.
const WITH_APPROVAL: [&str; 4] = [
    "billing.bill.void",
    "billing.bill.void_settled",
    "billing.discount.override_ceiling",
    "billing.fee.waive",
];

/// The demo employee's discount ceiling on the `approvals` profile, in the store's minor units
/// (20,000₫): a discount up to it goes through alone, and one above it waits for the manager.
const DEMO_DISCOUNT_CEILING_MINOR: i64 = 20_000;

/// The demo store's employee id — the identity every sale in the example is attributed to.
fn demo_employee() -> EmployeeId {
    EmployeeId::new(Ulid::from_u128(2))
}

/// Three items priced on dine-in and on the fallback both, so the takeaway screen sells the same
/// things the floor does ([ADR-0093](../../../docs/adr/0093-takeaway.md)).
///
/// **One of them is deliberately not a round thousand**, and that is a gate decision rather than a
/// menu one. Every price here used to be a multiple of 1,000; add a 10% exclusive rate to any of
/// them, in any combination, at any quantity, and the total is a multiple of 100. Five, ten and
/// fifteen percent of a multiple of 100 are all whole numbers, so the till's tip keys came out whole
/// no matter what a flow bought — and the browser gate could not see a money bug that only shows on
/// a total the arithmetic does not divide. It did not see one: the pay screen computed its tip keys
/// with a float division, and on a bill of 304,733₫ the 5% key was 15,236.65, which the edge's own
/// deserializer refuses. A cashier met that as a generic store error at the settle.
///
/// The iced tea is 39,500₫ so that one item, bought alone, produces 43,450₫ — and five percent of
/// that is 2,172.5. A fixture whose every number divides is a fixture that proves the easy half.
///
/// The bottled water is here for the same kind of reason at the other end of the range: at 9,000₫ it
/// is the only bill small enough that a 1,000₫ cash increment swallows the difference between a 5%
/// and a 15% tip, which is the case the till's tip keys have to stand down on.
///
/// The tax class is [`EdgeSession::standard_tax_class`], the one the bootstrap rate table carries a
/// rate for on every channel — an entry naming any other class would price fine and then refuse to
/// settle, which is a worse first run than no menu at all.
/// Whether this demo store runs table service — `POS_DEMO_PROFILE=counter` says it does not.
///
/// Read here rather than threaded through `config_document`'s signature because it is a property of
/// the *fixture*, not of the caller: `examples/minimal-edge` asks for "the demo store" and the
/// environment says which one, exactly as it says which port to bind.
fn table_service() -> bool {
    !std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("counter"))
}

/// Whether this demo store keeps bar tabs, with a guest's label on — `POS_DEMO_PROFILE=bar`
/// ([ADR-0221](../../../docs/adr/0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md)).
fn bar() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("bar"))
}

/// Tabs and their guest label, on the `bar` profile only, so every other flow runs on a store
/// without tabs. The label is on here, which a real store sets only with its notice confirmed
/// (ADR-0169); a fixture has nobody to confirm it.
fn publish_bar(document: &mut serde_json::Value) {
    if bar()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("tabs_enabled".to_owned(), serde_json::json!(true));
        object.insert(
            "tabs".to_owned(),
            serde_json::json!({ "guest_label": "GUEST_LABEL_ON" }),
        );
    }
}

/// On `POS_DEMO_PROFILE=delivery-recipient` only: the counter offers takeaway and delivery as order
/// types, and a delivery order asks for its recipient
/// ([ADR-0265](../../../docs/adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md)).
/// On here, which a real store sets only with its notice confirmed and the owner's DPIA and legal
/// confirmation; a fixture has nobody to confirm it, and holds fake data only.
fn publish_delivery_recipient(document: &mut serde_json::Value) {
    if !std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("delivery-recipient"))
    {
        return;
    }
    if let Some(object) = document.as_object_mut() {
        object.insert(
            "counter".to_owned(),
            serde_json::json!({
                "delivery_recipient": "DELIVERY_RECIPIENT_ON",
                "delivery_recipient_retention_days": 30,
            }),
        );
        let kind = |token: &str, default: bool| {
            serde_json::json!({
                "order_type": token, "base_order_type": token, "names": {},
                "active": true, "default": default, "applies_to_sources": [],
            })
        };
        object.insert(
            "order_channels".to_owned(),
            serde_json::json!({
                "order_types": [kind("ORDER_TYPE_TAKEAWAY", true), kind("ORDER_TYPE_DELIVERY", false)],
                "sources": [],
            }),
        );
    }
}

/// Whether this demo store has a kiosk — `POS_DEMO_PROFILE=kiosk`
/// ([ADR-0224](../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md)).
fn kiosk() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("kiosk"))
}

/// The terminal the `kiosk` profile makes a kiosk.
const DEMO_KIOSK: u128 = 403;

/// On the `kiosk` profile only: the tills of [`demo_tills`] and a third, `Kiosk`, of class
/// `DEVICE_CLASS_KIOSK`, from which the store derives the kiosk's own record (ADR-0224 decision 4),
/// and no selling without a shift. A device a manager binds to `Kiosk` signs in as it.
fn publish_kiosk(document: &mut serde_json::Value) {
    if !kiosk() {
        return;
    }
    let mut devices = demo_tills(None);
    if let Some(list) = devices
        .get_mut("devices")
        .and_then(serde_json::Value::as_array_mut)
    {
        list.push(serde_json::json!({
            "device_id": DeviceId::new(Ulid::from_u128(DEMO_KIOSK)).to_string(),
            "kind": "DEVICE_KIND_TERMINAL",
            "connection": "DEVICE_CONNECTION_UNSPECIFIED",
            "address": "",
            "name": "Kiosk",
            "device_class": "DEVICE_CLASS_KIOSK",
        }));
    }
    if let Some(object) = document.as_object_mut() {
        object.insert("devices".to_owned(), devices);
        // A kiosk takes orders only while a shift is open, so its replay can see it say so.
        object.insert(
            "shift".to_owned(),
            serde_json::json!({ "no_shift_selling": "NO_SHIFT_SELLING_REFUSE" }),
        );
    }
}

/// Whether this demo store's country rounds its cash — `POS_DEMO_PROFILE=cash-rounding`.
///
/// A property of the *country*, not of the shop: Vietnam rounds to the thousand đồng because that is
/// the smallest note, India to the rupee because no smaller coin settles the difference, Japan not
/// at all because the 1-yen coin circulates ([ADR-0105](../../../docs/adr/0105-country-pack.md)).
/// The default demo store rounds nothing, which is the posture every other flow is written against
/// and the one that leaves a total with awkward arithmetic in it.
///
/// It is a third profile rather than a second flag on the counter one because the two are
/// orthogonal: a counter cafe in Hanoi rounds its cash and a table-service restaurant in Tokyo does
/// not. This profile leaves table service on, so the flows that drive the floor drive it unchanged.
fn cash_rounding() -> bool {
    std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("cash-rounding"))
}

/// Whether this demo store's tills lock when left untouched — `POS_DEMO_PROFILE=idle-lock`.
///
/// That profile publishes `session.idle_lock_seconds` = 120, the value the console gives a new
/// store ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)),
/// so the browser gate can drive the idle lock. Every other profile publishes no `session` node,
/// which is what a store that predates the setting runs: a till that never locks on its own.
fn idle_lock() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("idle-lock"))
}

/// Whether this demo store fills in a float and counts in the open — `POS_DEMO_PROFILE=shift-settings`.
///
/// That profile publishes a `shift` node with `opening_float_minor` = 500,000 and `blind_close` off
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 2), so the browser gate can drive both. Every other profile publishes no `shift` node,
/// which is what a store that predates the settings runs: an empty float and a blind count.
fn shift_settings() -> bool {
    std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("shift-settings"))
}

/// Whether this demo store's kitchen has two stations, each marking its tickets late after its own
/// threshold — `POS_DEMO_PROFILE=kitchen-stations`.
///
/// That profile publishes the `stations` node [`demo_stations`] builds
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 2), so the browser gate can watch one ticket turn late at its own station's threshold
/// while another waits for ten minutes. Every other profile publishes no `stations` node, which is
/// what a store that has published no kitchen runs: one station, the till's own fallback.
fn kitchen_stations() -> bool {
    std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("kitchen-stations"))
}

/// Whether this demo store sets its own tip keys and split ways — `POS_DEMO_PROFILE=tender-keys`.
///
/// That profile publishes the `tender_keys` node [`demo_tender_keys`] builds
/// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
/// decision 2), so the browser gate can see the pay screen offer a store's own keys, and an even
/// split of up to twelve guests. Every other profile publishes no `tender_keys` node, which is what a
/// store that predates the settings runs: five, ten and fifteen percent, and two to six guests.
fn tender_keys() -> bool {
    std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("tender-keys"))
}

/// Which walk-in profile this demo store runs, if any: `POS_DEMO_PROFILE=walk-in-takeaway`,
/// `walk-in-dine-in` or `walk-in-ask`, lower-cased.
///
/// Each prices takeaway apart from the dining room ([`demo_menu`]): the garden salad is 79,000₫ in
/// the takeaway book and 89,000₫ in the dining room's, so the book a walk-in is sold from shows on
/// the screen. `walk-in-takeaway` publishes no `counter` node, which is what a store that predates
/// the setting runs, and its counter opens every walk-in for takeaway. `walk-in-dine-in` and
/// `walk-in-ask` publish the node [`demo_counter`] builds (ADR-0160 decision 2). Every other profile
/// publishes neither, so its counter sells at the dining room's prices, as a store that prices only
/// the dining room does.
fn walk_in_profile() -> Option<String> {
    std::env::var("POS_DEMO_PROFILE")
        .ok()
        .map(|profile| profile.to_ascii_lowercase())
        .filter(|profile| profile.starts_with("walk-in-"))
}

/// Whether this demo store publishes tills a device can be bound to — `POS_DEMO_PROFILE=tills`.
///
/// That profile publishes the `devices` node [`demo_tills`] builds: two terminals and no printer, so
/// the browser gate can bind a device to one on the Devices screen
/// ([ADR-0112](../../../docs/adr/0112-print-agents.md)). Every other profile publishes no `devices`
/// node, which is what a store with nothing approved receives.
fn tills() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("tills"))
}

/// Whether this demo store keeps a drawer per till — `POS_DEMO_PROFILE=drawers`.
///
/// That profile publishes the tills of [`tills`], the bar's with a float of its own, and the `shift`
/// node [`demo_drawers`] builds, which keeps a drawer per till and asks a reason of a large over or
/// short ([ADR-0167](../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decisions 2 and 12),
/// so the browser gate can drive the Shift screen drawer by drawer, and the reason step, once a
/// manager binds a device to a till on the Devices screen. Every other profile keeps the one drawer
/// every store kept before, and asks no reason.
fn drawers() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("drawers"))
}

/// Whether this demo store decides with each person's own permissions and asks a manager for voids
/// and reductions — `POS_DEMO_PROFILE=approvals`.
///
/// That profile publishes the `permissions` node with `enforced` on: the demo employee holds the
/// acts in [`WITH_APPROVAL`] only with approval, and a manager ([`DEMO_MANAGER_CODE`]) holds
/// everything. It exists so the browser gate can replay `APPROVAL_REQUIRED` at the till and at the
/// edge (ADR-0196 safeguard 2); `examples/minimal-edge` prints the manager's badge on it.
#[must_use]
pub fn approvals() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("approvals"))
}

/// The `permissions` node: one employee holding every permission, or, where `approvals`, an employee
/// who holds [`WITH_APPROVAL`] only with approval and a manager who approves them. On the
/// `custom-data` profile the employee holds everything but `data.personal.read`, and the manager
/// holds it too: the till shows a saved personal value only to the manager (ADR-0206 decision 7).
fn demo_permissions(approvals: bool) -> Option<serde_json::Value> {
    let all: Vec<&str> = Permission::ALL
        .iter()
        .map(|permission| permission.meta().id)
        .collect();
    let personal_apart = package::custom_data();
    if !approvals && !personal_apart {
        return Some(serde_json::json!({
            "staff": [{
                "id": demo_employee().to_string(),
                "code": DEMO_STAFF_CODE,
                "permissions": all,
                "pin_phc": crate::auth::hash_pin(DEMO_STAFF_PIN)?,
            }],
        }));
    }
    let withheld: &[&str] = if approvals {
        &WITH_APPROVAL
    } else {
        &[PERSONAL_READ]
    };
    let direct: Vec<&str> = all
        .iter()
        .copied()
        .filter(|id| !withheld.contains(id))
        .collect();
    let with_approval: &[&str] = if approvals { &WITH_APPROVAL } else { &[] };
    Some(serde_json::json!({
        "enforced": true,
        "staff": [
            {
                "id": demo_employee().to_string(),
                "code": DEMO_STAFF_CODE,
                "permissions": direct,
                "permissions_with_approval": with_approval,
                "discount_ceiling_minor": approvals.then_some(DEMO_DISCOUNT_CEILING_MINOR),
                "pin_phc": crate::auth::hash_pin(DEMO_STAFF_PIN)?,
            },
            {
                "id": EmployeeId::new(Ulid::from_u128(3)).to_string(),
                "code": DEMO_MANAGER_CODE,
                "permissions": all,
                "pin_phc": crate::auth::hash_pin(DEMO_MANAGER_PIN)?,
            },
        ],
    }))
}

/// The permission that shows a saved personal value again (ADR-0206 decision 7).
const PERSONAL_READ: &str = "data.personal.read";

/// Whether this demo store's roster has a manager besides the employee: the `approvals` and
/// `custom-data` profiles. `examples/minimal-edge` prints the manager's badge on them.
#[must_use]
pub fn has_manager() -> bool {
    approvals() || package::custom_data()
}

/// Whether this demo store has anybody to sign in: `POS_DEMO_PROFILE=unstaffed` says it has not.
///
/// That profile publishes no `permissions` node, which is what a store the console has not staffed
/// yet receives. It exists for the sign-in screen, which has to say so rather than refuse every
/// code as a mistyped one; `examples/minimal-edge` reads it to know whether there is a badge to
/// print.
#[must_use]
pub fn staffed() -> bool {
    !std::env::var("POS_DEMO_PROFILE")
        .is_ok_and(|profile| profile.eq_ignore_ascii_case("unstaffed"))
}

/// The demo store's price book: [`demo_catalog`] and the lunch set of [`combo`] for the dining room
/// and every other channel, and, where `takeaway_apart`, a takeaway book of its own whose garden
/// salad is 79,000₫ rather than 89,000₫.
fn demo_menu(takeaway_apart: bool) -> MenuBook {
    let book = MenuBook::new()
        .with(
            SalesChannel::DineIn,
            with_options(with_weighed(combo::with_lunch_set(demo_catalog(89_000)))),
        )
        .with_fallback(with_options(with_weighed(combo::with_lunch_set(
            demo_catalog(89_000),
        ))));
    if takeaway_apart {
        book.with(
            SalesChannel::Takeaway,
            combo::with_lunch_set(demo_catalog(79_000)),
        )
    } else {
        book
    }
}

/// Whether this demo store sells a loaf by weight — `POS_DEMO_PROFILE=weighed`
/// ([ADR-0223](../../../docs/adr/0223-a-weighed-item-is-priced-by-its-weight.md)), so the browser
/// gate can weigh it on the example's fake scale. Every other profile sells by the piece only.
fn weighed() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("weighed"))
}

/// `catalog`, with a fake rye loaf at 120,000₫ a kilogram on the `weighed` profile.
fn with_weighed(catalog: MenuCatalog) -> MenuCatalog {
    if !weighed() {
        return catalog;
    }
    catalog.with(MenuEntry {
        codes: pos_proto::item_codes::ItemCodes {
            sold_by: pos_proto::weighing::SoldBy::Weight.into(),
            ..pos_proto::item_codes::ItemCodes::default()
        },
        ..MenuEntry::new(
            MenuItemId::new(Ulid::from_u128(106)),
            DisplayName::new("Rye by weight"),
            Money::new(CurrencyCode::VND, 120_000),
            EdgeSession::standard_tax_class(),
        )
    })
}

/// Whether this demo store's menu uses option groups with their rules on the link —
/// `POS_DEMO_PROFILE=options`
/// ([ADR-0291](../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)),
/// so the browser gate can drive a preselected choice, a quantity, a nested sheet, halves and a
/// kitchen note. Every other profile's groups are the plain ones of [`demo_catalog`].
fn options() -> bool {
    std::env::var("POS_DEMO_PROFILE").is_ok_and(|profile| profile.eq_ignore_ascii_case("options"))
}

/// `catalog`, with a half-and-half pizza on the `options` profile: two halves charged at the dearer
/// (`MAX`, split), extra cheese up to three times, a lemonade at its own price whose ice is asked
/// under it (nested, "Normal ice" preselected), and a free kitchen note.
fn with_options(catalog: MenuCatalog) -> MenuCatalog {
    if !options() {
        return catalog;
    }
    let tax_class = EdgeSession::standard_tax_class();
    let id = |n: u128| MenuItemId::new(Ulid::from_u128(n));
    let group_id = |n: u128| ModifierGroupId::new(Ulid::from_u128(n));
    let vnd = |amount: i64| Money::new(CurrencyCode::VND, amount);
    let entry = |n: u128, name: &str, price: i64, standalone: bool| MenuEntry {
        standalone,
        ..MenuEntry::new(id(n), DisplayName::new(name), vnd(price), tax_class)
    };
    let option = |n: u128, price: i64, preselected: bool, max_quantity: u16| MenuOption {
        menu_item_id: id(n),
        price: vnd(price),
        preselected,
        max_quantity,
    };
    let linked = |n: u128, name: &str, rule: (u16, u16), options: Vec<MenuOption>| {
        let mut group = MenuModifierGroup::new(
            group_id(n),
            DisplayName::new(name),
            rule,
            options.iter().map(|option| option.menu_item_id).collect(),
        );
        group.options = options;
        group
    };
    let mut halves = linked(
        703,
        "Halves",
        (2, 2),
        vec![
            option(230, 149_000, false, 1),
            option(231, 169_000, false, 1),
        ],
    );
    halves.pricing_mode = Open::from_known(GroupPricingMode::Max);
    halves.split = true;
    let mut notes = linked(707, "Notes", (0, 2), vec![option(220, 0, false, 1)]);
    notes.kitchen_only = true;
    catalog
        .with(
            entry(107, "Half & half pizza", 0, true).with_modifier_groups(vec![
                group_id(703),
                group_id(706),
                group_id(705),
                group_id(707),
            ]),
        )
        .with(entry(230, "Margherita", 149_000, false))
        .with(entry(231, "Pepperoni", 169_000, false))
        .with(entry(220, "No onion", 0, false))
        .with(entry(108, "Lemonade", 35_000, true).with_modifier_groups(vec![group_id(704)]))
        .with(entry(240, "Normal ice", 0, false))
        .with(entry(241, "No ice", 0, false))
        .with_modifier_group(halves)
        .with_modifier_group(linked(
            706,
            "Cheese",
            (0, 3),
            vec![option(210, 25_000, false, 3)],
        ))
        .with_modifier_group(linked(
            705,
            "Drink",
            (0, 1),
            vec![option(108, 20_000, false, 1)],
        ))
        .with_modifier_group(linked(
            704,
            "Ice",
            (1, 1),
            vec![option(240, 0, true, 1), option(241, 0, false, 1)],
        ))
        .with_modifier_group(notes)
}

/// The demo store's catalogue, with the garden salad at `salad` đồng.
fn demo_catalog(salad: i64) -> MenuCatalog {
    let tax_class = EdgeSession::standard_tax_class();
    let menu_item = |id: u128| MenuItemId::new(Ulid::from_u128(id));
    let group = |id: u128| ModifierGroupId::new(Ulid::from_u128(id));
    let item = |id: u128, name: &str, price: i64| {
        MenuEntry::new(
            MenuItemId::new(Ulid::from_u128(id)),
            DisplayName::new(name),
            Money::new(CurrencyCode::VND, price),
            tax_class,
        )
    };
    // The two sizes a Margherita comes in, and one topping. Modifiers are ordinary items with their
    // own prices (ADR-0066 entity 4), which is how a large costs more than a small without a second
    // pricing concept — and why they are in the catalog beside the pizza rather than beside the rule.
    // A plain item leads, deliberately. The browser gate's "add an item" precondition taps the
    // *first* item on the grid, and it wants a line rather than a conversation — so the item that
    // asks a question is not the one a flow reaches by accident. The flow that does want it types
    // the name first, which the menu search made possible and which costs no tap.
    let course = |id: u128| CourseId::new(Ulid::from_u128(id));
    // Starter, main, dessert — the sequence the grouping exists for (ADR-0130). The salad is a
    // starter and the pizza a main, so the order screen has two courses to offer and firing one of
    // them leaves the other waiting; a fixture where everything shared a course would let a
    // fire-by-course that ignored the filter pass. The iced tea is on **no** course deliberately: a
    // drink goes when it is poured, and a line on no course is what most lines in most stores are —
    // so the flow that fires the starters must leave it alone, and the gate can see that it does.
    MenuCatalog::new()
        .with(item(102, "Garden salad", salad).with_course(course(900)))
        .with(item(103, "Iced tea", 39_500))
        .with(
            item(101, "Margherita", 149_000)
                .with_modifier_groups(vec![group(700), group(701)])
                .with_course(course(901)),
        )
        // One item with tone marks on it, and it is not decoration. The order screen's menu search
        // folds diacritics so that `dac` reaches this — nobody switches input mode mid-service — and
        // a fixture whose every item was ASCII would leave that fold with no gate over it, the same
        // dark corner the floor plan and the seat picker sat in before they were published here.
        //
        // The name is picked for what it is made of, not for the cuisine. `ặ` decomposes into a
        // letter and two combining marks; `đ` decomposes into nothing at all, because it is its own
        // letter rather than `d` with a mark on it. Those are the two cases the fold has to handle
        // separately, and `đặc` is one syllable carrying both.
        .with(item(104, "Phở bò đặc biệt", 99_000))
        // The cheapest thing on the menu, and it is here for the arithmetic at the bottom of the
        // range rather than for the thirst. A store that rounds its cash to 1,000 đồng rounds this
        // bill to 10,000, and five, ten and fifteen percent of that snap to 1,000, 1,000 and 2,000 —
        // two identical buttons and a row a cashier cannot choose from. That is the case the till's
        // tip keys have to stand down on, and with every other item priced in the tens of thousands
        // there was no bill small enough to reach it.
        .with(item(105, "Bottled water", 9_000))
        .with(item(201, "Size — 25cm", 0))
        .with(item(202, "Size — 30cm", 40_000))
        .with(item(210, "Extra cheese", 25_000))
        // One required group and one optional, because the pair is what makes the rule visible: a
        // pizza cannot be sold without a size, and can be sold without cheese. A demo with only the
        // optional one would ship a picker no contributor and no browser gate ever had to satisfy.
        .with_modifier_group(MenuModifierGroup::new(
            group(700),
            DisplayName::new("Size"),
            (1, 1),
            vec![menu_item(201), menu_item(202)],
        ))
        .with_modifier_group(MenuModifierGroup::new(
            group(701),
            DisplayName::new("Extras"),
            (0, 1),
            vec![menu_item(210)],
        ))
        // Out of sequence on purpose, and with a gap between the positions: the compiler emits these
        // sorted and the till must render them in the order given, so a fixture authored in service
        // order would let a till that re-sorted — or one that ignored `sort` entirely — pass.
        .with_course(MenuCourse::new(course(901), DisplayName::new("Mains"), 20))
        .with_course(MenuCourse::new(
            course(900),
            DisplayName::new("Starters"),
            10,
        ))
}

/// The demo store's configuration document: a `permissions` node with one employee, and a `menu`
/// node with five products, the three modifiers they are made of and the two groups that offer
/// them, and a lunch set whose four dishes are offered in its two slots.
///
/// `None` if the PIN could not be hashed — the OS entropy source being unavailable is the only way
/// that happens, and a fixture that answered with a roster nobody can sign into would be worse than
/// one that says so.
///
/// Every other node is absent on purpose. The document a cloud publishes is partial by design and
/// each unnamed node leaves the base session as it was (the never-blank contract
/// [`crate::config_client::session_from_config`] keeps), so the floor stays the front end's own
/// fallback and the tax table stays the bootstrap 10% — exactly what a store that has synced people
/// and a menu, and nothing else, would show.
///
/// # The counter profile
///
/// `POS_DEMO_PROFILE=counter` publishes the same store with **table service off**. §10's capability
/// model has carried a counter preset since it was written — `Capability::PayFirst` is even
/// declared incompatible with `Tables` in its own validity rules — and the till implemented exactly
/// one profile, because there was no way to run the other one. A contributor can now see what a
/// counter cafe sees, and `ui/tests/replay.spec.mjs` drives it.
///
/// # The cash-rounding profile
///
/// `POS_DEMO_PROFILE=cash-rounding` publishes the same store with a `locale` node naming Vietnam's
/// own increment, 1,000 đồng. ADR-0105 has carried `cash_rounding_increment` since it was written
/// and no fixture ever published one, so the whole posture — the core's rounding adjustment, the
/// till's tip keys, what a guest is actually asked for — had no browser gate over it at all.
///
/// It is the one profile where a total is guaranteed to be a round note, which is why it cannot be
/// the default: the fractional-tip replay needs a total that is *not*, and no single store can be
/// both.
///
/// # The unstaffed profile
///
/// `POS_DEMO_PROFILE=unstaffed` publishes the same store with no `permissions` node: nobody can
/// sign in, as on a store the console has not staffed yet. See [`staffed`].
///
/// # The idle-lock profile
///
/// `POS_DEMO_PROFILE=idle-lock` publishes the same store with a `session` node whose tills lock
/// after two minutes without a touch, as a new store's do. See [`idle_lock`].
///
/// # The shift-settings profile
///
/// `POS_DEMO_PROFILE=shift-settings` publishes the same store with a `shift` node that fills in a
/// float of 500,000 đồng and shows the expected cash at the count. See [`shift_settings`].
///
/// # The kitchen-stations profile
///
/// `POS_DEMO_PROFILE=kitchen-stations` publishes the same store with a kitchen and a bar, whose
/// tickets are late after two minutes and ten. See [`kitchen_stations`].
///
/// # The tender-keys profile
///
/// `POS_DEMO_PROFILE=tender-keys` publishes the same store with a `tender_keys` node that sets its
/// own tip keys and the most ways it splits a bill. See [`tender_keys`].
///
/// # The tills profile
///
/// `POS_DEMO_PROFILE=tills` publishes the same store with a `devices` node naming two tills and no
/// printer, which a manager binds a device to on the Devices screen. See [`tills`].
///
/// # The drawers profile
///
/// `POS_DEMO_PROFILE=drawers` publishes the same two tills, and a drawer for each, which asks a
/// reason of a close over or short by more than 20,000₫. See [`drawers`].
///
/// # The guests-required profile
///
/// `POS_DEMO_PROFILE=guests-required`: locked to a package whose guest count is required. See
/// `demo/package.rs`.
///
/// # The reactions profile
///
/// `POS_DEMO_PROFILE=reactions`: locked to a package with a reaction the demo employee may run and
/// one they may not, in a store that enforces permissions. See `demo/package.rs`.
///
/// # The custom-data profile
///
/// `POS_DEMO_PROFILE=custom-data`: locked to a package with a reservation object type, and holding
/// its labels as a tenant's grid would. See `demo/package.rs`.
///
/// # The walk-in profiles
///
/// `POS_DEMO_PROFILE=walk-in-takeaway`, `walk-in-dine-in` and `walk-in-ask` publish the same store
/// with a takeaway book priced apart from the dining room's, the second with a `counter` node whose
/// walk-ins are eaten in, and the third with one whose counter asks each guest. See
/// [`walk_in_profile`].
///
/// An environment variable rather than a second example binary: the profiles differ by a published
/// node apiece, and a second `main.rs` would be a second copy of the boot path — which is the thing
/// that drifts.
#[must_use]
pub fn config_document() -> Option<serde_json::Value> {
    let mut document = serde_json::json!({
        "permissions": demo_permissions(approvals())?,
        "menu": serde_json::to_value(demo_menu(walk_in_profile().is_some())).ok()?,
        "floor": demo_floor(),
        // Table service, unless the profile says otherwise. On by default (§10), so the flag is
        // published either way rather than only when it is false — a document that named it only to
        // turn it off would leave the common case relying on the default and the rare case on the
        // node, which is two paths where the till reads one.
        "tables_enabled": table_service(),
        // The kitchen board follows the same profile: a counter cafe hands the drink over, and a
        // board nobody looks at is a destination in the status bar that leads nowhere.
        "kds_enabled": table_service(),
        // Seats on. The capability defaults **off** (§10) because most counters have no seats, so a
        // demo that left it at the default would ship a seat picker no contributor and no browser
        // gate ever saw — the same dark corner the floor plan sat in until it was published here.
        // The floor above gives every table a capacity, which is what the picker offers.
        "seats_enabled": true,
    });
    // Published only on the profile that asks for it, so the default store's money settings stay the
    // bootstrap's and every existing flow reads the totals it always read. A node that was always
    // present, merely carrying a different increment, would make the two profiles differ by a value
    // inside a node rather than by the node — and the one that is absent is the one this fixture is
    // documenting, because absent is what every store publishes today.
    if cash_rounding()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("locale".to_owned(), demo_locale());
    }
    // Published only on its own profile, so every other flow runs on a till that never locks, as
    // a store that predates the setting does.
    if idle_lock()
        && let Some(object) = document.as_object_mut()
    {
        object.insert(
            "session".to_owned(),
            serde_json::json!({ "idle_lock_seconds": 120 }),
        );
    }
    // Published only on its own profile, so every other flow opens a shift on an empty float and
    // counts blind, as a store that predates the settings does.
    if shift_settings()
        && let Some(object) = document.as_object_mut()
    {
        object.insert(
            "shift".to_owned(),
            serde_json::json!({ "opening_float_minor": 500_000, "blind_close": false }),
        );
    }
    // Published only on its own profile, so every other flow fires to the till's fallback station
    // and marks a ticket late after ten minutes, as a store that has published no kitchen does.
    if kitchen_stations()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("stations".to_owned(), demo_stations());
    }
    // Published only on its own profile, so every other flow offers five, ten and fifteen percent,
    // as a store that predates the settings does.
    if tender_keys()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("tender_keys".to_owned(), demo_tender_keys());
    }
    // Published only on its own profile, so every other flow opens a walk-in for takeaway, as a store
    // that predates the setting does.
    if let Some(counter) = walk_in_profile().as_deref().and_then(demo_counter)
        && let Some(object) = document.as_object_mut()
    {
        object.insert("counter".to_owned(), counter);
    }
    // Published only on its own profile, so every other flow runs on a store with nothing approved,
    // whose Devices screen says where tills are created.
    if tills()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("devices".to_owned(), demo_tills(None));
    }
    // Published only on its own profile, so every other flow keeps the one drawer every store kept
    // before, as a store that sets nothing does.
    if drawers()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("devices".to_owned(), demo_tills(Some(DEMO_BAR_FLOAT)));
        object.insert("shift".to_owned(), demo_drawers());
    }
    publish_bar(&mut document);
    publish_delivery_recipient(&mut document);
    publish_kiosk(&mut document);
    package::publish_on_its_profile(&mut document);
    large_menu::publish_on_its_profile(&mut document);
    dollars::publish_on_its_profile(&mut document);
    // Removed rather than built empty: an absent node is what an unstaffed store is published, and
    // it leaves the bootstrap's empty roster in place exactly as it would there.
    if !staffed()
        && let Some(object) = document.as_object_mut()
    {
        object.remove("permissions");
    }
    Some(document)
}

/// A kitchen and a bar, each marking its tickets late after its own threshold (ADR-0160 decision 2).
///
/// The kitchen is the default station and sets two minutes; the bar sets nothing, so its tickets are
/// late after the ten minutes every board used before. The iced tea is routed to the bar, so one
/// order sends a ticket to each and the two turn late at different times. Published as JSON, as the
/// floor is, so it goes through the deserialisation a cloud's node does.
fn demo_stations() -> serde_json::Value {
    let kitchen = StationId::new(Ulid::from_u128(301)).to_string();
    let bar = StationId::new(Ulid::from_u128(302)).to_string();
    serde_json::json!({
        "stations": [
            { "station_id": kitchen, "name": "Kitchen", "late_after_seconds": 120 },
            { "station_id": bar, "name": "Bar" },
        ],
        "routing": [
            {
                "station_id": bar,
                "menu_item_id": MenuItemId::new(Ulid::from_u128(103)).to_string(),
            },
        ],
        "default_station_id": kitchen,
    })
}

/// Two tills a device can be bound to, and no printer
/// ([ADR-0112](../../../docs/adr/0112-print-agents.md)). Nothing dials a terminal, so each has no
/// address and no connection. The bar's drawer opens on `bar_float` where one is given, and on the
/// store's float otherwise, as the counter's always does (ADR-0167 decision 4). Published as JSON,
/// as the floor is, so it goes through the deserialisation a cloud's node does.
fn demo_tills(bar_float: Option<i64>) -> serde_json::Value {
    let till = |id: u128, name: &str| {
        serde_json::json!({
            "device_id": DeviceId::new(Ulid::from_u128(id)).to_string(),
            "kind": "DEVICE_KIND_TERMINAL",
            "connection": "DEVICE_CONNECTION_UNSPECIFIED",
            "address": "",
            "name": name,
        })
    };
    let mut bar = till(402, "Bar till");
    if let (Some(float), Some(entry)) = (bar_float, bar.as_object_mut()) {
        entry.insert("opening_float_minor".to_owned(), serde_json::json!(float));
    }
    serde_json::json!({ "devices": [till(401, "Counter till"), bar] })
}

/// The bar till's own float in the drawers profile, 200,000₫, beside the store's 500,000₫.
const DEMO_BAR_FLOAT: i64 = 200_000;

/// The drawers profile's `shift` node: a drawer per till, each opening on the store's float of
/// 500,000₫ unless its till sets its own, and closing over or short by more than 20,000₫ only with a
/// reason (ADR-0167 decision 12), which the framework's own reasons offer.
fn demo_drawers() -> serde_json::Value {
    serde_json::json!({
        "drawer_model": "DRAWER_MODEL_PER_TERMINAL",
        "opening_float_minor": 500_000,
        "variance_reason_minor": 20_000,
    })
}

/// A store's own tip keys, ten and twenty percent with the middle key hidden, and an even split of up
/// to twelve guests, the most a store may set (ADR-0160 decision 2).
fn demo_tender_keys() -> serde_json::Value {
    serde_json::json!({
        "first_tip_percent": 10,
        "second_tip_percent": 0,
        "third_tip_percent": 20,
        "split_ways_max": 12,
    })
}

/// The `counter` node a walk-in `profile` publishes, or `None` for one that publishes none
/// (ADR-0160 decision 2): `walk-in-dine-in` has every walk-in eaten in, and `walk-in-ask` has the
/// counter ask each guest.
fn demo_counter(profile: &str) -> Option<serde_json::Value> {
    let channel = match profile {
        "walk-in-dine-in" => "WALK_IN_CHANNEL_DINE_IN",
        "walk-in-ask" => "WALK_IN_CHANNEL_ASK",
        _ => return None,
    };
    Some(serde_json::json!({ "walk_in_channel": channel }))
}

/// The money settings of a store in a country that rounds its cash (ADR-0105).
///
/// `currency_code`, `timezone` and `cutoff_hour` carry no default on the wire, so a locale node has
/// to name them even when the increment is the only thing it is published for; they repeat what the
/// bootstrap already holds. `cash_denominations` is deliberately **absent**: which notes a guest
/// carries is a separate fact from what the total rounds to, the till already falls back to its own
/// table for the currency, and a fixture that published both would not show which of the two the
/// quick-cash keys come from.
fn demo_locale() -> serde_json::Value {
    serde_json::json!({
        "currency_code": "VND",
        "timezone": "Asia/Ho_Chi_Minh",
        "cutoff_hour": 4,
        // The smallest note in circulation. Anything finer is a figure a cashier cannot settle and a
        // guest cannot hand over.
        "cash_rounding_increment": 1_000,
        // How Vietnam writes a number: `.` between groups and `,` before a fraction — the mirror of
        // the convention this app compiled in for every country
        // ([ADR-0136](../../../docs/adr/0136-a-store-publishes-how-it-writes-numbers.md)).
        //
        // Published here rather than in a profile of its own because this fixture already *is* a
        // Vietnamese store: it publishes Vietnam's cash increment and quotes in đồng, and a
        // Vietnamese store that grouped `98,000` was the fixture being less faithful than the
        // country it names. The browser gate's own expectations move with it, which is the proof
        // that the screen reads the published marks rather than a compiled-in guess.
        "number_format": {
            "decimal_separator": ",",
            "group_separator": ".",
            "digits_per_group": 3,
            "currency_symbol": "₫",
            "symbol_position": "SYMBOL_POSITION_AFTER",
        },
    })
}

/// A floor with two named areas and every table placed on the editor's grid.
///
/// Published as JSON rather than built with the typed constructors, because that is what a cloud
/// actually sends and this fixture is only worth anything if it goes through the same
/// deserialization a real document does.
///
/// It exists so the example is a *room* rather than a list. The till draws areas, seat counts and
/// grid positions from the published plan ([ADR-0072](../../../docs/adr/0072-floor-and-kitchen.md)),
/// and until this node was here the only floor anybody — contributor or browser gate — ever saw was
/// the front end's eight-table fallback, which has none of those. A feature nothing exercises is a
/// feature nobody notices breaking.
///
/// The shape is deliberate: the main hall is a 3 × 2 grid with a **gap** where the walkway is, and
/// the terrace is a single row. The gap is the point — it is what proves the screen honours the
/// editor's coordinates rather than merely reflowing in order. Positions are **zero-based**
/// ([`pos_proto::display::GridPosition`]).
fn demo_floor() -> serde_json::Value {
    let table = |id: u128, label: &str, seats: u16, column: u16, row: u16| {
        serde_json::json!({
            "table_id": TableId::new(Ulid::from_u128(id)).to_string(),
            "label": label,
            "seats": seats,
            "position": { "column": column, "row": row },
        })
    };
    serde_json::json!({
        "areas": [
            {
                "area_id": AreaId::new(Ulid::from_u128(1)).to_string(),
                "name": "Main hall",
                "tables": [
                    table(201, "1", 2, 0, 0),
                    table(202, "2", 4, 1, 0),
                    table(203, "3", 4, 2, 0),
                    // Column 1 of the second row is the walkway: no table, and the screen must leave
                    // it empty rather than closing the gap.
                    table(204, "4", 6, 0, 1),
                    table(205, "5", 2, 2, 1),
                ],
            },
            {
                "area_id": AreaId::new(Ulid::from_u128(2)).to_string(),
                "name": "Terrace",
                "tables": [
                    table(206, "6", 4, 0, 0),
                    table(207, "7", 4, 1, 0),
                ],
            },
        ],
    })
}

#[cfg(test)]
mod tests;
