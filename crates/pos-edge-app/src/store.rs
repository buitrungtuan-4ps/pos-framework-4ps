// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the edge needs of the store it runs over.

use pos_ports::event_store::EventStore;
use pos_ports::request_ledger::RequestLedger;

/// The event log, and the request keys written with it (ADR-0354). Every store that is both is one.
pub trait EdgeStore: EventStore + RequestLedger {}

impl<S: EventStore + RequestLedger> EdgeStore for S {}
