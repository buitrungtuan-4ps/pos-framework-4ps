// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The custom-value projection (ADR-0194 decision 3, migration 0092).

use pos_ports::event_store::LogPosition;
use pos_proto::Ulid;
use pos_proto::ids::{EventId, StoreId, TenantId};
use store_postgres::{CustomValueWrite, PostgresStore, SubjectHolderRow};

use super::{block_on, prepared};

/// Where the event `id` stands: any place will do, the cursor keeps it as it is given.
fn at_event(id: u128) -> LogPosition {
    LogPosition {
        position: 7,
        event_id: EventId::new(Ulid::from_u128(id)),
    }
}

fn upsert(object_id: &str, field: &str, value: &str) -> CustomValueWrite {
    upsert_with(object_id, field, value, None)
}

/// The same write, for an object whose personal values a subject record holds.
fn upsert_for_subject(object_id: &str, field: &str, value: &str) -> CustomValueWrite {
    upsert_with(object_id, field, value, Some("SUBJECT0000000000000000AA"))
}

fn upsert_with(
    object_id: &str,
    field: &str,
    value: &str,
    subject: Option<&str>,
) -> CustomValueWrite {
    CustomValueWrite::Upsert {
        object_id: object_id.to_owned(),
        custom_field_id: field.to_owned(),
        object: Some("DATA_OBJECT_ORDER".to_owned()),
        object_type_id: None,
        value_json: value.to_owned(),
        subject_id: subject.map(str::to_owned),
        package_version_id: "01J00000000000000000000V01".to_owned(),
        update_time_ms: 1_767_225_600_000,
    }
}

/// A page's writes and its cursor land together; a later value replaces an earlier one; a cleared
/// value removes its row; and a tenant sees only its own rows, by key and, as the query role, by
/// policy.
#[test]
fn values_are_upserted_cleared_and_isolated_with_their_cursor() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let values = store.custom_values();
        let tenant_a = TenantId::new(Ulid::from_u128(0x0A));
        let tenant_b = TenantId::new(Ulid::from_u128(0x0B));
        let shop = StoreId::new(Ulid::from_u128(0x5));
        let first = at_event(0x101);
        let second = at_event(0x102);

        assert_eq!(values.cursor(tenant_a, shop).await.expect("cursor"), None);
        values
            .apply(
                tenant_a,
                shop,
                &[
                    upsert(
                        "ORDER1",
                        "FIELD1",
                        r#"{"custom_field_id":"FIELD1","integer":2}"#,
                    ),
                    upsert(
                        "ORDER1",
                        "FIELD2",
                        r#"{"custom_field_id":"FIELD2","boolean":true}"#,
                    ),
                ],
                first,
            )
            .await
            .expect("first page");
        values
            .apply(
                tenant_a,
                shop,
                &[
                    upsert(
                        "ORDER1",
                        "FIELD1",
                        r#"{"custom_field_id":"FIELD1","integer":4}"#,
                    ),
                    CustomValueWrite::Delete {
                        object_id: "ORDER1".to_owned(),
                        custom_field_id: "FIELD2".to_owned(),
                    },
                ],
                second,
            )
            .await
            .expect("second page");
        assert_eq!(
            values.cursor(tenant_a, shop).await.expect("cursor"),
            Some(second)
        );
        assert_eq!(values.cursor(tenant_b, shop).await.expect("cursor"), None);

        let rows = admin
            .query(
                "SELECT custom_field_id, value->>'integer' FROM custom_values \
                 WHERE tenant_id = $1 ORDER BY custom_field_id",
                &[&tenant_a.to_string()],
            )
            .await
            .expect("read rows");
        let read: Vec<(String, Option<String>)> =
            rows.iter().map(|row| (row.get(0), row.get(1))).collect();
        assert_eq!(read, vec![("FIELD1".to_owned(), Some("4".to_owned()))]);

        admin
            .batch_execute(&format!(
                "SET ROLE app_tenant; SET app.tenant_id = '{tenant_b}'"
            ))
            .await
            .expect("assume tenant B");
        let seen = admin
            .query("SELECT 1 FROM custom_values", &[])
            .await
            .expect("query as B");
        admin
            .batch_execute("RESET ROLE; RESET app.tenant_id")
            .await
            .expect("reset");
        assert!(seen.is_empty(), "tenant B sees none of tenant A's values");
    });
}

