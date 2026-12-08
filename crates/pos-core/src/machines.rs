// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The five lifecycles `docs/architecture.md` §5 requires: Table, Order, order line, Bill, Shift.
//!
//! Each is a zero-size type implementing [`StateMachine`](crate::state_machine::StateMachine). The
//! states come from `pos-proto`'s wire enums, so the same tokens appear on the wire, in the
//! database, and here; the triggers are internal, because a trigger is a domain action rather than
//! something that crosses a boundary.
//!
//! The transition tables are deliberately small and explicit. Everything a reader needs to check
//! them against the specification is in one `match` per machine, and everything that proves them
//! sound is the one generic checker in [`crate::state_machine`].
//!
//! # Two subtleties worth stating
//!
//! **A settled bill can only be voided, whole.** Bill has `Open`, `Settled` and `Voided`. `Settle`
//! is legal only from `Open`, so a bill still settles exactly once (ADR-0028's exclusive
//! settlement). `Settled` has one way out, [`BillTrigger::VoidSettled`] to `Voided`
//! ([ADR-0184](../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md) decision 1),
//! so `Settled` is no longer terminal, while `Voided` stays terminal and outranks it: a void after
//! payment survives a merge with the settle it undid. Nothing else leaves `Settled` — no
//! reduction, split or refund — because the whole bill, never part of it, is what is voided.
//!
//! **A table has no terminal state.** It cycles `Free → Occupied → AwaitingPayment → NeedsCleaning →
//! Free` forever, so the liveness check that every non-terminal reaches a terminal is skipped for it
//! — a cyclic lifecycle is not a deadlock.

use pos_proto::{BillState, OrderLineState, OrderState, ShiftState, TableState};

use crate::state_machine::StateMachine;

/// Declares a trigger enum together with its enumeration and its labels in one place, so the list a
/// machine iterates and the names it prints cannot drift apart.
macro_rules! triggers {
    (
        $(#[$enum_meta:meta])*
        $name:ident { $( $(#[$variant_meta:meta])* $variant:ident => $label:literal ),+ $(,)? }
    ) => {
        $(#[$enum_meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $( $(#[$variant_meta])* $variant, )+
        }

        impl $name {
            /// Every trigger, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The trigger's name, for the generated table and for a transition error.
            #[must_use]
            pub const fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }
        }
    };
}

// -----------------------------------------------------------------------------------------------
// Table
// -----------------------------------------------------------------------------------------------

triggers! {
    /// What moves a table around the floor-plan cycle.
    TableTrigger {
        /// Seat guests at a free table.
        Seat => "seat",
        /// Guests ask for the bill.
        RequestBill => "request_bill",
        /// Payment completes and the guests leave.
        Settle => "settle",
        /// The table is cleaned and returned to service.
        Clean => "clean",
        /// The guests move to another table and take their order with them. The table they left
        /// needs clearing, as it does when guests pay and go; the table they move to is seated.
        Transfer => "transfer",
        /// The table was seated by mistake, or its guests left before anything was sold: it goes
        /// straight back to service. Only while nothing is sold on it, which the entity layer checks
        /// ([ADR-0163](../../../docs/adr/0163-a-table-seated-by-mistake-is-released.md)).
        Release => "release",
    }
}

/// The floor-plan lifecycle of a table.
///
/// `Free → Occupied → AwaitingPayment → NeedsCleaning → Free`, `Occupied → NeedsCleaning` when the
/// guests move to another table before asking for the bill, and `Occupied → Free` when the table is
/// released with nothing sold on it. No terminal state: a table is reused.
/// The invariant that a table holds exactly one open order at a time is enforced by the entity
/// layer, not this machine — this machine only governs the table's own state.
#[derive(Debug, Clone, Copy)]
pub struct Table;

impl StateMachine for Table {
    type State = TableState;
    type Trigger = TableTrigger;
    const NAME: &'static str = "table";

    fn initial() -> TableState {
        TableState::Free
    }

    fn triggers() -> &'static [TableTrigger] {
        TableTrigger::ALL
    }

    fn trigger_name(trigger: TableTrigger) -> &'static str {
        trigger.label()
    }

    fn next(from: TableState, trigger: TableTrigger) -> Option<TableState> {
        Some(match (from, trigger) {
            (TableState::Free, TableTrigger::Seat) => TableState::Occupied,
            (TableState::Occupied, TableTrigger::RequestBill) => TableState::AwaitingPayment,
            // The guests leave either way: they paid, or they moved to another table with their
            // order. Moving is only before the bill: a bill names the order it charges, and a
            // table whose guests have asked for one pays where it sits.
            (TableState::AwaitingPayment, TableTrigger::Settle)
            | (TableState::Occupied, TableTrigger::Transfer) => TableState::NeedsCleaning,
            (TableState::NeedsCleaning, TableTrigger::Clean)
            | (TableState::Occupied, TableTrigger::Release) => TableState::Free,
            _ => return None,
        })
    }

    fn is_terminal(_state: TableState) -> bool {
        false
    }

    fn rank(state: TableState) -> u8 {
        match state {
            TableState::Free => 0,
            TableState::Occupied => 1,
            TableState::AwaitingPayment => 2,
            TableState::NeedsCleaning => 3,
            TableState::Unspecified => u8::MAX,
        }
    }
}

// -----------------------------------------------------------------------------------------------
// Order
// -----------------------------------------------------------------------------------------------

triggers! {
    /// What ends an order's life.
    OrderTrigger {
        /// The order is paid in full.
        Settle => "settle",
        /// The order is cancelled in its entirety.
        Void => "void",
    }
}

/// The lifecycle of an order: `Open`, then terminal `Settled` or `Voided`.
#[derive(Debug, Clone, Copy)]
pub struct Order;

impl StateMachine for Order {
    type State = OrderState;
    type Trigger = OrderTrigger;
    const NAME: &'static str = "order";

    fn initial() -> OrderState {
        OrderState::Open
    }

    fn triggers() -> &'static [OrderTrigger] {
        OrderTrigger::ALL
    }

    fn trigger_name(trigger: OrderTrigger) -> &'static str {
        trigger.label()
    }

    fn next(from: OrderState, trigger: OrderTrigger) -> Option<OrderState> {
        Some(match (from, trigger) {
            (OrderState::Open, OrderTrigger::Settle) => OrderState::Settled,
            (OrderState::Open, OrderTrigger::Void) => OrderState::Voided,
            _ => return None,
        })
    }

    fn is_terminal(state: OrderState) -> bool {
        matches!(state, OrderState::Settled | OrderState::Voided)
    }

    fn rank(state: OrderState) -> u8 {
        match state {
            OrderState::Open => 0,
            OrderState::Settled => 1,
            OrderState::Voided => 2,
            OrderState::Unspecified => u8::MAX,
        }
    }
}

