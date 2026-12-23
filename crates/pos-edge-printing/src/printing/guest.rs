// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a guest's paper prints of a line's options: never a kitchen-only note, and a portion of a
//! split group as a fraction
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decisions 7 and 8).
//!
//! Both are read from the store's menu at print time, by the group each choice records, so the line
//! event carries neither flag. A choice whose group the menu no longer holds is taken as kitchen-only:
//! a note that might be one stays off the guest's paper (`countries/vn/CONFORMANCE.md` R14), and it
//! gets no fraction. A flat modifier is left off when every group of the line's item that offers it is
//! kitchen-only; a line whose item the menu no longer holds prints its flat modifiers as before.

use std::borrow::Cow;

use pos_proto::ids::ModifierGroupId;
use pos_proto::menu::{MenuCatalog, MenuModifierGroup, ModifierChoice};
use pos_proto::text::DisplayName;

use crate::app::{EdgeSession, ReceiptLine};

/// `lines` without what only the kitchen reads: borrowed unchanged when no line has any.
pub(super) fn guest_lines<'a>(
    session: &EdgeSession,
    lines: &'a [ReceiptLine],
) -> Cow<'a, [ReceiptLine]> {
    let menu = &session.menu;
    if !lines.iter().any(|line| has_kitchen_only(menu, line)) {
        return Cow::Borrowed(lines);
    }
    Cow::Owned(
        lines
            .iter()
            .map(|line| {
                let mut line = line.clone();
                line.modifier_choices = guest_choices(menu, &line.modifier_choices);
                let kept: Vec<bool> = line
                    .modifier_menu_item_ids
                    .iter()
                    .map(|id| !flat_kitchen_only(menu, line.menu_item_id, *id))
                    .collect();
                let mut keep = kept.iter().copied();
                line.modifier_menu_item_ids
                    .retain(|_| keep.next().unwrap_or(true));
                let mut keep = kept.iter().copied();
                line.modifier_display_names
                    .retain(|_| keep.next().unwrap_or(true));
                line
            })
            .collect(),
    )
}

/// `lines` with each choice of a split group named as its portion, "½ Margherita" for one of two:
/// borrowed unchanged when no line has one.
pub(super) fn portioned<'a>(
    session: &EdgeSession,
    lines: Cow<'a, [ReceiptLine]>,
) -> Cow<'a, [ReceiptLine]> {
    let menu = &session.menu;
    let any = lines.iter().any(|line| {
        line.modifier_choices
            .iter()
            .any(|choice| portion(menu, line, choice).is_some())
    });
    if !any {
        return lines;
    }
    let mut lines = lines.into_owned();
    for line in &mut lines {
        let fractions: Vec<Option<String>> = line
            .modifier_choices
            .iter()
            .map(|choice| portion(menu, line, choice))
            .collect();
        for (choice, fraction) in line.modifier_choices.iter_mut().zip(fractions) {
            if let Some(fraction) = fraction {
                choice.display_name =
                    DisplayName::new(format!("{fraction} {}", choice.display_name.as_str()));
            }
        }
    }
    Cow::Owned(lines)
}

fn group(menu: &MenuCatalog, id: ModifierGroupId) -> Option<&MenuModifierGroup> {
    menu.modifier_groups()
        .iter()
        .find(|group| group.modifier_group_id == id)
}

/// Whether a choice is for the kitchen only: its group says so, or the menu no longer has it.
fn choice_kitchen_only(menu: &MenuCatalog, choice: &ModifierChoice) -> bool {
    choice
        .modifier_group_id
        .is_some_and(|id| group(menu, id).is_none_or(|group| group.kitchen_only))
}

fn flat_kitchen_only(
    menu: &MenuCatalog,
    item: pos_proto::ids::MenuItemId,
    modifier: pos_proto::ids::MenuItemId,
) -> bool {
    let offering: Vec<_> = menu
        .groups_for(item)
        .into_iter()
        .filter(|group| group.member_menu_item_ids.contains(&modifier))
        .collect();
    !offering.is_empty() && offering.iter().all(|group| group.kitchen_only)
}

fn has_kitchen_only(menu: &MenuCatalog, line: &ReceiptLine) -> bool {
    line.modifier_choices
        .iter()
        .any(|choice| choice_kitchen_only(menu, choice))
        || line
            .modifier_menu_item_ids
            .iter()
            .any(|id| flat_kitchen_only(menu, line.menu_item_id, *id))
}

/// The choices without each kitchen-only one and everything chosen under it, parents re-indexed.
fn guest_choices(menu: &MenuCatalog, choices: &[ModifierChoice]) -> Vec<ModifierChoice> {
    // Each choice's new index, or `None` once it or a parent is dropped. A parent comes first.
    let mut placed: Vec<Option<u16>> = Vec::with_capacity(choices.len());
    let mut kept = Vec::new();
    for choice in choices {
        let parent = choice
            .parent_index
            .map(|index| placed.get(usize::from(index)).copied().flatten());
        let dropped = matches!(parent, Some(None)) || choice_kitchen_only(menu, choice);
        if dropped {
            placed.push(None);
            continue;
        }
        placed.push(u16::try_from(kept.len()).ok());
        kept.push(ModifierChoice {
            parent_index: parent.flatten(),
            ..choice.clone()
        });
    }
    kept
}

/// The fraction a choice of a split group prints before its name: "½" for one of two, "1/N" for one
/// of N, the count being the group's maximum on the item or option it was chosen for.
fn portion(menu: &MenuCatalog, line: &ReceiptLine, choice: &ModifierChoice) -> Option<String> {
    choice_portion(menu, line.menu_item_id, &line.modifier_choices, choice)
}

