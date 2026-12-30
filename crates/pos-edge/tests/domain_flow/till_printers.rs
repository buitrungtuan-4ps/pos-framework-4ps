// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A till bound to a printer of its own (ADR-0160 decision 4), and the drawer an agent opens
//! (ADR-0167 decision 6).

use std::sync::Arc;

use axum::Router;
use axum::http::StatusCode;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::pairing::Minter;
use pos_edge::printing::{AgentLane, Printers, TransportFactory};
use pos_edge::{
    Edge, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, Pairing, Sessions, StaffAuth,
    StaffRoster, StoreIdentity, SystemClock,
};
use pos_fakes::FakeStore;
use pos_ports::PortError;
use pos_proto::devices::{DeviceConnection, DeviceKind, PublishedDevice, PublishedDevices};
use pos_proto::ids::{DeviceId, EmployeeId, StoreId, TableId};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{ClockSource, Open};
use printer_escpos::{Transport, TransportStatus, Unreachable};
use serde_json::{Value, json};

use super::{
    Recorder, Recorders, STAFF_CODE, STAFF_PIN, a_line_body, counter_printer, hash_of, send,
    settle_a_table_with, vnd,
};

/// What each printer was sent, by its address, so a test can say at which counter paper came out.
#[derive(Debug, Default)]
struct Counters {
    sent: std::sync::Mutex<Vec<(String, Vec<u8>)>>,
}

impl Counters {
    /// The addresses written to, in order.
    fn at(&self) -> Vec<String> {
        let sent = self.sent.lock().expect("the counters");
        sent.iter().map(|(address, _)| address.clone()).collect()
    }
}

#[derive(Debug)]
struct CountersAt(Arc<Counters>);

#[derive(Debug)]
struct CounterTransport(Arc<Counters>, String);

impl Transport for CounterTransport {
    fn write(&self, bytes: &[u8]) -> Result<(), Unreachable> {
        self.0
            .sent
            .lock()
            .map_err(|_| Unreachable)?
            .push((self.1.clone(), bytes.to_vec()));
        Ok(())
    }

    fn probe(&self) -> Result<TransportStatus, Unreachable> {
        Ok(TransportStatus::default())
    }
}

impl TransportFactory for CountersAt {
    fn open(&self, device: &PublishedDevice) -> Result<Box<dyn Transport>, PortError> {
        Ok(Box::new(CounterTransport(
            Arc::clone(&self.0),
            device.address.clone(),
        )))
    }
}

/// The store's receipt printer, on USB at the counter with the cash drawer on it (ADR-0165).
const COUNTER_PRINTER: &str = "/dev/usb/lp0";

/// The bar's printer, which serves no station.
const BAR_PRINTER: &str = "192.0.2.30:9100";

/// The bar till: a `TERMINAL` entry whose receipts print at the bar.
const BAR_TILL: u128 = 0x7111;

/// The store the till tests sell in, and two paired devices signed in on it by a manager: the first
/// to become the bar till, the second a till bound to no terminal. The printers' binding record is
/// the one `POST /api/print/agent` binds through, as `serve` composes it.
async fn tills_app(counters: &Arc<Counters>) -> (Router, String, String) {
    let bar_printer = PublishedDevice {
        device_id: DeviceId::new(Ulid::from_u128(0x9130)),
        address: BAR_PRINTER.to_owned(),
        name: DisplayName::new("Bar"),
        ..counter_printer()
    };
    let devices = PublishedDevices::new(vec![
        PublishedDevice {
            connection: DeviceConnection::Usb.into(),
            address: COUNTER_PRINTER.to_owned(),
            drawer_attached: true,
            ..counter_printer()
        },
        PublishedDevice {
            device_id: DeviceId::new(Ulid::from_u128(BAR_TILL)),
            kind: DeviceKind::Terminal.into(),
            connection: Open::default(),
            address: String::new(),
            name: DisplayName::new("Bar till"),
            receipt_printer_id: Some(bar_printer.device_id),
            ..counter_printer()
        },
        bar_printer,
    ]);
    let mut roster = StaffRoster::new();
    roster.insert(
        STAFF_CODE,
        StaffAuth {
            employee_id: Some(EmployeeId::new(Ulid::from_u128(11))),
            permissions: PermissionSet::default().with(Permission::ManageDevices),
            permissions_with_approval: PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(hash_of(STAFF_PIN)),
        },
    );
    let edge = Arc::new(
        Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(7))),
            EdgeSession {
                devices,
                ..EdgeSession::bootstrap().with_staff(roster)
            },
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed"),
    );
    let agents = Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new());
    let queue = Arc::new(pos_edge::print_queue::InMemoryPrintQueue::new());
    let wake = pos_edge::print_wake::SharedPrintWake::new();
    let printers = Arc::new(
        Printers::over(Arc::new(CountersAt(Arc::clone(counters)))).with_agents(Arc::new(
            AgentLane::new(Arc::clone(&agents), Arc::clone(&queue), wake.clone()),
        )),
    );
    let pairing = Arc::new(Pairing::new());
    let now = SystemClock.now();
    let mut tokens = Vec::new();
    for _ in 0..2 {
        let (code, _) = pairing
            .mint(now, Minter::Boot)
            .expect("mint a pairing code");
        let paired = pairing.redeem(&code, now).await.expect("redeem");
        let token = paired.token().expect("a fresh code pairs a device");
        tokens.push(token.as_str().to_owned());
    }
    let service = pos_edge::http::domain_router(
        edge,
        InMemoryQueueNumbers::new(),
        agents,
        queue,
        wake,
        pairing,
        Arc::new(Sessions::new()),
        &Arc::new(pos_edge::origins::Origins::new()),
    )
    .layer(axum::Extension(printers));
    for token in &tokens {
        let (status, _) = send(
            service.clone(),
            token,
            "POST",
            "/api/session/sign-in",
            Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "the manager signs in on both tills");
    }
    let counter = tokens.pop().expect("the second till");
    let bar = tokens.pop().expect("the first till");
    (service, bar, counter)
}

