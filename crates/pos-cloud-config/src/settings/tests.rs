// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The settings resolution's tests, moved out of `settings.rs` to keep it under ADR-0170's size.

use std::sync::Mutex;

use pos_proto::ids::TenantId;
use pos_proto::locale::CountryCode;
use pos_proto::settings::{Confirm, ConfirmWhen, Setting, SettingScope, SettingShape};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;
use serde_json::json;

use super::{
    SettingRefusal, SettingValue, SettingsStore, SettingsStoreError, StorePlacement, confirmation,
    keeps_tokens, resolve_for_store, switch_without_people, tenant_layer_nodes, validate,
};

/// ADR-0260 decision 3: a scope's list never drops a token it held; deactivating is the way.
#[test]
fn an_order_types_list_keeps_every_token_its_scope_held() {
    let key = "order_channels.order_types";
    let before = json!([
        { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN" },
        { "order_type": "ORDER_TYPE_PICKUP", "base_order_type": "ORDER_TYPE_TAKEAWAY",
          "names": { "en": "Pick-up" } }
    ]);
    let setting = validate(key, SettingScope::Store, &before).expect("a sound list");
    assert_eq!(
        keeps_tokens(&setting, None, &before),
        Ok(()),
        "a first write"
    );
    let deactivated = json!([
        { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN" },
        { "order_type": "ORDER_TYPE_PICKUP", "base_order_type": "ORDER_TYPE_TAKEAWAY",
          "names": { "en": "Pick-up" }, "active": false }
    ]);
    assert_eq!(keeps_tokens(&setting, Some(&before), &deactivated), Ok(()));
    let dropped = json!([
        { "order_type": "ORDER_TYPE_DINE_IN", "base_order_type": "ORDER_TYPE_DINE_IN" }
    ]);
    assert_eq!(
        keeps_tokens(&setting, Some(&before), &dropped),
        Err(SettingRefusal::TokenDropped {
            setting_key: key.to_owned(),
            token: "ORDER_TYPE_PICKUP".to_owned(),
        })
    );
    let other = validate(
        "shift.no_shift_selling",
        SettingScope::Store,
        &json!(REFUSE),
    )
    .expect("a choice");
    assert_eq!(
        keeps_tokens(&other, Some(&json!(ALLOW)), &json!(REFUSE)),
        Ok(())
    );
}

const KEY: &str = "shift.no_shift_selling";
const REFUSE: &str = "NO_SHIFT_SELLING_REFUSE";
const ALLOW: &str = "NO_SHIFT_SELLING_ALLOW";

fn at(milliseconds: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(milliseconds).expect("a valid instant")
}

fn value(scope: SettingScope, scope_id: &str, token: &str, written: i64) -> SettingValue {
    SettingValue {
        setting_key: KEY.to_owned(),
        scope: Open::from_known(scope),
        scope_id: scope_id.to_owned(),
        value: json!(token),
        update_time: at(written),
        pack_country_code: None,
    }
}

fn placement() -> StorePlacement {
    StorePlacement {
        tenant_id: "tenant".to_owned(),
        brand_id: Some("brand".to_owned()),
        store_group_ids: vec!["north".to_owned(), "south".to_owned()],
        store_id: "store".to_owned(),
        country_code: Some(CountryCode::VN),
    }
}

fn resolved_token(values: &[SettingValue]) -> Option<(String, SettingScope, String)> {
    let resolved = resolve_for_store(values, &placement());
    let only = resolved.first()?;
    Some((
        only.value.as_str()?.to_owned(),
        only.scope,
        only.scope_id.clone(),
    ))
}

/// A setting whose `OWNER_ONE_PERSON` needs confirming, built here so the tests do not wait for
/// the register's first such entry.
fn drawer_owner() -> Setting {
    Setting {
        node: "example",
        field: "drawer_owner",
        shape: SettingShape::Choice {
            values: vec!["OWNER_SHARED", "OWNER_ONE_PERSON"],
            default: "OWNER_SHARED",
            preset: None,
        },
        scopes: &[SettingScope::Tenant, SettingScope::Store],
        since: "0.15.0",
        confirm: Some(Confirm {
            when: ConfirmWhen::Value("OWNER_ONE_PERSON"),
            notice: "settings.item.example.drawer_owner.confirm",
        }),
        summary: "Whose a drawer is.",
    }
}

#[test]
fn the_value_that_needs_confirming_is_refused_unless_its_notice_is_confirmed() {
    assert_eq!(
        confirmation(&drawer_owner(), &json!("OWNER_ONE_PERSON"), false),
        Err(SettingRefusal::ConfirmationRequired {
            setting_key: "example.drawer_owner".to_owned(),
            value: "OWNER_ONE_PERSON",
        })
    );
    assert_eq!(
        confirmation(&drawer_owner(), &json!("OWNER_ONE_PERSON"), true),
        Ok(Some("settings.item.example.drawer_owner.confirm"))
    );
}

#[test]
fn any_other_value_confirms_nothing_whatever_the_write_says() {
    for notice_confirmed in [false, true] {
        assert_eq!(
            confirmation(&drawer_owner(), &json!("OWNER_SHARED"), notice_confirmed),
            Ok(None)
        );
    }
    let register_entry = validate(KEY, SettingScope::Store, &json!(REFUSE)).expect("a value");
    assert_eq!(
        confirmation(&register_entry, &json!(REFUSE), true),
        Ok(None)
    );
}

#[test]
fn a_value_is_checked_against_the_register() {
    assert!(validate(KEY, SettingScope::Store, &json!(REFUSE)).is_ok());
    assert_eq!(
        validate("shift.no_such_thing", SettingScope::Store, &json!(REFUSE)),
        Err(SettingRefusal::UnknownSetting(
            "shift.no_such_thing".to_owned()
        ))
    );
    assert!(matches!(
        validate(KEY, SettingScope::Store, &json!("NO_SHIFT_SELLING_LATER")),
        Err(SettingRefusal::ValueNotAllowed { .. })
    ));
    assert!(matches!(
        validate(KEY, SettingScope::Store, &json!(true)),
        Err(SettingRefusal::ValueNotAllowed { .. })
    ));
    assert!(matches!(
        validate(KEY, SettingScope::Unspecified, &json!(REFUSE)),
        Err(SettingRefusal::ScopeNotAllowed { .. })
    ));
}

#[test]
fn the_most_specific_scope_wins() {
    let tenant = value(SettingScope::Tenant, "tenant", ALLOW, 1);
    let brand = value(SettingScope::Brand, "brand", REFUSE, 2);
    let group = value(SettingScope::StoreGroup, "north", ALLOW, 3);
    let store = value(SettingScope::Store, "store", REFUSE, 4);

    assert_eq!(
        resolved_token(std::slice::from_ref(&tenant)),
        Some((ALLOW.to_owned(), SettingScope::Tenant, "tenant".to_owned()))
    );
    assert_eq!(
        resolved_token(&[tenant.clone(), brand.clone()]),
        Some((REFUSE.to_owned(), SettingScope::Brand, "brand".to_owned()))
    );
    assert_eq!(
        resolved_token(&[tenant.clone(), brand.clone(), group.clone()]),
        Some((
            ALLOW.to_owned(),
            SettingScope::StoreGroup,
            "north".to_owned()
        ))
    );
    // The order values are listed in does not matter.
    assert_eq!(
        resolved_token(&[store, group, brand, tenant]),
        Some((REFUSE.to_owned(), SettingScope::Store, "store".to_owned()))
    );
}

#[test]
fn a_country_value_wins_over_the_brand_and_the_tenant_and_yields_to_a_group_and_the_store() {
    let tenant = value(SettingScope::Tenant, "tenant", ALLOW, 1);
    let brand = value(SettingScope::Brand, "brand", ALLOW, 2);
    // Written first, so neither the order of writing nor of listing decides it: the rank does.
    let country = value(SettingScope::Country, "VN", REFUSE, 0);
    assert_eq!(
        resolved_token(&[brand.clone(), country.clone(), tenant.clone()]),
        Some((REFUSE.to_owned(), SettingScope::Country, "VN".to_owned()))
    );
    let group = value(SettingScope::StoreGroup, "north", ALLOW, 0);
    assert_eq!(
        resolved_token(&[country.clone(), group]),
        Some((
            ALLOW.to_owned(),
            SettingScope::StoreGroup,
            "north".to_owned()
        ))
    );
    let store = value(SettingScope::Store, "store", ALLOW, 0);
    assert_eq!(
        resolved_token(&[country, store]),
        Some((ALLOW.to_owned(), SettingScope::Store, "store".to_owned()))
    );
}

#[test]
fn a_country_value_reaches_only_the_stores_that_published_that_country() {
    let japan = value(SettingScope::Country, "JP", REFUSE, 1);
    assert_eq!(resolved_token(std::slice::from_ref(&japan)), None);
    let vietnam = value(SettingScope::Country, "VN", REFUSE, 1);
    let unpublished = StorePlacement {
        country_code: None,
        ..placement()
    };
    assert!(resolve_for_store(&[vietnam], &unpublished).is_empty());
}

#[test]
fn where_no_country_value_is_written_a_stores_country_changes_nothing() {
    // Every subset of the four older scopes' values, resolved for a store with and without a
    // country: the answer before ADR-0318 is the answer after it.
    let older = [
        value(SettingScope::Tenant, "tenant", ALLOW, 1),
        value(SettingScope::Brand, "brand", REFUSE, 2),
        value(SettingScope::StoreGroup, "north", ALLOW, 3),
        value(SettingScope::StoreGroup, "south", REFUSE, 4),
        value(SettingScope::Store, "store", ALLOW, 5),
    ];
    let unpublished = StorePlacement {
        country_code: None,
        ..placement()
    };
    for mask in 0_u32..(1 << older.len()) {
        let values: Vec<SettingValue> = older
            .iter()
            .enumerate()
            .filter(|(index, _)| mask & (1 << index) != 0)
            .map(|(_, value)| value.clone())
            .collect();
        assert_eq!(
            resolve_for_store(&values, &placement()),
            resolve_for_store(&values, &unpublished),
            "mask {mask:05b}"
        );
    }
}

#[test]
fn the_scopes_rank_store_group_country_brand_tenant() {
    use super::scope_rank;
    let order = [
        SettingScope::Store,
        SettingScope::StoreGroup,
        SettingScope::Country,
        SettingScope::Brand,
        SettingScope::Tenant,
    ];
    let ranks: Vec<Option<u8>> = order.iter().map(|scope| scope_rank(*scope)).collect();
    assert_eq!(ranks, [Some(0), Some(1), Some(2), Some(3), Some(4)]);
    assert_eq!(scope_rank(SettingScope::Unspecified), None);
}

#[test]
fn of_two_groups_that_disagree_the_value_written_last_wins() {
    let north = value(SettingScope::StoreGroup, "north", REFUSE, 10);
    let south = value(SettingScope::StoreGroup, "south", ALLOW, 20);
    assert_eq!(
        resolved_token(&[north.clone(), south.clone()]),
        Some((
            ALLOW.to_owned(),
            SettingScope::StoreGroup,
            "south".to_owned()
        ))
    );
    assert_eq!(
        resolved_token(&[south, north]),
        Some((
            ALLOW.to_owned(),
            SettingScope::StoreGroup,
            "south".to_owned()
        ))
    );
}

#[test]
fn a_value_for_another_store_brand_group_or_tenant_does_not_reach_this_one() {
    let others = [
        value(SettingScope::Store, "another store", REFUSE, 1),
        value(SettingScope::StoreGroup, "west", REFUSE, 1),
        value(SettingScope::Brand, "another brand", REFUSE, 1),
        value(SettingScope::Tenant, "another tenant", REFUSE, 1),
        value(SettingScope::Country, "IN", REFUSE, 1),
    ];
    assert_eq!(resolved_token(&others), None, "the store runs its default");
}

#[test]
fn a_row_the_register_would_refuse_reaches_nobody() {
    let unknown = SettingValue {
        setting_key: "shift.no_such_thing".to_owned(),
        ..value(SettingScope::Store, "store", REFUSE, 1)
    };
    let bad_value = value(SettingScope::Store, "store", "NO_SHIFT_SELLING_LATER", 1);
    let unknown_scope = SettingValue {
        scope: Open::parse("SETTING_SCOPE_PLANET"),
        ..value(SettingScope::Store, "store", REFUSE, 1)
    };
    assert_eq!(resolved_token(&[unknown, bad_value, unknown_scope]), None);
}

#[test]
fn the_tenant_layer_gains_a_setting_and_keeps_what_else_it_holds() {
    let layer = json!({ "shift": { "a_field_written_by_hand": 7 }, "menu": { "kept": true } });
    let resolved = resolve_for_store(
        &[value(SettingScope::Brand, "brand", REFUSE, 1)],
        &placement(),
    );
    let nodes = tenant_layer_nodes(&layer, &resolved);
    assert_eq!(
        nodes,
        vec![(
            "shift".to_owned(),
            json!({ "a_field_written_by_hand": 7, "no_shift_selling": REFUSE })
        )],
        "only the settings nodes are written; `menu` is not touched"
    );
}

#[test]
fn the_permissions_switch_is_counted_where_no_people_node_sits_beside_it() {
    let switch = vec![("permissions".to_owned(), json!({ "enforced": true }))];
    let people = json!({ "permissions": { "staff": [] } });
    assert!(switch_without_people(&switch, &json!({})));
    assert!(switch_without_people(&switch, &serde_json::Value::Null));
    assert!(
        !switch_without_people(&switch, &people),
        "a people node is beside it"
    );
    // A switch somebody cleared still leaves the node, empty, so it still counts.
    let cleared = vec![("permissions".to_owned(), json!({}))];
    assert!(switch_without_people(&cleared, &json!({})));
    // A publish that writes no permissions node leaves nothing to count.
    let shift = vec![("shift".to_owned(), json!({ "no_shift_selling": REFUSE }))];
    assert!(!switch_without_people(&shift, &json!({})));
}

#[test]
fn a_cleared_setting_is_cleared_on_the_tenant_layer() {
    let layer = json!({ "shift": { "no_shift_selling": REFUSE } });
    assert_eq!(
        tenant_layer_nodes(&layer, &[]),
        vec![("shift".to_owned(), json!({}))],
        "an empty node reads as the defaults at the edge"
    );
}

#[test]
fn a_node_nothing_sets_is_not_created() {
    assert!(tenant_layer_nodes(&json!({}), &[]).is_empty());
    assert!(tenant_layer_nodes(&serde_json::Value::Null, &[]).is_empty());
}

/// An in-memory `SettingsStore`, pinning the seam's contract for the real adapter: a write
/// replaces the value at its key, a delete of an absent value is no error, and one tenant never
/// sees another's values.
#[derive(Default)]
struct FakeSettings {
    rows: Mutex<Vec<(TenantId, SettingValue)>>,
}

fn same_slot(a: &SettingValue, b: &SettingValue) -> bool {
    a.setting_key == b.setting_key && a.scope == b.scope && a.scope_id == b.scope_id
}

impl SettingsStore for FakeSettings {
    async fn list(&self, tenant_id: TenantId) -> Result<Vec<SettingValue>, SettingsStoreError> {
        let rows = self.rows.lock().expect("lock");
        let mut mine: Vec<SettingValue> = rows
            .iter()
            .filter(|(owner, _)| *owner == tenant_id)
            .map(|(_, value)| value.clone())
            .collect();
        mine.sort_by(|a, b| {
            (&a.setting_key, a.scope.as_wire(), &a.scope_id).cmp(&(
                &b.setting_key,
                b.scope.as_wire(),
                &b.scope_id,
            ))
        });
        Ok(mine)
    }

    async fn put(
        &self,
        tenant_id: TenantId,
        value: &SettingValue,
    ) -> Result<(), SettingsStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        rows.retain(|(owner, held)| !(*owner == tenant_id && same_slot(held, value)));
        rows.push((tenant_id, value.clone()));
        Ok(())
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        setting_key: &str,
        scope: SettingScope,
        scope_id: &str,
    ) -> Result<bool, SettingsStoreError> {
        let mut rows = self.rows.lock().expect("lock");
        let before = rows.len();
        rows.retain(|(owner, held)| {
            !(*owner == tenant_id
                && held.setting_key == setting_key
                && held.scope.known() == scope
                && held.scope_id == scope_id)
        });
        Ok(rows.len() < before)
    }
}

#[test]
fn a_written_value_replaces_the_last_at_its_scope_and_stays_with_its_tenant() {
    pos_fakes::executor::run_ready(async {
        let store = FakeSettings::default();
        let tenant = TenantId::new(Ulid::from_u128(1));
        let other = TenantId::new(Ulid::from_u128(2));
        store
            .put(tenant, &value(SettingScope::Store, "store", REFUSE, 1))
            .await
            .expect("put");
        store
            .put(tenant, &value(SettingScope::Store, "store", ALLOW, 2))
            .await
            .expect("put again");
        let listed = store.list(tenant).await.expect("list");
        assert_eq!(listed.len(), 1, "the second write replaced the first");
        assert_eq!(
            listed.first().map(|held| held.value.clone()),
            Some(json!(ALLOW))
        );
        assert!(store.list(other).await.expect("list").is_empty());

        assert!(
            store
                .delete(tenant, KEY, SettingScope::Store, "store")
                .await
                .expect("delete")
        );
        assert!(
            !store
                .delete(tenant, KEY, SettingScope::Store, "store")
                .await
                .expect("delete again"),
            "deleting what is not there is no error"
        );
    });
}
