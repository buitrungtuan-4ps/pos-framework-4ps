// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The settings each published node carries, one function per node, which
//! [`register`](super::register) lists in turn.

use crate::backup::{self, PublishedBackup};
use crate::billing::{self, PublishedBilling, SettledVoidWindow};
use crate::counter::{
    DEFAULT_RECIPIENT_RETENTION_DAYS, DeliveryRecipient, PublishedCounter,
    RECIPIENT_RETENTION_DAYS, WalkInChannel,
};
use crate::kiosk::{self, PublishedKiosk};
use crate::locale::{LocaleSettings, TaxRounding};
use crate::package::{ALLOWED_VERSIONS_MAX, PackageMode, PublishedPackage};
use crate::people::PublishedPermissions;
use crate::printing::{self, PublishedPrinting, ReceiptLanguage, ReceiptSecondLanguage};
use crate::qr::{PublishedQr, TableOrder};
use crate::receipt::PublishedReceipt;
use crate::scan;
use crate::scan::PublishedScan;
use crate::session::{self, PublishedSession};
use crate::shift::{
    self, CloseReport, DrawerAccess, DrawerDayEnd, DrawerModel, NoShiftSelling, PublishedShift,
};
use crate::tabs::{GuestLabel, PublishedTabs};
use crate::tender_keys::{self, PublishedTenderKeys};
use crate::weighing;
use crate::weighing::PublishedWeighing;
use crate::wire_enum::WireEnum;

use super::{
    Confirm, EVERY_RELEASE, NEXT_RELEASE, STORE_ONLY, STORE_WIDE, Setting, SettingShape,
    SettingUnit, TENANT_ONLY, choices,
};

