// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The decision tests for a line taken back before or after the kitchen has it: a cancel or a
//! removal of an unsent line (ADR-0263), a change of quantity while it is still being taken, and
//! the refusals once it has fired.

use super::*;

#[test]
fn voiding_an_unfired_line_is_an_ordinary_cancel() {
    // Taking the order's permission, and no PIN and no ticket: the kitchen never saw it.
    let ctx = ctx_with(
        PermissionSet::EMPTY.with(Permission::AddLine),
        CapabilityContext::NONE,
    );
    let book = RecipeBook::new();
    let decision = decide_line(
        OrderLineState::Added,
        LineCommand::Void {
            pin_verified: false,
        },
        &ctx,
        &book,
    )
    .expect("cancel");
    assert_eq!(decision.next_state, OrderLineState::Voided);
    assert!(decision.effects.is_empty());
}

#[test]
fn a_line_still_being_taken_can_change_how_many() {
    // Taking the order's permission and no capability: changing the number on an order nobody
    // has started making is an ordinary edit, exactly like adding the line was.
    let ctx = ctx_with(
        PermissionSet::EMPTY.with(Permission::AddLine),
        CapabilityContext::NONE,
    );
    let book = RecipeBook::new();
    for state in [OrderLineState::Added, OrderLineState::Held] {
        let decision = decide_line(
            state,
            LineCommand::SetQuantity {
                quantity: Quantity::from_milli(3_000),
            },
            &ctx,
            &book,
        )
        .expect("an editable line takes a new quantity");
        assert_eq!(decision.next_state, state, "the line stays where it was");
        assert!(
            decision.stock_movements.is_empty(),
            "stock leaves at fire, and this line has not fired"
        );
        assert!(decision.effects.is_empty());
    }
}

#[test]
fn a_line_the_kitchen_is_already_making_cannot_change_how_many() {
    // The refusal is the machine's, not a permission's — there is no PIN that makes this legal,
    // because the food exists and stock moved against the old number. Void it and add a new line.
    let ctx = ctx_with(
        PermissionSet::EMPTY.with(Permission::VoidFiredLine),
        CapabilityContext::NONE,
    );
    let book = RecipeBook::new();
    for state in [OrderLineState::Fired, OrderLineState::Voided] {
        assert!(
            matches!(
                decide_line(
                    state,
                    LineCommand::SetQuantity {
                        quantity: Quantity::from_milli(2_000),
                    },
                    &ctx,
                    &book,
                ),
                Err(DomainError::Transition(_))
            ),
            "{state:?} must refuse an amend"
        );
    }
}

#[test]
fn a_line_the_kitchen_never_saw_comes_off_without_a_reason() {
    // ADR-0263: taking the order's permission, no PIN, no ticket and no stock.
    let ctx = ctx_with(
        PermissionSet::EMPTY.with(Permission::AddLine),
        CapabilityContext::NONE,
    );
    let book = RecipeBook::new();
    for state in [OrderLineState::Added, OrderLineState::Held] {
        let decision =
            decide_line(state, LineCommand::Remove, &ctx, &book).expect("an unsent line");
        assert_eq!(decision.next_state, OrderLineState::Voided);
        assert!(
            decision.effects.is_empty(),
            "nothing prints for a line never sent"
        );
        assert!(decision.stock_movements.is_empty(), "stock leaves at fire");
    }
}

#[test]
fn removing_a_line_needs_the_permission_that_added_it() {
    let ctx = ctx_with(PermissionSet::EMPTY, CapabilityContext::NONE);
    let book = RecipeBook::new();
    assert!(matches!(
        decide_line(OrderLineState::Added, LineCommand::Remove, &ctx, &book),
        Err(DomainError::PermissionDenied {
            permission: "sales.line.add"
        })
    ));
}

#[test]
fn a_sent_line_is_never_removed_only_voided() {
    // The refusal is the machine's: no permission makes a fired line removable.
    let ctx = ctx_with(
        PermissionSet::EMPTY
            .with(Permission::AddLine)
            .with(Permission::VoidFiredLine),
        CapabilityContext::NONE,
    );
    let book = RecipeBook::new();
    for state in [OrderLineState::Fired, OrderLineState::Voided] {
        assert!(
            matches!(
                decide_line(state, LineCommand::Remove, &ctx, &book),
                Err(DomainError::Transition(_))
            ),
            "{state:?} must refuse a removal"
        );
    }
}