/// A summary counts objects per value, the most first, keeps only the objects a filter matches,
/// and answers values and counts alone: no `subject_id` is read or returned, even where the rows
/// carry one.
#[test]
fn a_summary_counts_values_and_never_returns_a_subject() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let values = store.custom_values();
        let tenant = TenantId::new(Ulid::from_u128(0x0A));
        let shop = StoreId::new(Ulid::from_u128(0x5));
        let birthday = r#"{"custom_field_id":"OCCASION","list_entry_id":"BIRTHDAY"}"#;
        let wedding = r#"{"custom_field_id":"OCCASION","list_entry_id":"WEDDING"}"#;
        values
            .apply(
                tenant,
                shop,
                &[
                    upsert_for_subject("ORDER1", "OCCASION", birthday),
                    upsert_for_subject("ORDER2", "OCCASION", birthday),
                    upsert_for_subject("ORDER3", "OCCASION", wedding),
                    upsert(
                        "ORDER1",
                        "TERRACE",
                        r#"{"custom_field_id":"TERRACE","boolean":true}"#,
                    ),
                ],
                at_event(0x201),
            )
            .await
            .expect("seed");

        let scope = |filter: Option<(&str, &str)>| store_postgres::SummaryScope {
            custom_field_id: "OCCASION".to_owned(),
            object: Some("DATA_OBJECT_ORDER".to_owned()),
            object_type_id: None,
            filter_field_id: filter.map(|(field, _)| field.to_owned()),
            filter_json: filter.map(|(_, json)| json.to_owned()),
        };
        let all = values
            .summary(tenant, shop, &scope(None), 10)
            .await
            .expect("summary");
        assert_eq!(all.len(), 2);
        assert_eq!(
            all.first().map(|(_, count)| *count),
            Some(2),
            "birthdays first"
        );
        for (value, _) in &all {
            assert!(!value.contains("subject"), "{value}");
        }

        let on_the_terrace = values
            .summary(
                tenant,
                shop,
                &scope(Some(("TERRACE", r#"{"boolean":true}"#))),
                10,
            )
            .await
            .expect("filtered summary");
        assert_eq!(on_the_terrace.len(), 1);
        assert_eq!(on_the_terrace.first().map(|(_, count)| *count), Some(1));
    });
}

/// Registers the tenant's store.
async fn a_store(store: &PostgresStore, tenant: TenantId, shop: StoreId) {
    let (shop, tenant) = (shop.to_string(), tenant.to_string());
    store
        .registry()
        .insert_store(&shop, &tenant, None, "Demo shop")
        .await
        .expect("registers");
}

/// One store's standing for a subject, before it has answered anything.
fn standing(store_id: StoreId, named: bool) -> SubjectHolderRow {
    SubjectHolderRow {
        store_id: store_id.to_string(),
        masked_time_ms: None,
        named,
        answer: None,
        answer_time_ms: None,
    }
}

fn answers(subject_id: &str, answer: Option<&str>, masked: bool, time_ms: i64) -> CustomValueWrite {
    CustomValueWrite::SubjectAnswered {
        subject_id: subject_id.to_owned(),
        answer: answer.map(str::to_owned),
        masked,
        time_ms,
    }
}

/// The stores whose events name a subject: a row once per store and subject, the first masking kept, an
/// answer about a subject nothing names makes no row, and only ids are kept.
#[test]
fn a_subject_is_held_per_store_and_its_masking_is_recorded_once() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let values = store.custom_values();
        let tenant = TenantId::new(Ulid::from_u128(0x0A));
        let shop = StoreId::new(Ulid::from_u128(0x5));
        let (subject, unknown) = ("SUBJECT0000000000000000AA", "SUBJECT0000000000000000ZZ");
        let named = |time: i64| CustomValueWrite::Subject {
            subject_id: subject.to_owned(),
            first_time_ms: time,
        };
        let writes = [
            named(1_000),
            named(2_000),
            answers(unknown, None, true, 2_500),
        ];
        let folded = values.apply(tenant, shop, &writes, at_event(0x301)).await;
        folded.expect("named");
        let held = values
            .subject_holders(tenant, subject)
            .await
            .expect("reads");
        assert_eq!(held, vec![standing(shop, true)]);
        let held = values
            .subject_holders(tenant, unknown)
            .await
            .expect("reads");
        assert!(held.is_empty(), "nothing names it and nobody asked");

        let masked = Some("SUBJECT_ERASURE_MASKED");
        let writes = [
            answers(subject, masked, true, 3_000),
            answers(subject, None, true, 4_000),
        ];
        let folded = values.apply(tenant, shop, &writes, at_event(0x302)).await;
        folded.expect("masked");
        let held = values
            .subject_holders(tenant, subject)
            .await
            .expect("reads");
        let expected = SubjectHolderRow {
            masked_time_ms: Some(3_000),
            answer_time_ms: Some(4_000),
            ..standing(shop, true)
        };
        assert_eq!(held, vec![expected], "the first masking's time is kept");
        let asked = [subject.to_owned(), "SUBJECT0000000000000000BB".to_owned()];
        let answered = values.answered_among(tenant, shop, &asked).await;
        assert_eq!(answered.expect("reads"), vec![subject.to_owned()]);
        let other = TenantId::new(Ulid::from_u128(0x0B));
        let held = values.subject_holders(other, subject).await.expect("reads");
        assert!(held.is_empty(), "another tenant sees no holder");
    });
}