/// The settings on the `shift` node: whether a till sells while no shift is open, the opening float, and
/// whether the close count is blind, in the register's order.
pub(super) fn shift_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedShift::NODE,
            field: "no_shift_selling",
            shape: SettingShape::Choice {
                values: choices::<NoShiftSelling>(),
                default: PublishedShift::default().no_shift_selling().as_wire(),
                // Confirmed by the owner on 2026-09-30: a new store refuses, an existing one keeps
                // selling.
                preset: Some(NoShiftSelling::Refuse.as_wire()),
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether a till may seat a table, start a counter order or take a payment \
                      while no shift is open. `NO_SHIFT_SELLING_REFUSE` refuses each of them with \
                      `OPEN_SHIFT_REQUIRED` until a shift opens.",
        },
        Setting {
            node: PublishedShift::NODE,
            field: "opening_float_minor",
            shape: SettingShape::Int {
                min: *shift::OPENING_FLOAT_MINOR.start(),
                max: *shift::OPENING_FLOAT_MINOR.end(),
                unit: SettingUnit::MinorUnits,
                default: PublishedShift::default().opening_float_minor(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The float the Shift screen fills in when a shift opens, in the store \
                      currency's minor unit: `500000` is 500,000 đồng at a store in Vietnam. The \
                      cashier can change it before opening the shift, and the shift opens with \
                      what they send. `0` fills in nothing, as before. A float that is not a whole \
                      number of the currency's main unit fills in nothing either, because the \
                      till's keypad types whole units.",
        },
        Setting {
            node: PublishedShift::NODE,
            field: "blind_close",
            shape: SettingShape::Bool {
                default: PublishedShift::default().blind_close(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether the count at the close of a shift is blind. On, the till says \
                      nothing about what the drawer should hold until the shift closes, so the \
                      cashier counts first. Off, the Shift screen shows the cash the drawer \
                      should hold beside the count, and the variance still appears only at the \
                      close.",
        },
    ]
}

/// The settings on the `shift` node's cash drawers: how many the store keeps, what prints when one
/// closes, what its business day's end does to it, how far it may be out before its close asks
/// why, and whether it is one person's, in the register's order.
pub(super) fn drawer_settings() -> Vec<Setting> {
    let mut settings = vec![
        Setting {
            node: PublishedShift::NODE,
            field: "drawer_model",
            shape: SettingShape::Choice {
                values: choices::<DrawerModel>(),
                default: PublishedShift::default().drawer_model().as_wire(),
                // Chosen by the owner on 2026-10-01 (ADR-0167 decision 1): a new store keeps a
                // drawer for each till, and an existing one keeps its one drawer until it is set.
                preset: Some(DrawerModel::PerTerminal.as_wire()),
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How many cash drawers the store keeps. `DRAWER_MODEL_PER_STORE` keeps one, \
                      every till's, as before. `DRAWER_MODEL_PER_TERMINAL` keeps a drawer for each \
                      till, each started, counted and closed on its own: cash is taken only at a \
                      device bound to a till, and each till's drawer springs at the receipt \
                      printer its terminal names. A change waits until no drawer is open.",
        },
        Setting {
            node: PublishedShift::NODE,
            field: "close_report",
            shape: SettingShape::Choice {
                values: choices::<CloseReport>(),
                default: PublishedShift::default().close_report().as_wire(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "What prints when a drawer's shift closes. `CLOSE_REPORT_PER_DRAWER` prints \
                      each drawer's report where it is closed: at the store's receipt printer, or, \
                      where the store keeps a drawer per till, at the receipt printer of the till \
                      the close is made at. `CLOSE_REPORT_COMBINED` prints one slip for several \
                      counted drawers closed at once, the store's totals and then each drawer, \
                      and a drawer closed on its own still prints its own report. \
                      `CLOSE_REPORT_NONE` prints nothing, and the close still answers with the \
                      drawer's figures.",
        },
        Setting {
            node: PublishedShift::NODE,
            field: "drawer_day_end",
            shape: SettingShape::Choice {
                values: choices::<DrawerDayEnd>(),
                default: PublishedShift::default().drawer_day_end().as_wire(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "What happens to a drawer whose shift is still open once its business day \
                      has ended at the store's cutoff. `DRAWER_DAY_END_FLAG` refuses nothing, and \
                      the shift reads say the drawer's day has ended. \
                      `DRAWER_DAY_END_REQUIRE_CLOSE` also refuses cash, a paid in and a paid out \
                      into it with `DRAWER_DAY_ENDED` until it is counted and closed; a card, the \
                      count, the close and a no-sale opening still work.",
        },
        Setting {
            node: PublishedShift::NODE,
            field: "variance_reason_minor",
            shape: SettingShape::Int {
                min: *shift::VARIANCE_REASON_MINOR.start(),
                max: *shift::VARIANCE_REASON_MINOR.end(),
                unit: SettingUnit::MinorUnits,
                default: PublishedShift::default().variance_reason_minor(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How far over or short a drawer may close, either way, before its close asks \
                      a reason, in the store currency's minor unit: `50000` is 50,000 đồng at a \
                      store in Vietnam. The till asks only after the count, so a blind close stays \
                      blind, and `cash.shift.closed` records the reason \
                      (`REASON_ACTION_CASH_VARIANCE`). `0` asks no reason, as before, and a store \
                      whose reason list offers none for a variance still closes.",
        },
    ];
    settings.push(drawer_access_setting());
    settings
}

/// Whether a drawer is anybody's or one person's (ADR-0167 decision 9), the one value in the
/// register that is written only with a recorded confirmation (ADR-0169 decision 5).
fn drawer_access_setting() -> Setting {
    Setting {
        node: PublishedShift::NODE,
        field: "drawer_access",
        shape: SettingShape::Choice {
            values: choices::<DrawerAccess>(),
            default: PublishedShift::default().drawer_access().as_wire(),
            // No store is given it: it records whose a drawer's over or short is, which a
            // tenant turns on only by confirming its notice (ADR-0169).
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        // ADR-0167 decision 9, as ADR-0169 decision 5 amends it: an employee's over or short is
        // personal data, so the cloud writes `ASSIGNED` only with a recorded confirmation.
        confirm: Some(Confirm {
            value: "DRAWER_ACCESS_ASSIGNED",
            notice: "settings.item.shift.drawer_access.confirm",
        }),
        summary: "Whether a drawer is anybody's or one person's. `DRAWER_ACCESS_SHARED` lets \
                      anyone permitted take cash into any drawer, count it and close it, as \
                      before. `DRAWER_ACCESS_ASSIGNED` makes each drawer, for its session, the \
                      person's who starts it at their till, or the one a manager names starting it \
                      for another till, and refuses anybody else's cash, count or close on it with \
                      `DRAWER_ASSIGNED_TO_ANOTHER` unless they hold \
                      `cash.drawer.override_assignment` or bring an approver who does. A card is \
                      never refused. It is written only with a recorded confirmation (ADR-0169).",
    }
}

/// The settings on the `session` node: when a till locks, and the staff PIN's rules, in the register's order.
pub(super) fn session_settings() -> Vec<Setting> {
    // What the edge reads a `session` node that sets nothing as.
    let unset = PublishedSession::default();
    vec![
        Setting {
            node: PublishedSession::NODE,
            field: "idle_lock_seconds",
            shape: SettingShape::Int {
                min: *session::IDLE_LOCK_SECONDS.start(),
                max: *session::IDLE_LOCK_SECONDS.end(),
                unit: SettingUnit::Seconds,
                default: i64::from(unset.idle_lock_seconds()),
                // Confirmed by the owner on 2026-10-01: a new store's till locks after two minutes
                // without a touch. An existing store keeps a till that never locks.
                preset: Some(120),
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "A security setting: how long a till may sit with no touch, key, click or \
                      scroll before it signs its person out and locks, until their PIN opens it \
                      again on the screen they left. `0` never locks. The kitchen board, the pass \
                      and the screens before sign-in never lock.",
        },
        Setting {
            node: PublishedSession::NODE,
            field: "sign_in_idle_timeout_minutes",
            shape: SettingShape::Int {
                min: *session::SIGN_IN_IDLE_TIMEOUT_MINUTES.start(),
                max: *session::SIGN_IN_IDLE_TIMEOUT_MINUTES.end(),
                unit: SettingUnit::Minutes,
                default: i64::from(session::DEFAULT_SIGN_IN_IDLE_TIMEOUT_MINUTES),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "A security setting: how long a signed-in device may go unused before its \
                      sign-in lapses and it asks for a PIN again, which bounds how long a till \
                      carried off while signed in keeps trading. A store that does not set it runs \
                      `sign_in_idle_timeout_minutes` from its local file if that sets one, which \
                      is deprecated.",
        },
        Setting {
            node: PublishedSession::NODE,
            field: "lockout_attempts",
            shape: SettingShape::Int {
                min: *session::LOCKOUT_ATTEMPTS.start(),
                max: *session::LOCKOUT_ATTEMPTS.end(),
                unit: SettingUnit::Count,
                default: i64::from(unset.lockout_attempts()),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "A security setting: how many wrong PINs in a row lock a person out, \
                      counted across sign-in and a manager's approval. No value switches the \
                      lockout off.",
        },
        Setting {
            node: PublishedSession::NODE,
            field: "lockout_minutes",
            shape: SettingShape::Int {
                min: *session::LOCKOUT_MINUTES.start(),
                max: *session::LOCKOUT_MINUTES.end(),
                unit: SettingUnit::Minutes,
                default: i64::from(unset.lockout_minutes()),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "A security setting: how long a person stays locked out after too many wrong \
                      PINs. A lockout already running keeps the end it was given. No value \
                      switches the lockout off.",
        },
        Setting {
            node: PublishedSession::NODE,
            field: "pin_min_length",
            shape: SettingShape::Int {
                min: *session::PIN_MIN_LENGTH.start(),
                max: *session::PIN_MIN_LENGTH.end(),
                unit: SettingUnit::Count,
                default: i64::from(unset.pin_min_length()),
                preset: None,
            },
            // A PIN belongs to a person, who may work at every store of the tenant.
            scopes: TENANT_ONLY,
            since: EVERY_RELEASE,
            confirm: None,
            summary: "A security setting: the fewest digits a staff PIN may have, from 4 to 8. It \
                      applies to PINs set or reset from now on, and PINs already set keep working. \
                      It is set for the whole tenant, because a person may work at every store, and \
                      the cloud applies it whatever release a store runs. It is a policy choice \
                      rather than a defence, which is the PIN's hashing and the lockout.",
        },
    ]
}

/// The settings on the `permissions` node, in the register's order.
pub(super) fn permission_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedPermissions::NODE,
        field: "enforced",
        shape: SettingShape::Bool {
            default: PublishedPermissions::default().enforced,
            // ADR-0158 Rollout, confirmed by the owner on 2026-10-01: on for a store created
            // after this lands, off for the stores that exist until someone turns it on.
            preset: Some(true),
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "A security setting: whether the till decides every act with the signed-in \
                      person's own permissions. What they hold directly they do alone, what they \
                      hold with approval needs the PIN of someone who holds it directly, and \
                      anything else is refused. Off, every act works as before. Set each role up \
                      before turning it on.",
    }]
}

/// The settings on the `printing` node, in the register's order: what a receipt prints, then how
/// large the server draws a line.
pub(super) fn printing_settings() -> Vec<Setting> {
    let mut settings = receipt_settings();
    settings.push(font_size_setting());
    settings
}

/// The `printing` settings about a receipt: its languages, whether it prints on settle, and its tax
/// components.
fn receipt_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedPrinting::NODE,
            field: "receipt_language",
            shape: SettingShape::Choice {
                values: choices::<ReceiptLanguage>(),
                default: PublishedPrinting::default().receipt_language().as_wire(),
                // Confirmed by the owner on 2026-10-01: a new store prints in its country's language.
                // A token rather than a language, because the console gives a store these values
                // when it creates it, before anyone has said which country the store is in.
                preset: Some(ReceiptLanguage::Country.as_wire()),
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The language a receipt, its copy and a pre-bill print their labels and item \
                      names in. `RECEIPT_LANGUAGE_DISPLAY` follows the store's display language. \
                      `RECEIPT_LANGUAGE_COUNTRY` is the language of the store's country, or the \
                      display language while the store's locale names none the edge prints labels \
                      in. An item the menu does not translate keeps its own name, and a box with \
                      no fonts prints English labels.",
        },
        Setting {
            node: PublishedPrinting::NODE,
            field: "receipt_second_language",
            shape: SettingShape::Choice {
                values: choices::<ReceiptSecondLanguage>(),
                default: PublishedPrinting::default()
                    .receipt_second_language()
                    .as_wire(),
                // The owner, 2026-10-01: a bilingual receipt is a choice each store makes, so a new
                // store is given none.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "A second language a receipt, its copy and a pre-bill print in, after the \
                      first. Each label prints in both, as `Tạm tính / Subtotal`, or with the \
                      second under the first where the two do not fit on one line. An item, a \
                      modifier or a fee prints its name in the second language under its own \
                      where the menu or the fee's rule translates it. `RECEIPT_SECOND_LANGUAGE_NONE` \
                      prints one language, and so does a second language the receipt already \
                      prints in, or one a box with no fonts cannot print.",
        },
        Setting {
            node: PublishedPrinting::NODE,
            field: "receipt_printed_on_settle",
            shape: SettingShape::Bool {
                default: PublishedPrinting::default().receipt_printed_on_settle(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether settling a bill prints the guest's receipt. Off, a settle prints \
                      nothing, and the till's print button prints a copy.",
        },
        Setting {
            node: PublishedPrinting::NODE,
            field: "receipt_tax_components",
            shape: SettingShape::Bool {
                default: PublishedPrinting::default().receipt_tax_components(),
                // The owner, 2026-10-07: every receipt prints them, so a new store is given what
                // the default already prints.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether a receipt, its copy and a pre-bill print each tax line's named \
                      components under its rate, such as CGST and SGST under India's GST, \
                      wherever the store's `tax` node names them. A copy prints the components \
                      its settle recorded. Off, each prints the tax line alone, and the settle \
                      still records the components. A store whose `tax` node names none prints \
                      the same either way.",
        },
    ]
}

/// The `printing` setting for the size the server draws a line the printer cannot.
fn font_size_setting() -> Setting {
    Setting {
        node: PublishedPrinting::NODE,
        field: "font_size_dots",
        shape: SettingShape::Int {
            min: *printing::FONT_SIZE_DOTS.start(),
            max: *printing::FONT_SIZE_DOTS.end(),
            unit: SettingUnit::Count,
            default: i64::from(printing::DEFAULT_FONT_SIZE_DOTS),
            // No store is given another value: a new store prints at 24, as every store did
            // before the setting.
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "How large a line the printer cannot draw in its own characters is printed, \
                      in printer dots per em, from 16 to 48: 24 is a comfortable receipt body at \
                      the 203 dpi most thermal printers run at. The store server draws only such \
                      lines, Vietnamese ones among them; a line the printer's own character set \
                      covers prints in the printer's font, which this does not change. Double-size \
                      text is drawn at twice it. A change applies from the next print. A box whose \
                      config.toml sets font_size_dots keeps it until this is set, and this then \
                      wins.",
    }
}

/// The setting on the `receipt` node: its templates, a base and one per sales channel
/// ([ADR-0207](../../../../docs/adr/0207-a-receipt-is-a-structured-template-per-store-and-channel.md)).
pub(super) fn receipt_template_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedReceipt::NODE,
        field: "templates",
        shape: SettingShape::ReceiptTemplates,
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "What a receipt, its copy, a pre-bill and a custom record's slip print above \
                  and below the legal body: a `base` template and, under `channels`, at most one \
                  per `SALES_CHANNEL_*` token, which an order's channel picks before the base. Each \
                  names its `header_keys` and `footer_keys` from the translation grid, every one \
                  with an `en` value; turns `sections` off (`modifiers`, `payments`, \
                  `change_line`, `second_language`) where the store's country does not require \
                  them; lists the `custom_field_ids` that print under the header; and marks \
                  `person_copy` (`PERSON_COPY_RECORD_SLIP`, `PERSON_COPY_TAX_INVOICE_BUYER`), the \
                  only documents a personal value prints on. Kitchen tickets and shift reports \
                  are not templated, and nothing set prints as before.",
    }]
}

/// The settings on the `qr` node, in the register's order.
pub(super) fn qr_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedQr::NODE,
        field: "table_order",
        shape: SettingShape::Choice {
            values: choices::<TableOrder>(),
            default: PublishedQr::default().table_order().as_wire(),
            // Confirmed by the owner on 2026-10-01 (ADR-0160 item 2): a new store's guest orders
            // join the table's order. An existing store keeps a separate order until someone
            // sets it.
            preset: Some(TableOrder::Join.as_wire()),
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "What a guest's QR order does at a table that already has an open order. \
                      `TABLE_ORDER_JOIN` adds its lines to that order, so the table has one order \
                      and one bill; where staff confirm a guest's order, its lines join once they \
                      do. A line that joins keeps the price the guest was shown, and the table's \
                      order sets its tax and fees. `TABLE_ORDER_SEPARATE` gives the guest's order \
                      its own order, as before. A table whose bill is already open or paid takes a \
                      guest's order as its own order either way.",
    }]
}

/// The settings on the `locale` node, in the register's order.
pub(super) fn locale_settings() -> Vec<Setting> {
    vec![Setting {
        node: LocaleSettings::NODE,
        field: "tax_rounding",
        shape: SettingShape::Choice {
            values: choices::<TaxRounding>(),
            default: LocaleSettings::default().tax_rounding().as_wire(),
            // No country is given a different value (ADR-0160 decision 2), so no store changes
            // when it takes the release that brings the setting.
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "How each tax amount and each fee rounds to the currency's minor unit: the \
                      tax of each tax class, whether prices include their tax or not, the tax on a \
                      fee, and the fee itself. `TAX_ROUNDING_HALF_UP` rounds half a unit or more \
                      up, as before. `TAX_ROUNDING_DOWN` drops the fraction. It does not round the \
                      total to the country's coins, which stays half-up, or a line's price. A bill \
                      is computed with the mode in force when it is computed, so change it outside \
                      trading hours.",
    }]
}

/// The settings on the `tender_keys` node, in the register's order.
pub(super) fn tender_key_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedTenderKeys::NODE,
            field: "first_tip_percent",
            shape: SettingShape::Int {
                min: *tender_keys::TIP_PERCENT.start(),
                max: *tender_keys::TIP_PERCENT.end(),
                unit: SettingUnit::Percent,
                default: i64::from(PublishedTenderKeys::default().first_tip_percent()),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The first tip key the pay screen offers, as a whole percentage of the bill: \
                      `10` is ten percent. `0` hides the key. The pay screen offers its keys in \
                      order, after the key for no tip, wherever the store takes tips.",
        },
        Setting {
            node: PublishedTenderKeys::NODE,
            field: "second_tip_percent",
            shape: SettingShape::Int {
                min: *tender_keys::TIP_PERCENT.start(),
                max: *tender_keys::TIP_PERCENT.end(),
                unit: SettingUnit::Percent,
                default: i64::from(PublishedTenderKeys::default().second_tip_percent()),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The second tip key the pay screen offers, as a whole percentage of the \
                      bill. `0` hides the key, and so does a percentage the first key offers.",
        },
        Setting {
            node: PublishedTenderKeys::NODE,
            field: "third_tip_percent",
            shape: SettingShape::Int {
                min: *tender_keys::TIP_PERCENT.start(),
                max: *tender_keys::TIP_PERCENT.end(),
                unit: SettingUnit::Percent,
                default: i64::from(PublishedTenderKeys::default().third_tip_percent()),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The third tip key the pay screen offers, as a whole percentage of the bill. \
                      `0` hides the key, and so does a percentage an earlier key offers. With no key \
                      left to offer, the pay screen shows no tip row.",
        },
        Setting {
            node: PublishedTenderKeys::NODE,
            field: "split_ways_max",
            shape: SettingShape::Int {
                min: *tender_keys::SPLIT_WAYS_MAX.start(),
                max: *tender_keys::SPLIT_WAYS_MAX.end(),
                unit: SettingUnit::Count,
                default: i64::from(PublishedTenderKeys::default().split_ways_max()),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The most guests the pay screen offers to split a bill between evenly: it \
                      offers every number from two up to this one. `6`, as before, fits one row; \
                      above it the row scrolls sideways on a narrow screen rather than wrapping, so \
                      the tenders below it stay where they are.",
        },
    ]
}

/// The settings on the `counter` node, in the register's order.
pub(super) fn counter_settings() -> Vec<Setting> {
    let mut settings = vec![Setting {
        node: PublishedCounter::NODE,
        field: "walk_in_channel",
        shape: SettingShape::Choice {
            values: choices::<WalkInChannel>(),
            default: PublishedCounter::default().walk_in_channel().as_wire(),
            // Confirmed by the owner on 2026-10-29: a new store's counter asks each walk-in guest
            // whether they eat in or take away. An existing store keeps takeaway until someone
            // sets it.
            preset: Some(WalkInChannel::Ask.as_wire()),
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "The channel an order the counter starts for a walk-in guest takes, which \
                      decides the price book it is sold from and its tax. \
                      `WALK_IN_CHANNEL_TAKEAWAY` takes every walk-in away, as before. \
                      `WALK_IN_CHANNEL_DINE_IN` has every walk-in eaten in. `WALK_IN_CHANNEL_ASK` \
                      has the cashier choose Eat in or Take away for each walk-in. A store that \
                      publishes the channels it accepts must accept the one a walk-in takes, or \
                      the order is refused.",
    }];
    settings.extend(delivery_recipient_settings());
    settings
}

/// The `counter` node's delivery recipient (ADR-0265): whether staff may type it, written only with
/// a recorded confirmation (ADR-0169), and how long the store keeps it.
fn delivery_recipient_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedCounter::NODE,
            field: "delivery_recipient",
            shape: SettingShape::Choice {
                values: choices::<DeliveryRecipient>(),
                default: PublishedCounter::default().delivery_recipient().as_wire(),
                // ADR-0265, accepted 2026-12-08: no template turns it on; production waits for the
                // owner's DPIA and legal confirmation.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            // A recipient is a person's name, phone and address: personal data, which a store
            // records only once it has confirmed its lawful basis, DPIA and legal review.
            confirm: Some(Confirm {
                value: "DELIVERY_RECIPIENT_ON",
                notice: "settings.item.counter.delivery_recipient.confirm",
            }),
            summary: "Whether staff may type a delivery order's recipient at the till: a name, a \
                      phone and an address, each optional. `DELIVERY_RECIPIENT_OFF`, the default, \
                      asks for none. `DELIVERY_RECIPIENT_ON` keeps them on the store alone, in its \
                      subject store under the order's id, never in an event, a log, a ticket or \
                      the cloud, and masks them `delivery_recipient_retention_days` after they were \
                      first typed. It is written only with a recorded confirmation (ADR-0169), and \
                      a production store turns it on only after the owner confirms the DPIA and the \
                      legal review (ADR-0265).",
        },
        Setting {
            node: PublishedCounter::NODE,
            field: "delivery_recipient_retention_days",
            shape: SettingShape::Int {
                min: i64::from(*RECIPIENT_RETENTION_DAYS.start()),
                max: i64::from(*RECIPIENT_RETENTION_DAYS.end()),
                unit: SettingUnit::Days,
                default: i64::from(DEFAULT_RECIPIENT_RETENTION_DAYS),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How many days the store keeps a delivery recipient typed at the till before \
                      its daily sweep masks it, counted from when it was first typed; an edit does \
                      not extend it. 30 until the store sets its own, a starting value the owner \
                      confirms (ADR-0265).",
        },
    ]
}

/// The setting on the `tabs` node: whether a tab may carry a guest's label (ADR-0221), written only
/// with a recorded confirmation (ADR-0169).
pub(super) fn tabs_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedTabs::NODE,
        field: "guest_label",
        shape: SettingShape::Choice {
            values: choices::<GuestLabel>(),
            default: PublishedTabs::default().guest_label().as_wire(),
            // ADR-0221, accepted by the owner on 2026-11-18: no template turns a label on.
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        // A label is usually a guest's name: personal data, which a store records only once it has
        // confirmed its lawful basis and DPIA entry (ADR-0221, ADR-0169).
        confirm: Some(Confirm {
            value: "GUEST_LABEL_ON",
            notice: "settings.item.tabs.guest_label.confirm",
        }),
        summary: "Whether staff may type a label, up to 32 characters, beside a bar tab's number to \
                      find it again. `GUEST_LABEL_OFF`, the default, gives a tab its number only. \
                      `GUEST_LABEL_ON` keeps the label on the store alone, never in an event, a \
                      log, a ticket or the cloud, and masks it the store's \
                      `default_retention_days` after the day it was typed. It is written only with \
                      a recorded confirmation (ADR-0169). Read only where tabs are on.",
    }]
}

/// The settings on the `scan` node, in the register's order.
pub(super) fn scan_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedScan::NODE,
            field: "keystroke_window_ms",
            shape: SettingShape::Int {
                min: *scan::KEYSTROKE_WINDOW_MS.start(),
                max: *scan::KEYSTROKE_WINDOW_MS.end(),
                unit: SettingUnit::Milliseconds,
                default: scan::DEFAULT_KEYSTROKE_WINDOW_MS,
                // ADR-0222, accepted by the owner on 2026-11-18: 50 ms suits the keyboard-wedge
                // scanners phase 6 supports, and no template changes it.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How many milliseconds may pass between two keystrokes of one barcode scan. A \
                      scanner types a code's digits and Enter faster than a person, so digits \
                      ending in Enter within this window are a scan on a screen that listens for \
                      one. `50`, the default, suits most keyboard-wedge scanners; raise it for a \
                      slower one. Read only where barcode entry is on.",
        },
        Setting {
            node: PublishedScan::NODE,
            field: "variable_measure_layout",
            shape: SettingShape::Choice {
                values: choices::<crate::item_codes::VariableMeasureLayout>(),
                default: PublishedScan::default().variable_measure_layout().as_wire(),
                // ADR-0222 decision 3: each national GS1 body assigns the prefixes, so a country
                // pack seeds the layout (ADR-0183) and no template sets it.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How a scanned EAN-13 whose GS1 prefix is 20 to 29 reads. \
                          `VARIABLE_MEASURE_LAYOUT_NONE`, the default, looks every code up as it \
                          is. `VARIABLE_MEASURE_LAYOUT_PRICE_5` reads a five-digit item reference, \
                          the item's PLU, then the package's price in minor units; \
                          `VARIABLE_MEASURE_LAYOUT_WEIGHT_5` the reference then its grams. Each \
                          national GS1 body assigns these prefixes, so a store's country pack may \
                          seed the layout.",
        },
    ]
}

/// The settings on the `weighing` node (ADR-0223), in the register's order.
pub(super) fn weighing_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedWeighing::NODE,
            field: "manual_entry",
            shape: SettingShape::Bool {
                default: PublishedWeighing::default().manual_entry(),
                // ADR-0223 decision 3: the law, so a country pack seeds it (ADR-0183) and no
                // template sets it.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether a weighed item's weight may be typed by hand when no scale or label \
                      gives it. Off, the default, takes a weight only from the scale beside the \
                      till or a scale's printed label, as trade law requires where only a \
                      certified scale may set a weight sold by it. A store's country pack seeds \
                      it; each line records where its weight came from.",
        },
        Setting {
            node: PublishedWeighing::NODE,
            field: "min_grams",
            shape: SettingShape::Int {
                min: *weighing::MIN_GRAMS.start(),
                max: *weighing::MIN_GRAMS.end(),
                unit: SettingUnit::Grams,
                default: weighing::DEFAULT_MIN_GRAMS,
                // ADR-0223: any weight above nothing, and no template changes it.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The least net weight, in grams, a weighed line may carry; a lighter one is \
                      refused. `1`, the default, takes any weight above nothing.",
        },
    ]
}

/// The settings on the `backup` node, in the register's order.
pub(super) fn backup_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedBackup::NODE,
        field: "interval_hours",
        shape: SettingShape::Int {
            min: *backup::INTERVAL_HOURS.start(),
            max: *backup::INTERVAL_HOURS.end(),
            unit: SettingUnit::Hours,
            default: i64::from(backup::DEFAULT_INTERVAL_HOURS),
            // No store is given another value: a new store archives once a day, as every store
            // did before the setting (ADR-0124).
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "How many hours apart a store ships a sealed archive of its database off the \
                      box, from 1 to 168: the most trading it can lose if its disk dies. A change \
                      applies from the next archive. No value switches archiving off. Only \
                      `backup_interval_hours = 0` in a box's own config.toml does, and it wins. A \
                      box whose config.toml sets another number keeps it until this is set, and \
                      this then wins.",
    }]
}

/// The settings on the `billing` node, in the register's order.
pub(super) fn billing_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedBilling::NODE,
            field: "settled_void_window",
            shape: SettingShape::Choice {
                values: choices::<SettledVoidWindow>(),
                default: PublishedBilling::default().settled_void_window().as_wire(),
                // ADR-0184 decision 7 names the business date as the default and gives a new store
                // nothing else.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How long after it was paid a bill may still be voided at the till, whole, by \
                  somebody holding `billing.bill.void_settled`. \
                  `SETTLED_VOID_WINDOW_BUSINESS_DATE` allows it while the store trades on the \
                  bill's own business date. `SETTLED_VOID_WINDOW_SHIFT` allows it only while the \
                  shift that took the money is open. Outside the window the till refuses and says \
                  why, and the correction belongs in the cloud.",
        },
        Setting {
            node: PublishedBilling::NODE,
            field: "check_before_payment",
            shape: SettingShape::Bool {
                default: PublishedBilling::default().check_before_payment(),
                // ADR-0218, accepted by the owner on 2026-11-18: off, and no template turns it on.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether a bill is paid only once a check showing what it now comes to has been \
                      printed. On, the till refuses to take payment for a bill whose check was never \
                      printed, or was printed before the order last changed, and says so. Off, the \
                      default, a check is printed only when somebody asks for one.",
        },
        Setting {
            node: PublishedBilling::NODE,
            field: "part_payments",
            shape: SettingShape::Bool {
                default: PublishedBilling::default().part_payments(),
                // ADR-0220, accepted by the owner on 2026-11-18: on; the counter templates
                // recommend off.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Whether a bill may be paid in parts, one payment at a time, each recorded as it \
                      is taken and seen on every till, the last one settling the bill. On, the \
                      default, the pay screen offers it, for an even split or guests paying their \
                      own share. Off, a bill is paid in one go, as a counter usually is.",
        },
        Setting {
            node: PublishedBilling::NODE,
            field: "price_override_max_multiple",
            shape: SettingShape::Int {
                min: *billing::PRICE_OVERRIDE_MAX_MULTIPLE.start(),
                max: *billing::PRICE_OVERRIDE_MAX_MULTIPLE.end(),
                unit: SettingUnit::Count,
                default: PublishedBilling::default().price_override_max_multiple(),
                // ADR-0219, accepted by the owner on 2026-11-18: a hundred times, and every template
                // keeps it.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The most a line's price may be overridden to, as a multiple of the price it was \
                      added at: `3` lets a manager charge up to three times the price. `100`, the \
                      default, bounds only a slip of the keypad. An override is always above zero, \
                      and only before the bill opens; giving an item away is a comp.",
        },
    ]
}

/// The settings on the `package` node: how a store is pinned to a package version
/// ([ADR-0189](../../../../docs/adr/0189-a-store-runs-a-package-version-hq-pins.md) decision 2), in
/// the register's order.
///
/// `mode` offers `PACKAGE_MODE_UNSPECIFIED` as a value, unlike other choices: here it is a decision,
/// "no pin, run the release's default package", which a brand or a store may state under a broader
/// `PACKAGE_MODE_CHOOSE`. Under a broader `PACKAGE_MODE_LOCKED` the cloud refuses any narrower
/// `package` value.
pub(super) fn package_settings() -> Vec<Setting> {
    let version = |field: &'static str, summary: &'static str| Setting {
        node: PublishedPackage::NODE,
        field,
        shape: SettingShape::Ulid,
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary,
    };
    vec![
        Setting {
            node: PublishedPackage::NODE,
            field: "mode",
            shape: SettingShape::Choice {
                values: PackageMode::ALL.iter().map(|mode| mode.as_wire()).collect(),
                default: PackageMode::Unspecified.as_wire(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How the store is pinned to a package version. `PACKAGE_MODE_LOCKED` runs \
                      `package.locked_version_id`; `PACKAGE_MODE_CHOOSE` runs the version the \
                      store chose from `package.allowed_version_ids`, or \
                      `package.default_version_id` until it chooses; `PACKAGE_MODE_UNSPECIFIED` \
                      runs the default package of the store's release. A lock cannot be loosened \
                      at a narrower scope. Set on the package page, not in Settings.",
        },
        version(
            "locked_version_id",
            "The package version a `PACKAGE_MODE_LOCKED` store runs.",
        ),
        Setting {
            node: PublishedPackage::NODE,
            field: "allowed_version_ids",
            shape: SettingShape::UlidList {
                max: ALLOWED_VERSIONS_MAX,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The package versions a `PACKAGE_MODE_CHOOSE` store may choose from.",
        },
        version(
            "default_version_id",
            "The package version a `PACKAGE_MODE_CHOOSE` store runs until it chooses; one of \
             `package.allowed_version_ids`.",
        ),
        Setting {
            node: PublishedPackage::NODE,
            field: "chosen_version_id",
            shape: SettingShape::Ulid,
            scopes: STORE_ONLY,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The package version the store chose, from its allowed versions. Written \
                      only through `PUT /admin/stores/{store_id}/package/choice`, never with \
                      `PUT /admin/settings`.",
        },
    ]
}

/// The settings on the `kiosk` node (ADR-0224), in the register's order.
pub(super) fn kiosk_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedKiosk::NODE,
        field: "abandon_seconds",
        shape: SettingShape::Int {
            min: *kiosk::ABANDON_SECONDS.start(),
            max: *kiosk::ABANDON_SECONDS.end(),
            unit: SettingUnit::Seconds,
            default: kiosk::DEFAULT_ABANDON_SECONDS,
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "How long, in seconds, a kiosk order nobody touches waits before the kiosk voids \
                  its unsent lines and closes it, citing the reason `ABANDONED`, and starts over \
                  for the next guest. An order already sent to be paid is never voided. `120`, \
                  the default, is two minutes.",
    }]
}
