// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The write rule for anything stored as a parent pointer
//! ([ADR-0288](../../../docs/adr/0288-a-display-category-may-have-a-parent.md)).
//!
//! A display category may sit under another, and a menu may inherit from another. Both are stored
//! as one nullable parent id per row, and both must stay a tree: no cycle, and no branch deeper than
//! a fixed number of levels. A check constraint cannot see other rows, so the cloud checks the rule
//! here, before it stores the row, on the rows as they would stand after the write.

use std::collections::{BTreeMap, BTreeSet};

/// One node as the rule reads it: its identity and its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeLink<K> {
    /// The node.
    pub id: K,
    /// The node it sits under, or `None` at the top.
    pub parent: Option<K>,
}

/// Why a new or changed node may not be stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeRefusal {
    /// The parent is not one of the nodes.
    ParentNotFound,
    /// The parent is the node itself, or sits under it.
    Cycle,
    /// The branch would hold more levels than allowed.
    TooDeep,
}

/// Why `change` may not be stored among `links` as they stand, or `None` when it may.
///
/// `links` are the nodes before the write, with the changed node among them or not (a new one is
/// not). `max_levels` counts the top as level one. Every walk keeps a visited set, so rows that are
/// already broken cannot make it loop.
#[must_use]
pub fn tree_change_refusal<K: Ord + Copy>(
    links: &[TreeLink<K>],
    change: TreeLink<K>,
    max_levels: usize,
) -> Option<TreeRefusal> {
    let mut parents: BTreeMap<K, Option<K>> = BTreeMap::new();
    for link in links.iter().chain(core::iter::once(&change)) {
        parents.insert(link.id, link.parent);
    }
    let mut level: usize = 1;
    if let Some(parent) = change.parent {
        if parent == change.id {
            return Some(TreeRefusal::Cycle);
        }
        if !parents.contains_key(&parent) {
            return Some(TreeRefusal::ParentNotFound);
        }
        let mut cursor = Some(parent);
        let mut seen = BTreeSet::new();
        while let Some(current) = cursor {
            if current == change.id {
                return Some(TreeRefusal::Cycle);
            }
            if !seen.insert(current) {
                break;
            }
            level += 1;
            cursor = parents.get(&current).copied().flatten();
        }
    }
    (level + height_below(change.id, &parents) > max_levels).then_some(TreeRefusal::TooDeep)
}

/// How many levels sit below `id`: zero for a leaf.
fn height_below<K: Ord + Copy>(id: K, parents: &BTreeMap<K, Option<K>>) -> usize {
    let mut children: BTreeMap<K, Vec<K>> = BTreeMap::new();
    for (child, parent) in parents {
        if let Some(parent) = parent {
            children.entry(*parent).or_default().push(*child);
        }
    }
    let mut height = 0;
    let mut frontier = vec![id];
    let mut seen = BTreeSet::from([id]);
    loop {
        let next: Vec<K> = frontier
            .iter()
            .filter_map(|node| children.get(node))
            .flatten()
            .copied()
            .filter(|child| seen.insert(*child))
            .collect();
        if next.is_empty() {
            return height;
        }
        height += 1;
        frontier = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn link(id: u8, parent: Option<u8>) -> TreeLink<u8> {
        TreeLink { id, parent }
    }

    /// 1 > 2 > 3, and 4 at the top.
    fn chain() -> Vec<TreeLink<u8>> {
        vec![
            link(1, None),
            link(2, Some(1)),
            link(3, Some(2)),
            link(4, None),
        ]
    }

    #[test]
    fn a_top_level_node_and_a_child_within_the_limit_are_accepted() {
        assert_eq!(tree_change_refusal(&chain(), link(5, None), 4), None);
        assert_eq!(tree_change_refusal(&chain(), link(5, Some(3)), 4), None);
    }

    #[test]
    fn a_node_under_itself_or_under_its_descendant_is_a_cycle() {
        assert_eq!(
            tree_change_refusal(&chain(), link(1, Some(1)), 4),
            Some(TreeRefusal::Cycle)
        );
        assert_eq!(
            tree_change_refusal(&chain(), link(1, Some(3)), 9),
            Some(TreeRefusal::Cycle)
        );
    }

    #[test]
    fn an_unknown_parent_is_refused() {
        assert_eq!(
            tree_change_refusal(&chain(), link(5, Some(9)), 4),
            Some(TreeRefusal::ParentNotFound)
        );
    }

    #[test]
    fn a_branch_deeper_than_the_limit_is_refused_counting_the_levels_below() {
        assert_eq!(
            tree_change_refusal(&chain(), link(5, Some(3)), 3),
            Some(TreeRefusal::TooDeep)
        );
        // Moving 1 (with 2 and 3 below it) under 4 makes four levels.
        assert_eq!(
            tree_change_refusal(&chain(), link(1, Some(4)), 3),
            Some(TreeRefusal::TooDeep)
        );
        assert_eq!(tree_change_refusal(&chain(), link(1, Some(4)), 4), None);
    }

    #[test]
    fn rows_that_already_loop_do_not_hang_the_check() {
        let broken = vec![link(1, Some(2)), link(2, Some(1)), link(3, None)];
        assert_eq!(
            tree_change_refusal(&broken, link(4, Some(1)), 9),
            None,
            "a loop the change does not pass through is not this write's refusal"
        );
    }
}