/// Binds the device holding `token` to the bar till, as a manager does at it (ADR-0112).
async fn bind_to_the_bar_till(app: &Router, token: &str) {
    let (status, bound) = send(
        app.clone(),
        token,
        "POST",
        "/api/print/agent",
        Some(json!({ "agent_device_id": DeviceId::new(Ulid::from_u128(BAR_TILL)) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bound}");
    assert_eq!(bound["outcome"], "BOUND");
}

#[tokio::test]
async fn the_bar_till_prints_its_pre_bill_receipt_and_copy_at_the_bar_and_opens_the_stores_drawer()
{
    let counters = Arc::new(Counters::default());
    let (app, bar, _counter) = tills_app(&counters).await;
    bind_to_the_bar_till(&app, &bar).await;

    let table = TableId::new(Ulid::from_u128(730));
    for (uri, body) in [
        (format!("/api/tables/{table}/seat"), None),
        (format!("/api/tables/{table}/lines"), Some(a_line_body())),
    ] {
        let (status, answer) = send(app.clone(), &bar, "POST", &uri, body).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {answer}");
    }
    let check = format!("/api/tables/{table}/check/print");
    let (_, pre_bill) = send(app.clone(), &bar, "POST", &check, None).await;
    assert_eq!(pre_bill["prints"], json!(["PRINTED"]));

    let (_, bill) = send(
        app.clone(),
        &bar,
        "POST",
        &format!("/api/tables/{table}/bill"),
        None,
    )
    .await;
    let bill_id = bill["bill_id"].as_str().expect("a bill id").to_owned();
    let cash = json!({
        "payments": [{
            "method": "PAYMENT_METHOD_CASH",
            "tendered": vnd(165_000),
            "applied_to_bill": vnd(165_000),
        }],
    });
    let settle = format!("/api/bills/{bill_id}/settle");
    let (status, settled) = send(app.clone(), &bar, "POST", &settle, Some(cash)).await;
    assert_eq!(status, StatusCode::OK, "{settled}");
    assert_eq!(
        settled["drawer_open"], "OPENED",
        "the store's drawer, at the counter"
    );
    assert_eq!(settled["receipt_print"], "PRINTED");
    let reprint = format!("/api/bills/{bill_id}/receipt/reprint");
    let (_, copy) = send(app.clone(), &bar, "POST", &reprint, None).await;
    assert_eq!(copy["receipt_print"], "PRINTED", "{copy}");

    assert_eq!(
        counters.at(),
        [BAR_PRINTER, COUNTER_PRINTER, BAR_PRINTER, BAR_PRINTER],
        "the pre-bill at the bar, the drawer's kick at the counter, the receipt and its copy at \
         the bar"
    );
    let sent = counters.sent.lock().expect("the counters");
    assert_eq!(
        sent.get(1).map(|(_, bytes)| bytes.as_slice()),
        Some(printer_escpos::escpos::DRAWER_KICK.as_slice()),
        "the counter was sent the kick and nothing else"
    );
}

#[tokio::test]
async fn a_till_bound_to_no_terminal_prints_at_the_stores_receipt_printer() {
    let counters = Arc::new(Counters::default());
    let (app, bar, counter) = tills_app(&counters).await;
    bind_to_the_bar_till(&app, &bar).await;

    let settled = settle_a_table_with(
        &app,
        &counter,
        TableId::new(Ulid::from_u128(731)),
        "PAYMENT_METHOD_CARD",
    )
    .await;
    assert_eq!(settled["receipt_print"], "PRINTED");
    assert_eq!(
        counters.at(),
        [COUNTER_PRINTER],
        "another till's receipt prints where every receipt did"
    );
}

/// The terminal whose print agent writes the counter printer's bytes.
const AGENT_TILL: u128 = 0x7112;

/// The claim of an agent that carries the kick, as `pos_print_agent` makes it.
const KICKING_CLAIM: &str = "/api/print/jobs?kicks_drawer=true";

/// The claim of an agent built before kicks.
const PLAIN_CLAIM: &str = "/api/print/jobs";

/// A store whose receipt printer is behind a print agent: on USB at the counter, its bytes written
/// by the agent answering for [`AGENT_TILL`], marked as having the drawer when `drawer_attached`.
/// Answers the router, a till signed in by somebody whose PIN may open the drawer without a sale,
/// the token the agent's machine claims with, bound as a manager binds it, and what the edge
/// itself wrote to any printer.
async fn drawer_agent_app(drawer_attached: bool) -> (Router, String, String, Arc<Recorder>) {
    let agent_till = DeviceId::new(Ulid::from_u128(AGENT_TILL));
    let devices = PublishedDevices::new(vec![PublishedDevice {
        connection: DeviceConnection::Usb.into(),
        address: COUNTER_PRINTER.to_owned(),
        agent_device_id: Some(agent_till),
        drawer_attached,
        ..counter_printer()
    }]);
    let mut roster = StaffRoster::new();
    roster.insert(
        STAFF_CODE,
        StaffAuth {
            employee_id: Some(EmployeeId::new(Ulid::from_u128(11))),
            permissions: PermissionSet::EMPTY.with(Permission::OpenDrawerNoSale),
            permissions_with_approval: PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(hash_of(STAFF_PIN)),
        },
    );
    let edge = Arc::new(
        Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(7))),
            EdgeSession {
                devices,
                ..EdgeSession::bootstrap().with_staff(roster)
            },
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed"),
    );
    let agents = Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new());
    let queue = Arc::new(pos_edge::print_queue::InMemoryPrintQueue::new());
    let wake = pos_edge::print_wake::SharedPrintWake::new();
    let recorder = Arc::new(Recorder::default());
    let printers = Arc::new(
        Printers::over(Arc::new(Recorders(Arc::clone(&recorder)))).with_agents(Arc::new(
            AgentLane::new(Arc::clone(&agents), Arc::clone(&queue), wake.clone()),
        )),
    );
    let pairing = Arc::new(Pairing::new());
    let now = SystemClock.now();
    let mut paired = Vec::new();
    for _ in 0..2 {
        let (code, _) = pairing
            .mint(now, Minter::Boot)
            .expect("mint a pairing code");
        let token = pairing
            .redeem(&code, now)
            .await
            .expect("redeem")
            .token()
            .expect("a fresh code pairs a device");
        let device = pairing
            .device_for(&token)
            .expect("a freshly issued token resolves");
        paired.push((device, token.as_str().to_owned()));
    }
    let (machine, agent_token) = paired.pop().expect("the agent's machine");
    let (_, till) = paired.pop().expect("the till");
    pos_edge::print_agent::PrintAgents::claim(
        agents.as_ref(),
        agent_till,
        machine,
        now.as_milliseconds_since_epoch(),
    )
    .await
    .expect("the manager's binding is recorded");
    let service = pos_edge::http::domain_router(
        edge,
        InMemoryQueueNumbers::new(),
        agents,
        queue,
        wake,
        pairing,
        Arc::new(Sessions::new()),
        &Arc::new(pos_edge::origins::Origins::new()),
    )
    .layer(axum::Extension(printers));
    let (status, _) = send(
        service.clone(),
        &till,
        "POST",
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the till signs in");
    (service, till, agent_token, recorder)
}

/// What a fake agent was handed: each job's blocks, in the order it was handed them.
type Handed = Arc<std::sync::Mutex<Vec<Value>>>;

/// The agent's machine, faked over the shipped routes: it claims with `claim`, records each job's
/// blocks, and acknowledges it, as `pos_print_agent` does once the bytes are written. Started, then
/// given long enough for its first claim to have said what it carries and parked.
async fn a_fake_agent(
    app: &Router,
    token: &str,
    claim: &'static str,
) -> (tokio::task::JoinHandle<()>, Handed) {
    let handed: Handed = Arc::default();
    let machine = tokio::spawn({
        let (app, token, handed) = (app.clone(), token.to_owned(), Arc::clone(&handed));
        async move {
            loop {
                let (status, leased) = send(app.clone(), &token, "GET", claim, None).await;
                if status != StatusCode::OK {
                    return;
                }
                for job in leased["jobs"].as_array().into_iter().flatten() {
                    handed
                        .lock()
                        .expect("the record")
                        .push(job["job"]["document"]["blocks"].clone());
                    let job_id = job["job"]["job_id"].as_str().unwrap_or_default();
                    let ack = format!("/api/print/jobs/{job_id}/ack");
                    send(app.clone(), &token, "POST", &ack, None).await;
                }
            }
        }
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    (machine, handed)
}

/// The kicks among what an agent was handed.
fn kicks_in(handed: &Handed) -> usize {
    handed
        .lock()
        .expect("the record")
        .iter()
        .filter(|blocks| **blocks == json!(["OpenDrawer"]))
        .count()
}

#[tokio::test]
async fn a_drawer_behind_an_agent_that_carries_the_kick_opens_for_each_act_that_opens_it() {
    // ADR-0167 decision 6 over the shipped routes: a cash payment, a paid in, a paid out and a
    // no-sale opening each put one kick on the agent's queue, inside a job of its own, and the till
    // hears `OPENED` once the agent acknowledges it.
    let (app, till, agent, recorder) = drawer_agent_app(true).await;
    let (machine, handed) = a_fake_agent(&app, &agent, KICKING_CLAIM).await;

    let (status, shift) = send(
        app.clone(),
        &till,
        "POST",
        "/api/shifts",
        Some(json!({ "opening_float": vnd(500_000) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shift}");
    assert_eq!(kicks_in(&handed), 0, "opening a shift opens no drawer");
    let shift_id = shift["shift_id"].as_str().expect("a shift id").to_owned();

    let cash = settle_a_table_with(
        &app,
        &till,
        TableId::new(Ulid::from_u128(740)),
        "PAYMENT_METHOD_CASH",
    )
    .await;
    assert_eq!(cash["drawer_open"], "OPENED", "{cash}");
    assert_eq!(cash["receipt_print"], "QUEUED_TO_AGENT", "{cash}");
    assert_eq!(kicks_in(&handed), 1, "the cash payment's kick");

    // "Making change" is listed for all three of the drawer's acts.
    let reason = pos_proto::reason_codes::PublishedReasonCodes::framework_default()
        .for_action(pos_proto::reason_codes::ReasonAction::DrawerOpen)
        .next()
        .expect("a framework reason for opening the drawer")
        .id
        .to_string();
    for (n, act) in [(2, "paid-in"), (3, "paid-out")] {
        let (status, moved) = send(
            app.clone(),
            &till,
            "POST",
            &format!("/api/shifts/{shift_id}/{act}"),
            Some(json!({ "amount_minor": 50_000, "reason_code_id": reason })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{act}: {moved}");
        assert_eq!(moved["drawer_open"], "OPENED", "{act}: {moved}");
        assert_eq!(kicks_in(&handed), n, "the {act}'s kick");
    }

    let (status, no_sale) = send(
        app.clone(),
        &till,
        "POST",
        "/api/drawer/open",
        Some(json!({
            "reason_code_id": reason,
            "approver_code": STAFF_CODE,
            "approver_pin": STAFF_PIN,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{no_sale}");
    assert_eq!(no_sale["drawer_open"], "OPENED", "{no_sale}");
    assert_eq!(kicks_in(&handed), 4, "one kick for each act, and no more");

    machine.abort();
    assert!(
        recorder.written.lock().expect("the recorder").is_empty(),
        "the edge never dials a printer its agent owns"
    );
}

#[tokio::test]
async fn no_kick_goes_to_an_agent_built_before_kicks_or_for_a_printer_with_no_drawer() {
    // ADR-0165's answer stands for both: `NO_DRAWER`, which the till reads as "open it with its
    // key", and nothing on the agent's queue it could not read or should not act on.
    for (claim, drawer_attached, why) in [
        (PLAIN_CLAIM, true, "an agent built before kicks"),
        (
            KICKING_CLAIM,
            false,
            "a printer not marked as having the drawer",
        ),
    ] {
        let (app, till, agent, recorder) = drawer_agent_app(drawer_attached).await;
        let (machine, handed) = a_fake_agent(&app, &agent, claim).await;

        let cash = settle_a_table_with(
            &app,
            &till,
            TableId::new(Ulid::from_u128(741)),
            "PAYMENT_METHOD_CASH",
        )
        .await;
        assert_eq!(cash["drawer_open"], "NO_DRAWER", "{why}: {cash}");
        assert_eq!(cash["receipt_print"], "QUEUED_TO_AGENT", "{why}: {cash}");

        // The receipt reaches the agent, and nothing went ahead of it.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while handed.lock().expect("the record").is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the agent is handed the receipt");
        machine.abort();
        assert_eq!(kicks_in(&handed), 0, "{why}");
        assert!(
            recorder.written.lock().expect("the recorder").is_empty(),
            "{why}"
        );
    }
}