// -----------------------------------------------------------------------------------------------
// Order line
// -----------------------------------------------------------------------------------------------

triggers! {
    /// What moves a line through its life. `Fire` consumes stock; `Void` is terminal and, after a
    /// fire, records waste rather than returning stock.
    LineTrigger {
        /// Withhold a line from the kitchen.
        Hold => "hold",
        /// Return a held line to the editable set.
        Resume => "resume",
        /// Send the line to the kitchen; stock is consumed.
        Fire => "fire",
        /// Cancel the line, with a reason and a permission once fired.
        Void => "void",
        /// Change how many, while the line is still editable.
        ///
        /// A self-transition rather than a move: the line is the same line, and its place in the
        /// merge order (ADR-0029) must not shift because somebody typed a different number.
        Amend => "amend",
        /// Take a line that never reached the kitchen off the order, with no reason (ADR-0263).
        /// From `Added` or `Held` only: a fired line is voided, with its reason.
        Remove => "remove",
    }
}

/// The lifecycle of one line on an order.
///
/// `Added` and `Held` are freely editable; `Fired` has consumed stock; `Voided` is terminal. This is
/// the machine whose merge matters most: two devices editing one line converge because `Voided`
/// outranks every editable state, so a void is never resurrected
/// ([ADR-0029](../../../docs/adr/0029-append-command-merge-semantics.md)).
#[derive(Debug, Clone, Copy)]
pub struct OrderLine;

impl StateMachine for OrderLine {
    type State = OrderLineState;
    type Trigger = LineTrigger;
    const NAME: &'static str = "order_line";

    fn initial() -> OrderLineState {
        OrderLineState::Added
    }

