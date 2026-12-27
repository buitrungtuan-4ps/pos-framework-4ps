// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The entries of the component catalogue. A new component is a release: its implementation in the
//! till first, then its entry here (ADR-0190 decision 2). The screens of the default package add the
//! components they are drawn from, each with the part of the context it reads (ADR-0203).

use super::PropertyKind::{Action, Bool, Field, Int, Token, TranslationKey};
use super::{Component, Property};
use crate::devices::DeviceClass;
use crate::settings::NEXT_RELEASE;

/// Every device class a till runs on.
const EVERY_CLASS: &[DeviceClass] = &[
    DeviceClass::Terminal,
    DeviceClass::Tablet,
    DeviceClass::Phone,
    DeviceClass::KitchenDisplay,
    DeviceClass::Kiosk,
];

/// What every entry starts from: reads nothing, takes nothing, holds nothing, supplies nothing,
/// drawn on every class, no fallback, introduced in the next release.
const BASE: Component = Component {
    component_id: "",
    reads: "",
    properties: &[],
    holds_children: false,
    supplies: &[],
    device_classes: EVERY_CLASS,
    fallback_component: None,
    since: NEXT_RELEASE,
    summary: "",
};

/// What every property starts from: optional, no tokens, no bounds.
const PROPERTY: Property = Property {
    name: "",
    kind: Token,
    required: false,
    tokens: &[],
    bounds: (0, 0),
};

/// What a button supplies to the act it binds: the ids the screen itself is for, and the values a
/// person typed into the screen's `lookup_field`s (ADR-0214 decision 1).
const BUTTON_SUPPLIES: &[&str] = &["order_id", "table_id", "values"];

/// The two properties of a lookup's field and of one field of its answer: the endpoint field it is,
/// and its label.
const LOOKUP_FIELD: Property = Property {
    name: "field",
    kind: Field,
    required: true,
    ..PROPERTY
};
const LOOKUP_LABEL: Property = Property {
    name: "label_key",
    kind: TranslationKey,
    required: true,
    ..PROPERTY
};

