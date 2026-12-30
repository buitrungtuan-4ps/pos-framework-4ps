// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `qr` node the console's QR form publishes reads back through the type the edge and the
//! guest intake read it with (`pos_proto::qr::PublishedQr`), every field as it was written.
use super::config_nodes::compilers::{QrGuardrailFields, qr_guardrail_node};
use pos_proto::qr::{PublishedQr, TableOrder};

#[test]
fn the_node_the_qr_form_writes_reads_back_through_its_type() {
    for enabled in [Some(false), None] {
        let fields = QrGuardrailFields {
            enabled,
            staff_confirmation_required: false,
            per_table_limit: 5,
            rate_window_secs: 300,
        };
        let node = qr_guardrail_node(&fields);
        let read: PublishedQr = serde_json::from_str(&node.to_string()).expect("the node parses");
        assert_eq!(read.table_order(), TableOrder::Separate);
        assert_eq!(read.enabled, enabled);
        assert_eq!(read.staff_confirmation_required, Some(false));
        assert_eq!(read.per_table_limit, Some(5));
        assert_eq!(read.rate_window_secs, Some(300));
        assert_eq!(PublishedQr::guardrails(&node), Some(read.clone()));

        // Nothing the form writes is lost or renamed on the way through the type.
        let mut written_back = serde_json::to_value(&read).expect("serialise");
        if let serde_json::Value::Object(fields) = &mut written_back {
            fields.remove("table_order");
        }
        assert_eq!(written_back, node);
    }
}