    fn triggers() -> &'static [LineTrigger] {
        LineTrigger::ALL
    }

    fn trigger_name(trigger: LineTrigger) -> &'static str {
        trigger.label()
    }

    // A transition table, where two rows landing in the same state is a coincidence of the domain
    // rather than duplication to fold away. `match_same_arms` would have `(Added, Hold)` merged with
    // `(Held, Amend)` because both end in `Held`, which reads as though holding a line and changing
    // its quantity were the same act. The table is the documentation (`docs/state-machines.md` is
    // generated from it), so it stays one row per legal move.
    #[expect(clippy::match_same_arms, reason = "one row per legal move; see above")]
    fn next(from: OrderLineState, trigger: LineTrigger) -> Option<OrderLineState> {
        Some(match (from, trigger) {
            (OrderLineState::Added, LineTrigger::Hold) => OrderLineState::Held,
            (OrderLineState::Held, LineTrigger::Resume) => OrderLineState::Added,
            (OrderLineState::Added | OrderLineState::Held, LineTrigger::Fire) => {
                OrderLineState::Fired
            }
            (
                OrderLineState::Added | OrderLineState::Held | OrderLineState::Fired,
                LineTrigger::Void,
            ) => OrderLineState::Voided,
            // Amend stays where it is, and only from the two editable states. A fired line is being
            // made — changing its quantity would ask the kitchen to have cooked a different number
            // in the past, and stock has already moved against the old one. That is a void and a
            // fresh line, which is what the machine forces by refusing this.
            (OrderLineState::Added, LineTrigger::Amend) => OrderLineState::Added,
            (OrderLineState::Held, LineTrigger::Amend) => OrderLineState::Held,
            // A line the kitchen never saw comes off the order as an edit, not a void (ADR-0263).
            // It ends where a void does, so the merge order still lets nothing resurrect it.
            (OrderLineState::Added | OrderLineState::Held, LineTrigger::Remove) => {
                OrderLineState::Voided
            }
            _ => return None,
        })
    }

    fn is_terminal(state: OrderLineState) -> bool {
        matches!(state, OrderLineState::Voided)
    }

    fn rank(state: OrderLineState) -> u8 {
        match state {
            OrderLineState::Added => 0,
            OrderLineState::Held => 1,
            OrderLineState::Fired => 2,
            OrderLineState::Voided => 3,
            OrderLineState::Unspecified => u8::MAX,
        }
    }
}

// -----------------------------------------------------------------------------------------------
// Bill
// -----------------------------------------------------------------------------------------------

triggers! {
    /// What ends a bill's life. The one post-settlement transition is a void of the whole bill
    /// ([ADR-0184](../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md)).
    BillTrigger {
        /// Settle the bill. A one-time transition.
        Settle => "settle",
        /// Void the bill before settlement.
        Void => "void",
        /// Void a bill that has settled, whole (ADR-0184 decision 1). A trigger of its own rather
        /// than [`Self::Void`] from a second state, because it is a second act with its own
        /// permission: a command meant for an unpaid bill cannot void a paid one by arriving late.
        VoidSettled => "void_settled",
        /// Reduce what the bill owes — a discount, a comp, or a fee waived (ADR-0159 decision 5).
        ///
        /// A self-transition, for the reason [`LineTrigger::Amend`] is one: the bill is the same
        /// bill, and it is still open for payment. What the row buys is the refusal on the other
        /// states, where there is no arm at all — a settled bill is not discounted, it is voided
        /// whole and rung again (ADR-0184), and a voided one is owed nothing to reduce.
        Reduce => "reduce",
        /// Partition the bill's lines into two or more new bills
        /// ([ADR-0128](../../../docs/adr/0128-a-bill-splits-and-merges.md)).
        ///
        /// A move, not a self-transition: the source stops owing anything and the parts owe it
        /// instead, and `Split` being terminal is what stops the same food being charged twice.
        Split => "split",
        /// Fold this bill into another, which takes its lines.
        ///
        /// On the **absorbed** bill, which is the one that moves; the target stays `Open` and is not
        /// stepped, because it is the bill the cashier is standing in front of and it has not
        /// changed state by gaining lines.
        Merge => "merge",
    }
}

