// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the queue's record of an order answers its sender.

use pos_ports::{OrderAcceptance, PortError};
use store_postgres::ORDER_EXPIRED;

use super::{OrderStatus, StoreOutcome};

/// Maps a stored status to the `submit`/park result: `Some(Ok)` accepted, `Some(Err)` rejected,
/// `None` still pending (keep waiting). `guest` says whose order it is.
pub(super) fn outcome_to_result(
    status: &OrderStatus,
    guest: bool,
) -> Option<Result<OrderAcceptance, PortError>> {
    match status {
        OrderStatus::Pending => None,
        OrderStatus::Reported(StoreOutcome::Accepted(record)) => match record.to_acceptance() {
            Some(acceptance) => Some(Ok(acceptance)),
            None => Some(Err(PortError::internal(
                pos_ports::PortName::OrderIn,
                "the stored acceptance could not be read back",
            ))),
        },
        OrderStatus::Reported(StoreOutcome::Rejected { status, message }) => {
            Some(Err(port_error_from_wire(status, message, guest)))
        }
    }
}

/// Rebuilds a [`PortError`] from a store's reported status/message so the caller sees the same class.
fn port_error_from_wire(status: &str, message: &str, guest: bool) -> PortError {
    let port = pos_ports::PortName::OrderIn;
    let message = message.to_owned();
    match status {
        "invalid_argument" => PortError::invalid_argument(port, message),
        "already_exists" => PortError::already_exists(port, message),
        "resource_exhausted" => PortError::resource_exhausted(port, message),
        "not_found" => PortError::not_found(port, message),
        // The store was never handed a guest's order, so it is as if the store could not be reached, and
        // sending it again is a new send. For anyone else it is final (ADR-0377 decision 6), a refusal.
        ORDER_EXPIRED if guest => PortError::unavailable(port, message),
        // A store that refused for any other reason maps to failed_precondition (a 409) — a refusal
        // is the store's decision, not a server fault.
        _ => PortError::failed_precondition(port, message),
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::error::ErrorStatus;

    use super::{ORDER_EXPIRED, OrderStatus, StoreOutcome, outcome_to_result};

    /// ADR-0377 decision 6: a guest whose order expired may send it again, and anyone else is refused.
    #[test]
    fn expired_is_unavailable_to_a_guest_and_a_refusal_to_anyone_else() {
        let expired = OrderStatus::Reported(StoreOutcome::Rejected {
            status: ORDER_EXPIRED.to_owned(),
            message: String::new(),
        });
        for (guest, expected) in [
            (true, ErrorStatus::Unavailable),
            (false, ErrorStatus::FailedPrecondition),
        ] {
            let answer = outcome_to_result(&expired, guest).expect("it is answered");
            assert_eq!(answer.expect_err("refused").status(), expected);
        }
    }
}