/// Every component, in the order the console lists them.
pub static CATALOGUE: &[Component] = &[
    Component {
        component_id: "stack",
        properties: &[Property {
            name: "direction",
            tokens: &["vertical", "horizontal"],
            ..PROPERTY
        }],
        holds_children: true,
        summary: "Its children one after another, down the screen or across it.",
        ..BASE
    },
    Component {
        component_id: "text",
        properties: &[
            Property {
                name: "text_key",
                kind: TranslationKey,
                required: true,
                ..PROPERTY
            },
            Property {
                name: "variant",
                tokens: &["title", "body", "muted"],
                ..PROPERTY
            },
        ],
        summary: "One line of text from the translation grid.",
        ..BASE
    },
    Component {
        component_id: "action_button",
        reads: "subject",
        properties: &[
            Property {
                name: "label_key",
                kind: TranslationKey,
                required: true,
                ..PROPERTY
            },
            Property {
                name: "action",
                kind: Action,
                required: true,
                ..PROPERTY
            },
            Property {
                name: "variant",
                tokens: &["primary", "secondary", "danger"],
                ..PROPERTY
            },
        ],
        supplies: BUTTON_SUPPLIES,
        summary: "A button that does one act on the order or table the screen is for, with what a \
                  person typed into the screen's lookup fields.",
        ..BASE
    },
    Component {
        component_id: "screen_frame",
        properties: &[Property {
            name: "width",
            tokens: &["full", "narrow", "medium", "small"],
            ..PROPERTY
        }],
        holds_children: true,
        summary: "A whole screen's frame, its children inside the screen's margin, across the \
                  screen or in a column at its centre: narrow, medium or small.",
        ..BASE
    },
    Component {
        component_id: "page_header",
        properties: &[
            Property {
                name: "title_key",
                kind: TranslationKey,
                required: true,
                ..PROPERTY
            },
            Property {
                name: "size",
                tokens: &["large", "extra_large"],
                ..PROPERTY
            },
        ],
        summary: "A screen's heading.",
        ..BASE
    },
    Component {
        component_id: "floor_alerts",
        reads: "floor",
        summary: "Why the floor's last tap was refused, until the operator dismisses it.",
        ..BASE
    },
    Component {
        component_id: "floor_plan",
        reads: "floor",
        supplies: &["table_id"],
        summary: "Every table of the floor by area, placed as the store drew it: a tap seats a free \
                  table and opens it, opens a used one, or clears one that needs cleaning.",
        ..BASE
    },
    Component {
        component_id: "order_layout",
        properties: &[
            Property {
                name: "bill",
                tokens: &["side", "bar"],
                ..PROPERTY
            },
            Property {
                name: "bill_width",
                tokens: &["narrow", "medium", "wide"],
                ..PROPERTY
            },
        ],
        holds_children: true,
        summary: "The order screen's two halves: its column and its menu. The bill beside the menu \
                  where the screen is wide enough (`side`), or a bar at its foot that opens it over \
                  the menu (`bar`), at a `bill_width` beside it; without either, as the till drew \
                  them before for its device class (ADR-0312 decision 2).",
        ..BASE
    },
    Component {
        component_id: "order_column",
        holds_children: true,
        summary: "The order's own column: its header and its bill; on a tablet its body is a panel over the menu's foot.",
        ..BASE
    },
    Component {
        component_id: "order_header",
        reads: "order",
        summary: "The order's heading: the way back, the table or counter order, its state, moving the table and printing its pre-bill.",
        ..BASE
    },
    Component {
        component_id: "order_notices",
        reads: "order",
        summary: "What the last pre-bill print and table move said.",
        ..BASE
    },
    Component {
        component_id: "order_move",
        reads: "order",
        summary: "The free tables the order's guests can move to, while the operator is moving them.",
        ..BASE
    },
    Component {
        component_id: "order_bill",
        reads: "order",
        summary: "The order's lines, choices, seats, fees and totals, and the acts that send it and take payment.",
        ..BASE
    },
    Component {
        component_id: "order_menu",
        holds_children: true,
        summary: "The menu's side of the order screen.",
        ..BASE
    },
    Component {
        component_id: "menu_toolbar",
        reads: "menu",
        summary: "The menu's heading, marking a dish sold out, and why the menu sells nothing while the bill is open.",
        ..BASE
    },
    Component {
        component_id: "menu_fields",
        reads: "menu",
        summary: "The menu's search and the note that rides with the next dish.",
        ..BASE
    },
    Component {
        component_id: "menu_buttons",
        reads: "menu",
        properties: &[
            Property {
                name: "columns",
                kind: Int,
                bounds: (1, 6),
                ..PROPERTY
            },
            Property {
                name: "tile_size",
                tokens: &["compact", "regular", "large"],
                ..PROPERTY
            },
            Property {
                name: "favourites",
                kind: Bool,
                ..PROPERTY
            },
        ],
        summary: "The menu's buttons as the store arranged them, or what the search found, in \
                  `columns` of `tile_size` tiles; without either, as the till drew them before \
                  for its device class (ADR-0312 decision 2). Under the store's favourites row \
                  unless `favourites` is off (decision 3).",
        ..BASE
    },
    Component {
        component_id: "pay_layout",
        properties: &[
            Property {
                name: "panes",
                tokens: &["side", "stack"],
                ..PROPERTY
            },
            Property {
                name: "start_width",
                tokens: &["narrow", "medium", "wide"],
                ..PROPERTY
            },
        ],
        holds_children: true,
        fallback_component: Some("stack"),
        summary: "The pay screen bounded to the frame: the amount owed pinned at its head and Take \
                  cash at its foot, the rest scrolling in two panes side by side on a terminal \
                  (`side`, the start pane `start_width` wide) or in one column (`stack`); without \
                  either, side by side on a terminal and one column below it (ADR-0337).",
        ..BASE
    },
    Component {
        component_id: "pay_back",
        reads: "bill",
        summary: "The way back from taking payment to the order.",
        ..BASE
    },
    Component {
        component_id: "pay_flow",
        reads: "bill",
        summary: "Taking payment: the amount due and the bill's arithmetic, the tenders, splitting \
                  and reductions, the settle and its answer, or what ended the bill.",
        ..BASE
    },
    Component {
        component_id: "kds_frame",
        holds_children: true,
        summary: "The kitchen board's frame, which wakes the board's sound on a touch.",
        ..BASE
    },
    Component {
        component_id: "kds_header",
        reads: "kitchen",
        summary: "The kitchen board's heading, its clock and the switches for sound and marking dishes.",
        ..BASE
    },
    Component {
        component_id: "kds_notices",
        reads: "kitchen",
        summary: "A bump the store refused, marking dishes sold out, and a sound the device blocked.",
        ..BASE
    },
    Component {
        component_id: "kds_stations",
        reads: "kitchen",
        summary: "The stations the board can show, when the store has more than one.",
        ..BASE
    },
    Component {
        component_id: "kds_tickets",
        reads: "kitchen",
        summary: "The tickets for the station shown, each bumped with a tap, and how many lines wait.",
        ..BASE
    },
    Component {
        component_id: "expo_tickets",
        reads: "kitchen",
        summary: "The pass: a bump the store refused, every order's ready lines, and how many wait.",
        ..BASE
    },
    Component {
        component_id: "confirm_queue",
        reads: "guests",
        summary: "The guests' orders waiting for staff to confirm or refuse, with the reason a refusal cites.",
        ..BASE
    },
    Component {
        component_id: "counter_frame",
        holds_children: true,
        summary: "The counter's frame, in a narrow column at the screen's centre.",
        ..BASE
    },
    Component {
        component_id: "counter_flow",
        reads: "counter",
        summary: "The counter: a new order, how each guest is asked, and the open counter orders, or the one chosen.",
        ..BASE
    },
    Component {
        component_id: "scan_field",
        reads: "order",
        summary: "The quick sale's code field: a scanned or typed barcode or PLU sells its item; a scale's label goes to the store server, which prices it (ADR-0222). Drawn where the store sells by barcode.",
        ..BASE
    },
    Component {
        component_id: "plu_keypad",
        reads: "order",
        summary: "The quick sale's PLU pad: a keyed PLU of one to five digits sells its item (ADR-0222). Drawn where the store sells by barcode.",
        ..BASE
    },
    Component {
        component_id: "weight_display",
        reads: "order",
        summary: "The weight of an item sold by weight: what the scale beside the till reads, a weigh button, and a typed weight where the store allows one (ADR-0223).",
        ..BASE
    },
    Component {
        component_id: "kiosk_menu",
        reads: "order",
        summary: "A kiosk's menu: a guest's tap rings an item on the kiosk's own order, opening it on the first (ADR-0224).",
        ..BASE
    },
    Component {
        component_id: "kiosk_cart",
        reads: "order",
        summary: "A kiosk's order: its lines, one more or fewer of each, and sending it to be paid at the counter (ADR-0224).",
        ..BASE
    },
    Component {
        component_id: "kiosk_done",
        reads: "order",
        summary: "A kiosk's order sent to be paid: the number it is called by, and a new order for the next guest (ADR-0224).",
        ..BASE
    },
    Component {
        component_id: "tabs_list",
        reads: "tabs",
        summary: "A bar's open tabs by the day's number, with any guest label, what each owes and its last round; opening one, labelling one and closing an empty one (ADR-0221).",
        ..BASE
    },
    Component {
        component_id: "records_body",
        reads: "custom_records",
        summary: "A package's custom records: its object types, each one's records, and the form that enters or changes one (ADR-0194).",
        ..BASE
    },
    Component {
        component_id: "today_body",
        reads: "takings",
        summary: "Today's takings and the bills to reprint from.",
        ..BASE
    },
    Component {
        component_id: "shift_screen",
        reads: "drawer",
        summary: "The drawer's shift: opening, cash in and out, counting and closing, and every till's drawer beside it.",
        ..BASE
    },
    Component {
        component_id: "devices_body",
        reads: "devices",
        summary: "The store's devices, printers and connections, and pairing a new one.",
        ..BASE
    },
    Component {
        component_id: "pair_body",
        reads: "pairing",
        summary: "Pairing this device with a code from the store server.",
        ..BASE
    },
    Component {
        component_id: "setup_body",
        reads: "setup",
        summary: "Setting the store server up: claiming it and checking how it is reached.",
        ..BASE
    },
    Component {
        component_id: "sign_in_screen",
        reads: "sign_in",
        summary: "Signing in with a badge code and PIN, and the pad to type them on.",
        ..BASE
    },
    Component {
        component_id: "lookup_field",
        reads: "lookup",
        properties: &[
            LOOKUP_FIELD,
            LOOKUP_LABEL,
            Property {
                name: "kind",
                tokens: &["text", "number"],
                ..PROPERTY
            },
        ],
        summary: "A box a person types one value of the screen's lookup into, sent as the \
                  endpoint field it names: text, or a whole number. One named order_id or \
                  table_id sends the screen's own id and draws nothing.",
        ..BASE
    },
    Component {
        component_id: "lookup_result",
        reads: "lookup",
        properties: &[LOOKUP_FIELD, LOOKUP_LABEL],
        summary: "One field of the answer to the screen's last lookup, under its label, while the \
                  screen is shown; never kept.",
        ..BASE
    },
];