/// [`portion`] for a choice among `choices` on a line of `item`: the kitchen ticket reads the same
/// fraction the receipt prints.
pub(super) fn choice_portion(
    menu: &MenuCatalog,
    item: pos_proto::ids::MenuItemId,
    choices: &[ModifierChoice],
    choice: &ModifierChoice,
) -> Option<String> {
    let group = group(menu, choice.modifier_group_id?)?;
    if !group.split {
        return None;
    }
    let owner = choice
        .parent_index
        .and_then(|index| choices.get(usize::from(index)))
        .map_or(item, |parent| parent.menu_item_id);
    let count = menu
        .get(owner)
        .and_then(|entry| {
            entry
                .modifier_assignments
                .iter()
                .find(|assignment| assignment.modifier_group_id == group.modifier_group_id)
        })
        .map_or(group.max_select, |assignment| assignment.max_select);
    match count {
        0 | 1 => None,
        2 => Some("½".to_owned()),
        n => Some(format!("1/{n}")),
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use pos_proto::ids::{MenuItemId, ModifierGroupId, TaxClassId};
    use pos_proto::menu::{MenuCatalog, MenuEntry, MenuModifierGroup, ModifierChoice};
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::quantity::Quantity;
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;

    use super::{guest_lines, portioned};
    use crate::app::{EdgeSession, ReceiptLine};

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    fn group(n: u128) -> ModifierGroupId {
        ModifierGroupId::new(Ulid::from_u128(n))
    }

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    fn choice(
        n: u128,
        name: &str,
        from: Option<u128>,
        parent_index: Option<u16>,
    ) -> ModifierChoice {
        ModifierChoice {
            menu_item_id: item(n),
            modifier_group_id: from.map(group),
            quantity: 1,
            parent_index,
            unit_price: vnd(0),
            display_name: DisplayName::new(name),
        }
    }

    /// A half-and-half pizza (500) with a split "Halves" group of two (700) and a kitchen-only
    /// "Notes" group (701) offering "No onion" (830).
    fn session() -> EdgeSession {
        let entry = |n, name: &str| {
            MenuEntry::new(
                item(n),
                DisplayName::new(name),
                vnd(0),
                TaxClassId::new(Ulid::from_u128(1)),
            )
        };
        let mut halves = MenuModifierGroup::new(
            group(700),
            DisplayName::new("Halves"),
            (2, 2),
            vec![item(820), item(821)],
        );
        halves.split = true;
        let mut notes = MenuModifierGroup::new(
            group(701),
            DisplayName::new("Notes"),
            (0, 3),
            vec![item(830)],
        );
        notes.kitchen_only = true;
        let menu = MenuCatalog::new()
            .with(entry(500, "Half and half").with_modifier_groups(vec![group(700), group(701)]))
            .with_modifier_group(halves)
            .with_modifier_group(notes);
        EdgeSession::bootstrap().with_menu(menu)
    }

    fn pizza(choices: Vec<ModifierChoice>) -> ReceiptLine {
        ReceiptLine {
            menu_item_id: item(500),
            display_name: DisplayName::new("Half and half"),
            quantity: Quantity::ONE,
            unit_price: vnd(300_000),
            line_total: vnd(300_000),
            modifier_display_names: vec![DisplayName::new("No onion")],
            modifier_menu_item_ids: vec![item(830)],
            modifier_choices: choices,
        }
    }

    fn names(line: &ReceiptLine) -> Vec<(&str, Option<u16>)> {
        line.modifier_choices
            .iter()
            .map(|choice| (choice.display_name.as_str(), choice.parent_index))
            .collect()
    }

    #[test]
    fn a_kitchen_only_note_and_what_was_chosen_under_it_stay_off_the_guests_paper() {
        let session = session();
        let lines = [pizza(vec![
            choice(830, "No onion", Some(701), None),
            choice(831, "Really none", None, Some(0)),
            choice(820, "Margherita", Some(700), None),
            choice(821, "Marinara", Some(700), None),
            // A group the menu no longer has: maybe a note, so it stays off too.
            choice(840, "Old note", Some(799), Some(3)),
        ])];
        let guest = guest_lines(&session, &lines);
        let line = guest.first().expect("the line prints");
        assert_eq!(names(line), [("Margherita", None), ("Marinara", None)]);
        assert!(
            line.modifier_display_names.is_empty(),
            "the flat note is gone too"
        );
        assert!(line.modifier_menu_item_ids.is_empty());
    }

    #[test]
    fn a_half_prints_as_a_half_and_nothing_else_is_renamed() {
        let session = session();
        let lines = [pizza(vec![
            choice(820, "Margherita", Some(700), None),
            choice(821, "Marinara", Some(700), None),
        ])];
        let guest = guest_lines(&session, &lines);
        let printed = portioned(&session, guest);
        let line = printed.first().expect("the line prints");
        assert_eq!(names(line), [("½ Margherita", None), ("½ Marinara", None)]);

        let plain = [ReceiptLine {
            modifier_display_names: Vec::new(),
            modifier_menu_item_ids: Vec::new(),
            ..pizza(Vec::new())
        }];
        assert!(matches!(guest_lines(&session, &plain), Cow::Borrowed(_)));
        assert!(matches!(
            portioned(&session, Cow::Borrowed(&plain[..])),
            Cow::Borrowed(_)
        ));
    }
}
