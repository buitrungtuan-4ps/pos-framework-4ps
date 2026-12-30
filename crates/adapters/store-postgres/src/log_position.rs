// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A reader's place in the log as two columns: a position, and the id of the event at it (ADR-0349
//! decision 4). Both are null before the reader's first event.

use pos_ports::event_store::LogPosition;
use pos_ports::{PortError, PortName};

/// The two columns' values.
pub(crate) fn columns(at: LogPosition) -> (i64, String) {
    (
        i64::try_from(at.position).unwrap_or(i64::MAX),
        at.event_id.to_string(),
    )
}

/// The place two columns hold.
///
/// # Errors
///
/// [`PortError::internal`] if they do not name a place: only a hand-edited row can.
pub(crate) fn read(
    position: Option<i64>,
    event_id: Option<&str>,
) -> Result<Option<LogPosition>, PortError> {
    let broken = || {
        PortError::internal(
            PortName::EventStore,
            "a stored cursor is not a place in the log",
        )
    };
    match (position, event_id) {
        (None, None) => Ok(None),
        (Some(position), Some(event_id)) => Ok(Some(LogPosition {
            position: u64::try_from(position).map_err(|_| broken())?,
            event_id: event_id.parse().map_err(|_| broken())?,
        })),
        _ => Err(broken()),
    }
}

#[cfg(test)]
mod tests {
    use super::{columns, read};

    #[test]
    fn a_place_comes_back_as_it_was_stored_and_half_a_place_is_refused() {
        let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let at = read(Some(7), Some(id)).expect("reads").expect("a place");
        assert_eq!(columns(at), (7, id.to_owned()));
        assert_eq!(read(None, None).expect("reads"), None);
        for (position, event_id) in [
            (Some(7), None),
            (None, Some(id)),
            (Some(-1), Some(id)),
            (Some(7), Some("not an id")),
        ] {
            read(position, event_id).expect_err("refused");
        }
    }
}
