// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Refuses a removal from a committed snapshot.
//!
//! The snapshot files themselves are rendered by the crates that own them — `pos-proto`
//! writes `docs/snapshots/events.txt` from its own catalogue, and a test there fails when
//! the two disagree. This check answers the other question, which only git can: has
//! anything **disappeared** since the base branch?
//!
//! That distinction matters because the two failures need different remedies. A snapshot
//! that does not match its code is regenerated. A snapshot that lost a line means a
//! published contract was broken, and the remedy is to put it back and deprecate instead.
//!
//! # What may change and what may not
//!
//! A `field=` or event-type line may only be added. Those are contracts: an event type or
//! a payload field, once published, may be added to but never renamed or removed
//! (`docs/naming-and-api.md` §1, §13). An older edge that has been offline for a week
//! still expects them.
//!
//! A `schema_version=` line may change, because bumping one is a deliberate act that
//! already carries its own obligations — a mandatory upgrade note in the changelog, and
//! two releases running in parallel.
//!
//! The permission snapshot (`docs/snapshots/permissions.txt`) follows the same shape: a
//! bare permission id is the contract — a role synced from an older cloud may still
//! reference it, so it may be added but never removed (deprecate instead) — while the
//! tabbed metadata lines (`group=`, `risk=`, `pin_required=`, `default_role=`) are
//! mutable, because re-grouping a permission or adjusting a default role is a deliberate
//! change to a seed, not a broken contract.
//!
//! The capability snapshot (`docs/snapshots/capabilities.txt`) is the same again: a bare
//! flag key is a term in the configuration document a synced edge reads, so it may not
//! disappear, while its tabbed `default=` may change (a default change owes an upgrade
//! note, but is allowed).
//!
//! The settings snapshot (`docs/snapshots/settings.txt`) follows it too
//! ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
//! decision 9): a bare setting key and its `kind=`, `value=` and `scope=` lines are contracts — a
//! value stored in the cloud and an edge on an older release both rely on them — while its tabbed
//! `default=`, `preset=` and `since=` may change, and so may a whole number's `min=`, `max=` and
//! `unit=` (the comment on `MUTABLE_KEYS` says why).
//!
//! The action snapshot (`docs/snapshots/actions.txt`) follows it too
//! ([ADR-0191](../../../docs/adr/0191-every-act-is-in-a-typed-catalogue.md) decision 4): a bare
//! action id, its `effect=` and its `param=` lines are contracts — a published package names the
//! act, may bind it as a reaction by its effect, and binds its parameters — while its tabbed
//! `frequency=`, `route=`, `permission=`, `refusal=` and `since=` may change, because the edge, not
//! the package, holds what an act calls and what it needs.
//!
//! The component snapshot (`docs/snapshots/components.txt`) follows it too
//! ([ADR-0190](../../../docs/adr/0190-a-screen-is-drawn-from-the-package.md) decision 2): a bare
//! component id and its `property=`, `children=`, `supplies=` and `device_class=` lines are
//! contracts — a published package names the component, gives it those properties and draws it on
//! those classes — while its tabbed `reads=`, `fallback=` and `since=` may change.
//!
//! The route snapshot (`docs/snapshots/routes.txt`) has no mutable half at all: every
//! line is `METHOD /path`, and every line is a contract
//! ([ADR-0111](../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)). A till
//! that has not updated still calls the route it was built against, and the edge's asset
//! fallback answers an unmatched path with `200 text/html` rather than `404` — so a rename
//! reaches the operator as a JSON parse error naming neither the route nor the release
//! that moved it. The `pos-edge-version` header that record introduces compares one-sidedly
//! on the strength of this file; a route is deprecated in place instead.
//!
//! # Until launch
//!
//! Nothing is published before launch, so a line may be removed until a schema baseline is frozen
//! ([ADR-0352](../../../docs/adr/0352-what-is-published-starts-at-launch-and-code-for-earlier-data-is-removed.md)
//! decision 2). Each removed line is named in `docs/snapshots/removed-before-launch.txt`, so the pull
//! request shows it to the reviewer who approves it; one that is not named is refused as ever. From
//! launch the file counts for nothing.