/// A delivery recipient the cloud kept for a store (ADR-0215) makes that store a holder before anybody
/// asks, and still when it is asked; no other store is made one by answering.
#[test]
fn a_subject_the_cloud_kept_for_a_store_is_held_by_that_store() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let values = store.custom_values();
        let tenant = TenantId::new(Ulid::from_u128(0x0A));
        let shop = StoreId::new(Ulid::from_u128(0x5));
        let elsewhere = StoreId::new(Ulid::from_u128(0x6));
        a_store(&store, tenant, shop).await;
        let subject = "SUBJECT0000000000000000DD";
        let (tenant_id, shop_id) = (tenant.to_string(), shop.to_string());
        store
            .subjects()
            .keep_for_store(&store_postgres::StoreSubjectRow {
                subject_id: subject,
                tenant_id: &tenant_id,
                store_id: &shop_id,
                collected_at_ms: 1_000,
                retain_until_ms: None,
                fields_json: r#"{"address":"address-placeholder"}"#,
            })
            .await
            .expect("kept");
        let held = values
            .subject_holders(tenant, subject)
            .await
            .expect("reads");
        assert_eq!(held, vec![standing(shop, true)]);
        let asked = values.request_erasure(tenant, shop, subject, 2_000).await;
        assert!(asked.expect("asks"));
        let held = values
            .subject_holders(tenant, subject)
            .await
            .expect("reads");
        assert_eq!(
            held,
            vec![standing(shop, true)],
            "asked, and still a holder"
        );
        let masked = Some("SUBJECT_ERASURE_MASKED");
        for (at, cursor) in [(elsewhere, 0x401), (shop, 0x402)] {
            let write = [answers(subject, masked, true, 5_000)];
            let folded = values.apply(tenant, at, &write, at_event(cursor)).await;
            folded.expect("answered");
        }
        let held = values
            .subject_holders(tenant, subject)
            .await
            .expect("reads");
        let expected = SubjectHolderRow {
            masked_time_ms: Some(5_000),
            answer: masked.map(str::to_owned),
            answer_time_ms: Some(5_000),
            ..standing(shop, true)
        };
        assert_eq!(held, vec![expected]);
    });
}

/// ADR-0359 decision 2: a request makes a row that is no holder's, an answer that masks nothing leaves it
/// open to a new request, which drops the answer, and events that name the subject make the store a holder.
#[test]
fn a_store_asked_to_erase_is_not_a_holder_and_may_be_asked_again() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let values = store.custom_values();
        let tenant = TenantId::new(Ulid::from_u128(0x0A));
        let shop = StoreId::new(Ulid::from_u128(0x5));
        let subject = "SUBJECT0000000000000000EE";
        let ids = [subject.to_owned()];
        let asked = values.request_erasure(tenant, shop, subject, 1_000).await;
        assert!(!asked.expect("reads"), "the tenant has no such store");
        a_store(&store, tenant, shop).await;
        let other = TenantId::new(Ulid::from_u128(0x0B));
        let asked = values.request_erasure(other, shop, subject, 1_000).await;
        assert!(!asked.expect("reads"), "the store is another tenant's");

        let nothing = Some("SUBJECT_ERASURE_NOTHING_HELD");
        for cursor in [0x501, 0x502] {
            let asked = values.request_erasure(tenant, shop, subject, 1_000).await;
            assert!(asked.expect("asks"));
            let held = values
                .subject_holders(tenant, subject)
                .await
                .expect("reads");
            assert_eq!(held, vec![standing(shop, false)]);
            let waiting = values.answered_among(tenant, shop, &ids).await;
            assert!(waiting.expect("reads").is_empty());
            let write = [answers(subject, nothing, false, 2_000)];
            let folded = values.apply(tenant, shop, &write, at_event(cursor)).await;
            folded.expect("answered");
            let held = values
                .subject_holders(tenant, subject)
                .await
                .expect("reads");
            let expected = SubjectHolderRow {
                answer: nothing.map(str::to_owned),
                answer_time_ms: Some(2_000),
                ..standing(shop, false)
            };
            assert_eq!(held, vec![expected], "nothing is masked");
            let answered = values.answered_among(tenant, shop, &ids).await;
            assert_eq!(answered.expect("reads"), ids);
        }
        let write = [CustomValueWrite::Subject {
            subject_id: subject.to_owned(),
            first_time_ms: 3_000,
        }];
        let folded = values.apply(tenant, shop, &write, at_event(0x503)).await;
        folded.expect("named");
        let held = values
            .subject_holders(tenant, subject)
            .await
            .expect("reads");
        assert!(held.first().is_some_and(|row| row.named));
    });
}
