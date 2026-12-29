// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use pos_fakes::FakeStore;
use pos_ports::subject_store::{REDACTION, SubjectStore};
use pos_ports::{Transactional as _, TxContext as _};
use pos_proto::ClockSource as _;
use pos_proto::events::EventType;
use pos_proto::ids::{DeviceId, SubjectId};
use pos_proto::ulid::Ulid;

use crate::app::custom_data::tests::{consent, edge_over, entries, logged, reservation};
use crate::app::tests::{actor, identity};

fn box_device() -> DeviceId {
    DeviceId::new(identity().store_id.as_ulid())
}

/// A record with a demo personal note, and its subject.
async fn a_record_with_a_note(edge: &crate::app::Edge<FakeStore>) -> SubjectId {
    edge.save_custom_record(
        actor(),
        reservation(),
        None,
        &entries(4, Some("demo note")),
        &consent(),
    )
    .await
    .expect("saves")
    .subject_id
    .expect("a subject holds the note")
}

fn masked_events(events: &[(EventType, String)]) -> Vec<&String> {
    events
        .iter()
        .filter(|(kind, _)| *kind == EventType::DataSubjectMasked)
        .map(|(_, json)| json)
        .collect()
}

#[tokio::test]
async fn an_erasure_masks_the_record_and_confirms_it_once() {
    let edge = edge_over(FakeStore::default());
    let subject_id = a_record_with_a_note(&edge).await;

    let confirmed = edge
        .erase_subjects(box_device(), &[subject_id])
        .await
        .expect("erases");

    assert_eq!(confirmed, 1);
    let record = edge
        .store
        .fetch(identity().store_id, subject_id)
        .await
        .expect("reads")
        .expect("the record is kept, masked");
    assert!(record.is_masked());
    assert!(record.fields.values().all(|value| value == REDACTION));
    let events = logged(&edge.store).await;
    let masked = masked_events(&events);
    assert_eq!(masked.len(), 1);
    let json = masked.first().expect("one confirmation");
    assert!(json.contains(&subject_id.to_string()));
    assert!(!json.contains("demo note"), "no value reaches the event");

    let again = edge
        .erase_subjects(box_device(), &[subject_id])
        .await
        .expect("erases");
    assert_eq!(again, 0, "a node applied twice confirms nothing twice");
    assert_eq!(masked_events(&logged(&edge.store).await).len(), 1);
}

#[tokio::test]
async fn a_restarted_edge_remembers_what_it_confirmed_from_its_log() {
    let store = FakeStore::default();
    let edge = edge_over(store.clone());
    let subject_id = a_record_with_a_note(&edge).await;
    edge.erase_subjects(box_device(), &[subject_id])
        .await
        .expect("erases");

    let restarted = edge_over(store.clone());
    restarted.rebuild().await.expect("rebuilds from the log");
    let again = restarted
        .erase_subjects(box_device(), &[subject_id])
        .await
        .expect("erases");

    assert_eq!(again, 0);
    assert_eq!(masked_events(&logged(&store).await).len(), 1);
}

#[tokio::test]
async fn a_subject_the_store_holds_nothing_for_is_confirmed_with_nothing_written() {
    let edge = edge_over(FakeStore::default());
    let unknown = SubjectId::new(Ulid::from_u128(0x5AB));

    let confirmed = edge
        .erase_subjects(box_device(), &[unknown])
        .await
        .expect("erases");

    assert_eq!(confirmed, 1);
    assert!(
        edge.store
            .fetch(identity().store_id, unknown)
            .await
            .expect("reads")
            .is_none(),
        "no record is made for a subject the store never held"
    );
    let events = logged(&edge.store).await;
    let masked = masked_events(&events);
    assert_eq!(masked.len(), 1);
    assert!(
        masked
            .first()
            .expect("one")
            .contains("SUBJECT_ERASURE_NOTHING_HELD")
    );
}

/// ADR-0359 decisions 3 and 4: the buyer of an invoice stays until the setting allows it, the store says
/// so once per request, and a request made again is answered by the setting as it is then.
#[tokio::test]
async fn an_invoices_buyer_is_refused_until_the_store_allows_it() {
    use pos_proto::einvoice::BuyerErasure;
    use pos_proto::wire_enum::Open;

    let store = FakeStore::default();
    let edge = edge_over(store.clone());
    let buyer = SubjectId::new(Ulid::from_u128(0xB0B));
    let details = crate::app::BuyerDetails {
        name: "Demo Buyer Co".to_owned(),
        tax_code: None,
        address: None,
        email: None,
    };
    let record = pos_ports::subject_store::SubjectRecord::new(edge.clock.now(), details.fields());
    let mut tx = store.begin().await.expect("begins");
    store
        .record(&mut tx, identity().store_id, buyer, &record)
        .await
        .expect("records");
    tx.commit().await.expect("commits");
    let erase = async |edge: &crate::app::Edge<FakeStore>, asked: &[SubjectId]| {
        edge.erase_subjects(box_device(), asked)
            .await
            .expect("answers")
    };
    let refused = async || {
        let events = logged(&store).await;
        let refused =
            |(kind, _): &&(EventType, String)| *kind == EventType::DataSubjectErasureRefused;
        events.iter().filter(refused).count()
    };

    assert_eq!(erase(&edge, &[buyer]).await, 1);
    assert_eq!(
        erase(&edge, &[buyer]).await,
        0,
        "answered once while it is asked"
    );
    assert_eq!(refused().await, 1);
    assert!(masked_events(&logged(&store).await).is_empty());
    let kept = store
        .fetch(identity().store_id, buyer)
        .await
        .expect("reads");
    assert!(!kept.expect("held").is_masked(), "the buyer stays");

    // A restart remembers the answer; the node dropping the id forgets it.
    let edge = edge_over(store.clone());
    edge.rebuild().await.expect("rebuilds");
    assert_eq!(erase(&edge, &[buyer]).await, 0);
    assert_eq!(erase(&edge, &[]).await, 0);
    let mut session = (*edge.session()).clone();
    session.einvoice.buyer_erasure = Open::from_known(BuyerErasure::Allowed);
    edge.apply_session(session);
    assert_eq!(erase(&edge, &[buyer]).await, 1);
    let kept = store
        .fetch(identity().store_id, buyer)
        .await
        .expect("reads");
    assert!(kept.expect("held").is_masked());
    assert_eq!(
        (refused().await, masked_events(&logged(&store).await).len()),
        (1, 1)
    );
    assert_eq!(erase(&edge, &[]).await, 0);
    assert_eq!(erase(&edge, &[buyer]).await, 0, "a masked subject is final");
}