use std::collections::BTreeSet;
use std::path::Path;

use super::{Error, base_ref, read_at_ref, repo_root};
use crate::Finding;

/// Snapshot files under this check's protection.
const SNAPSHOTS: &[&str] = &[
    "docs/snapshots/events.txt",
    "docs/snapshots/permissions.txt",
    "docs/snapshots/capabilities.txt",
    "docs/snapshots/routes.txt",
    "docs/snapshots/settings.txt",
    "docs/snapshots/actions.txt",
    "docs/snapshots/components.txt",
    "docs/snapshots/config_nodes.txt",
];

/// Tab-prefixed metadata keys that may change or disappear without breaking a contract.
const MUTABLE_KEYS: &[&str] = &[
    "\tschema_version=",
    "\tgroup=",
    "\trisk=",
    "\tpin_required=",
    "\tdefault_role=",
    "\tdefault=",
    "\tsince=",
    "\tpreset=",
    // A whole-number setting's bounds and unit. Not contracts, because nothing outside the cloud
    // holds a value against them: the cloud checks every value against the register when it is
    // written, and again when it resolves what reaches a store, so a stored value outside new
    // bounds is passed over, and the store runs what a less specific scope sets, or its default.
    // The unit only tells the console how to name the number; what the number means is fixed by
    // the field and its reader at the edge. Moving a bound is then a decision about a policy, owed
    // an upgrade note, as a default is.
    "\tmin=",
    "\tmax=",
    "\tunit=",
    // An act's frequency, the routes it calls, what it needs and what the till can predict: the
    // edge's and the tap budget's, not a package's (ADR-0191 decision 4).
    "\tfrequency=",
    "\troute=",
    "\tpermission=",
    "\trefusal=",
    // How a config node comes to be (ADR-0344 decision 2); its key is the contract.
    "\torigin=",
    // What a component reads, what it falls back to: the till's, not a package's (ADR-0190
    // decision 2).
    "\treads=",
    "\tfallback=",
];

/// Lines whose disappearance is a deliberate change rather than a broken contract.
fn is_mutable(line: &str) -> bool {
    line.starts_with('#') || MUTABLE_KEYS.iter().any(|key| line.contains(key))
}

/// Why the removed line mattered, in the terms of the file it was removed from.
///
/// One hint for every snapshot would have to be vague enough to cover all of them, and a vague
/// hint is the kind a reader skips. The remedy is the same in each case — deprecate in place —
/// but *who breaks* differs, and naming them is what makes the remedy land.
fn hint_for(path: &str) -> &'static str {
    if path.ends_with("components.txt") {
        "a published component is a contract: deprecate it, but do not rename or remove it, one \
         of its properties or tokens, the parameters it supplies or a device class it is drawn on \
         — a published package names it and gives it those properties (ADR-0190)"
    } else if path.ends_with("actions.txt") {
        "a published act is a contract: deprecate it, but do not rename or remove it, change its \
         effect class or drop one of its parameters — a published package names it and binds its \
         parameters (ADR-0191)"
    } else if path.ends_with("settings.txt") {
        "a published setting is a contract: deprecate it, but do not rename or remove it, one of \
         its values or one of its scopes — a value stored in the cloud names it, and an edge on an \
         older release still reads it (ADR-0160)"
    } else if path.ends_with("config_nodes.txt") {
        "a published config node is a contract: deprecate it, but do not rename or remove it — a \
         store's document carries it, and an edge on an older release still reads it (ADR-0344)"
    } else if path.ends_with("routes.txt") {
        "a published edge route is a contract: deprecate it in place, but do not rename or \
         remove it — a till that has not updated still calls it, and the asset fallback answers \
         an unmatched path with 200 text/html, so the operator sees a parse error naming neither \
         the route nor the release that moved it (ADR-0111)"
    } else {
        "a published event type or payload field is a contract: add to it, \
         or deprecate it for at least two releases, but do not remove it — \
         an edge that has been offline for a week still expects it"
    }
}

