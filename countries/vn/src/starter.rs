// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a new Vietnamese store may start from
//! ([ADR-0375](../../../docs/adr/0375-a-new-stores-starter-content-comes-from-its-country-pack.md)).
//!
//! The class's name and rate are to be confirmed by the accountant (`CONFORMANCE.md` R26).

use pos_country::{StarterContent, StarterName, StarterReasonCode, StarterTaxClass};
use pos_proto::reason_codes::ReasonAction;

use crate::VAT_STANDARD;

/// The standing rate only. The 8 % relief is dated, so HQ adds its class where it applies.
const TAX_CLASSES: [StarterTaxClass; 1] = [StarterTaxClass {
    name: StarterName {
        en: "VAT 10%",
        translations: &[("vi", "Thuế GTGT 10%"), ("ja", "VAT 10%")],
    },
    rate: VAT_STANDARD,
}];

const REASON_CODES: [StarterReasonCode; 5] = [
    StarterReasonCode {
        code: "WRONG_ORDER",
        name: StarterName {
            en: "Ordered by mistake",
            translations: &[("vi", "Gọi nhầm món"), ("ja", "注文間違い")],
        },
        applies_to: &[ReasonAction::VoidLine, ReasonAction::VoidBill],
    },
    StarterReasonCode {
        code: "GUEST_CHANGED",
        name: StarterName {
            en: "Guest changed their mind",
            translations: &[("vi", "Khách đổi ý"), ("ja", "お客様の都合")],
        },
        applies_to: &[ReasonAction::VoidLine],
    },
    StarterReasonCode {
        code: "STAFF_MEAL",
        name: StarterName {
            en: "Staff meal",
            translations: &[("vi", "Bữa ăn nhân viên"), ("ja", "従業員の食事")],
        },
        applies_to: &[ReasonAction::Discount, ReasonAction::Comp],
    },
    StarterReasonCode {
        code: "COMPLAINT",
        name: StarterName {
            en: "Guest complaint",
            translations: &[("vi", "Khách phàn nàn"), ("ja", "お客様からの苦情")],
        },
        applies_to: &[ReasonAction::Discount, ReasonAction::Comp],
    },
    StarterReasonCode {
        code: "CHANGE_GIVEN",
        name: StarterName {
            en: "Making change",
            translations: &[("vi", "Đổi tiền lẻ"), ("ja", "両替")],
        },
        applies_to: &[ReasonAction::DrawerOpen],
    },
];

const STATIONS: [StarterName; 2] = [
    StarterName {
        en: "Kitchen",
        translations: &[("vi", "Bếp"), ("ja", "キッチン")],
    },
    StarterName {
        en: "Bar",
        translations: &[("vi", "Quầy bar"), ("ja", "バー")],
    },
];

pub(crate) fn content() -> StarterContent {
    StarterContent {
        tax_classes: TAX_CLASSES.to_vec(),
        reason_codes: REASON_CODES.to_vec(),
        stations: STATIONS.to_vec(),
        has_dated_rate: true,
    }
}