/// The lifecycle of a bill: `Open`, then `Settled` or terminal `Voided`, `Split` or `Merged`; a
/// `Settled` bill may still be voided whole (ADR-0184).
///
/// Distinct from [`Order`]: one order may split across several bills, and several orders may merge
/// into one. `Settle` being legal from `Open` alone is what makes `bill:settle` a one-time
/// transition (`docs/pos-spec.md` §14.4) a property of the type rather than of a lock.
#[derive(Debug, Clone, Copy)]
pub struct Bill;

impl StateMachine for Bill {
    type State = BillState;
    type Trigger = BillTrigger;
    const NAME: &'static str = "bill";

    fn initial() -> BillState {
        BillState::Open
    }

    fn triggers() -> &'static [BillTrigger] {
        BillTrigger::ALL
    }

    fn trigger_name(trigger: BillTrigger) -> &'static str {
        trigger.label()
    }

    fn next(from: BillState, trigger: BillTrigger) -> Option<BillState> {
        Some(match (from, trigger) {
            (BillState::Open, BillTrigger::Settle) => BillState::Settled,
            (BillState::Open, BillTrigger::Void)
            | (BillState::Settled, BillTrigger::VoidSettled) => BillState::Voided,
            (BillState::Open, BillTrigger::Reduce) => BillState::Open,
            (BillState::Open, BillTrigger::Split) => BillState::Split,
            (BillState::Open, BillTrigger::Merge) => BillState::Merged,
            _ => return None,
        })
    }

    fn is_terminal(state: BillState) -> bool {
        matches!(
            state,
            BillState::Voided | BillState::Split | BillState::Merged
        )
    }

    fn rank(state: BillState) -> u8 {
        match state {
            BillState::Open => 0,
            BillState::Settled => 1,
            BillState::Voided => 2,
            BillState::Split => 3,
            BillState::Merged => 4,
            BillState::Unspecified => u8::MAX,
        }
    }
}

// -----------------------------------------------------------------------------------------------
// Shift
// -----------------------------------------------------------------------------------------------

triggers! {
    /// What moves a cash shift toward close. The two steps are separate because the close is blind:
    /// the count is recorded before the variance is revealed (`docs/pos-spec.md` §6).
    ShiftTrigger {
        /// Record the counted amount, blind.
        Count => "count",
        /// Reveal the variance and lock the shift.
        Close => "close",
    }
}

/// The lifecycle of a cash shift: `Open → Counted → Closed`.
///
/// `Counted` is its own state because folding the blind count into the close would make the
/// blindness unverifiable afterwards, which defeats the fraud control it exists for.
#[derive(Debug, Clone, Copy)]
pub struct Shift;

impl StateMachine for Shift {
    type State = ShiftState;
    type Trigger = ShiftTrigger;
    const NAME: &'static str = "shift";

    fn initial() -> ShiftState {
        ShiftState::Open
    }

    fn triggers() -> &'static [ShiftTrigger] {
        ShiftTrigger::ALL
    }

    fn trigger_name(trigger: ShiftTrigger) -> &'static str {
        trigger.label()
    }

    fn next(from: ShiftState, trigger: ShiftTrigger) -> Option<ShiftState> {
        Some(match (from, trigger) {
            (ShiftState::Open, ShiftTrigger::Count) => ShiftState::Counted,
            (ShiftState::Counted, ShiftTrigger::Close) => ShiftState::Closed,
            _ => return None,
        })
    }

    fn is_terminal(state: ShiftState) -> bool {
        matches!(state, ShiftState::Closed)
    }

    fn rank(state: ShiftState) -> u8 {
        match state {
            ShiftState::Open => 0,
            ShiftState::Counted => 1,
            ShiftState::Closed => 2,
            ShiftState::Unspecified => u8::MAX,
        }
    }
}

/// The transition tables of all five machines, rendered as one Markdown document.
///
/// `docs/state-machines.md` is generated from this, and a test keeps the committed file identical to
/// what this returns — the "documentation table is generated" half of `docs/architecture.md` §5.
#[must_use]
pub fn render_all() -> String {
    let mut out = String::from(
        "# State machines\n\n\
         Generated from `crates/pos-core/src/machines.rs`. Do not edit by hand — run\n\
         `POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-core` to regenerate. A cell is the resulting\n\
         state's wire token, or `·` when the trigger is not valid in that state.\n\n",
    );
    out.push_str(&Table::render_markdown());
    out.push('\n');
    out.push_str(&Order::render_markdown());
    out.push('\n');
    out.push_str(&OrderLine::render_markdown());
    out.push('\n');
    out.push_str(&Bill::render_markdown());
    out.push('\n');
    out.push_str(&Shift::render_markdown());
    out
}