/// The lines removed before launch, each as `<snapshot file>: <line>`.
const REMOVED: &str = "docs/snapshots/removed-before-launch.txt";

/// Where the marker of launch lies, beside either schema baseline (ADR-0350).
const FROZEN: &[&str] = &[
    "crates/adapters/store-postgres/migrations/FROZEN",
    "crates/adapters/store-sqlite/migrations/FROZEN",
];

/// Whether either baseline is frozen, here or on the base.
fn launched(root: &Path, base: &str) -> Result<bool, Error> {
    for marker in FROZEN {
        if root.join(marker).exists() || read_at_ref(root, base, marker)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The entries of the file of removals: every line that is neither empty nor a comment, and none once
/// launched.
fn named(text: &str, launched: bool) -> BTreeSet<String> {
    if launched {
        return BTreeSet::new();
    }
    text.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// How the file of removals names `line` of the snapshot at `path`.
fn entry(path: &str, line: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    format!("{file}: {line}")
}

/// Compares each snapshot against the base ref.
pub fn run(args: &[String]) -> Result<Vec<Finding>, Error> {
    let base = base_ref(args);
    let root = repo_root();
    let mut findings = Vec::new();
    let named = named(
        &std::fs::read_to_string(root.join(REMOVED)).unwrap_or_default(),
        launched(&root, &base)?,
    );

    for path in SNAPSHOTS {
        let Some(previous) = read_at_ref(&root, &base, path)? else {
            // Not present on the base branch, so this pull request introduces it.
            // Nothing can have been removed from a file that did not exist.
            continue;
        };
        let current = std::fs::read_to_string(root.join(path)).unwrap_or_default();

        let before: BTreeSet<&str> = previous.lines().filter(|l| !is_mutable(l)).collect();
        let after: BTreeSet<&str> = current.lines().filter(|l| !is_mutable(l)).collect();

        for removed in before.difference(&after) {
            if named.contains(&entry(path, removed)) {
                continue;
            }
            findings.push(
                Finding::new(
                    *path,
                    "snapshot",
                    format!("`{removed}` was removed from the snapshot"),
                )
                .with_hint(hint_for(path)),
            );
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::{entry, is_mutable, named};

    #[test]
    fn a_removal_is_named_with_its_file_and_its_whole_line() {
        let text = "# why\n\nevents.txt: store.chain.anchored\tfield=unchained\n";
        let named = named(text, false);
        assert_eq!(named.len(), 1);
        let line = "store.chain.anchored\tfield=unchained";
        assert!(named.contains(&entry("docs/snapshots/events.txt", line)));
        assert!(!named.contains(&entry("docs/snapshots/settings.txt", line)));
        assert!(!named.contains(&entry("docs/snapshots/events.txt", "store.chain.anchored")));
    }

    #[test]
    fn from_launch_a_named_removal_counts_for_nothing() {
        assert!(named("events.txt: gone\n", true).is_empty());
    }

    #[test]
    fn a_field_line_is_a_contract() {
        assert!(!is_mutable("sales.order.opened\tfield=order_id"));
    }

    #[test]
    fn a_version_line_may_change() {
        // Bumping a schema version is deliberate and already carries a mandatory
        // upgrade note, so it does not need this gate as well.
        assert!(is_mutable("sales.order.opened\tschema_version=1"));
    }

    #[test]
    fn a_removed_route_is_explained_as_a_route() {
        // The hint is the whole message a contributor acts on. Handing them the event-catalogue
        // sentence for a renamed route sends them looking for a payload field that does not exist.
        assert!(super::hint_for("docs/snapshots/routes.txt").contains("edge route"));
        assert!(super::hint_for("docs/snapshots/events.txt").contains("event type"));
    }

    #[test]
    fn comments_are_ignored() {
        assert!(is_mutable("# Event catalogue snapshot. Generated."));
    }

    #[test]
    fn a_bare_permission_id_is_a_contract() {
        // No tab: the id itself, which a role synced from an older cloud may still name.
        assert!(!is_mutable("billing.bill.void"));
    }

    #[test]
    fn permission_metadata_may_change() {
        // Re-grouping a permission or adjusting a default role is a deliberate change to a
        // seed, not a broken contract, so these do not need the removal gate.
        assert!(is_mutable("billing.bill.void\tgroup=BILLING"));
        assert!(is_mutable("billing.bill.void\trisk=HIGH"));
        assert!(is_mutable("billing.bill.void\tpin_required=true"));
        assert!(is_mutable("billing.bill.void\tdefault_role=OWNER"));
    }

    #[test]
    fn a_bare_capability_key_is_a_contract() {
        assert!(!is_mutable("tables_enabled"));
    }

    #[test]
    fn a_capability_default_may_change() {
        assert!(is_mutable("tables_enabled\tdefault=true"));
    }

    #[test]
    fn a_setting_its_values_and_its_scopes_are_contracts() {
        assert!(!is_mutable("shift.no_shift_selling"));
        assert!(!is_mutable(
            "shift.no_shift_selling\tkind=SETTING_KIND_CHOICE"
        ));
        assert!(!is_mutable(
            "shift.no_shift_selling\tvalue=NO_SHIFT_SELLING_REFUSE"
        ));
        assert!(!is_mutable(
            "shift.no_shift_selling\tscope=SETTING_SCOPE_STORE"
        ));
    }

    #[test]
    fn a_setting_default_and_release_may_change() {
        assert!(is_mutable(
            "shift.no_shift_selling\tdefault=NO_SHIFT_SELLING_ALLOW"
        ));
        assert!(is_mutable("shift.no_shift_selling\tsince=0.14.1"));
        assert!(is_mutable(
            "shift.no_shift_selling\tpreset=NO_SHIFT_SELLING_REFUSE"
        ));
    }

    #[test]
    fn a_whole_numbers_bounds_and_unit_may_change() {
        assert!(is_mutable("session.lockout_attempts\tmin=1"));
        assert!(is_mutable("session.lockout_attempts\tmax=20"));
        assert!(is_mutable(
            "session.lockout_attempts\tunit=SETTING_UNIT_COUNT"
        ));
        // The kind stays a contract: a stored number is not a token.
        assert!(!is_mutable(
            "session.lockout_attempts\tkind=SETTING_KIND_INT"
        ));
    }

    #[test]
    fn a_removed_setting_is_explained_as_a_setting() {
        assert!(super::hint_for("docs/snapshots/settings.txt").contains("setting"));
    }

    #[test]
    fn an_act_keeps_its_effect_and_params_and_may_move_its_route() {
        assert!(super::hint_for("docs/snapshots/actions.txt").contains("act"));
        assert!(!is_mutable(
            "billing.bill.settle\teffect=ACTION_EFFECT_MONEY"
        ));
        assert!(!is_mutable(
            "billing.bill.settle\tparam=bill_id:ACTION_PARAM_KIND_ID:required"
        ));
        assert!(is_mutable(
            "billing.bill.settle\troute=POST /api/bills/{id}/settle"
        ));
        assert!(is_mutable("billing.bill.settle\trefusal=DRAWER_COUNTED"));
    }

    #[test]
    fn a_component_keeps_its_properties_and_classes_and_may_change_its_fallback() {
        assert!(super::hint_for("docs/snapshots/components.txt").contains("component"));
        assert!(!is_mutable(
            "action_button\tproperty=action:PROPERTY_KIND_ACTION:required"
        ));
        assert!(!is_mutable("action_button\tsupplies=order_id"));
        assert!(!is_mutable("stack\tdevice_class=DEVICE_CLASS_PHONE"));
        assert!(is_mutable("action_button\treads=subject"));
        assert!(is_mutable("text\tfallback=stack"));
        assert!(is_mutable("text\tsince=0.14.1"));
    }
}