#[cfg(test)]
mod tests {
    use super::{Bill, Order, OrderLine, Shift, Table, render_all};
    use crate::state_machine::{StateMachine, check_invariants};
    use pos_proto::OrderLineState;

    #[test]
    fn table_satisfies_every_invariant() {
        check_invariants::<Table>();
    }

    #[test]
    fn order_satisfies_every_invariant() {
        check_invariants::<Order>();
    }

    #[test]
    fn order_line_satisfies_every_invariant() {
        check_invariants::<OrderLine>();
    }

    #[test]
    fn bill_satisfies_every_invariant() {
        check_invariants::<Bill>();
    }

    #[test]
    fn shift_satisfies_every_invariant() {
        check_invariants::<Shift>();
    }

    #[test]
    fn a_void_is_never_resurrected_by_a_later_edit() {
        // The concrete failure ADR-0029 exists to prevent: device A voids a line, device B edits it
        // later. Whichever order the two observations merge in, the line stays voided.
        let voided = OrderLineState::Voided;
        let edited = OrderLineState::Fired; // a later, higher-effort non-terminal edit
        assert_eq!(OrderLine::merge(voided, edited), OrderLineState::Voided);
        assert_eq!(OrderLine::merge(edited, voided), OrderLineState::Voided);
        assert_eq!(
            OrderLine::merge(OrderLine::merge(edited, voided), OrderLineState::Added),
            OrderLineState::Voided,
            "no sequence of later edits brings a voided line back"
        );
    }

    #[test]
    fn settling_twice_is_refused_with_a_named_error() {
        // Exclusive settlement (pos-spec.md §14.4) as a property of the machine, not a lock: the
        // second settle has no transition out of Settled.
        let settled = Bill::step(pos_proto::BillState::Open, super::BillTrigger::Settle)
            .expect("open bill settles");
        let second = Bill::step(settled, super::BillTrigger::Settle);
        let error = second.expect_err("a settled bill refuses a second settle");
        assert_eq!(error.machine, "bill");
        assert_eq!(error.from, "BILL_STATE_SETTLED");
        assert_eq!(error.trigger, "settle");
    }

    #[test]
    fn a_settled_bill_is_voided_whole_and_by_nothing_else() {
        // ADR-0184 decision 1: `Settled → Voided` by its own trigger, and `Voided` stays terminal.
        use super::BillTrigger;
        use pos_proto::BillState;
        assert_eq!(
            Bill::step(BillState::Settled, BillTrigger::VoidSettled),
            Ok(BillState::Voided)
        );
        assert!(!Bill::is_terminal(BillState::Settled));
        assert!(Bill::is_terminal(BillState::Voided));
        for trigger in BillTrigger::ALL {
            if *trigger != BillTrigger::VoidSettled {
                assert!(
                    Bill::step(BillState::Settled, *trigger).is_err(),
                    "{} leaves a settled bill alone",
                    trigger.label()
                );
            }
            assert!(Bill::step(BillState::Voided, *trigger).is_err());
        }
        for from in [BillState::Open, BillState::Split, BillState::Merged] {
            assert!(
                Bill::step(from, BillTrigger::VoidSettled).is_err(),
                "only a settled bill is voided after payment"
            );
        }
        assert_eq!(
            Bill::merge(BillState::Settled, BillState::Voided),
            BillState::Voided,
            "a void after payment survives a merge with the settle it undid"
        );
    }

    #[test]
    fn the_generated_table_matches_the_committed_doc() {
        // The generated-documentation half of architecture.md §5. If this fails after a deliberate
        // machine change, run `POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-core` to regenerate.
        let rendered = render_all();
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/state-machines.md");
        if std::env::var_os("POS_UPDATE_SNAPSHOTS").is_some() {
            std::fs::write(&path, &rendered).expect("write state-machine doc");
        }
        let committed = std::fs::read_to_string(&path)
            .expect("docs/state-machines.md exists; regenerate with POS_UPDATE_SNAPSHOTS=1");
        assert_eq!(
            rendered, committed,
            "docs/state-machines.md is stale; regenerate with POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-core"
        );
    }
}
