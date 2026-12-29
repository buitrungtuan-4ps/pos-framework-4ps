// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The bill: opening it, reading what it owes, voiding, discounting, comping a line of and waiving a fee on it, splitting
//! and merging it, settling it, and the receipts, takings and buyers a settle leaves behind.

mod card;
mod checks;
mod comp;
mod correction_request;
mod frozen;
mod invoice;

pub(in crate::app) use card::AskedCards;
pub(in crate::app) use card::CardTerminal;
pub use card::{CardAsk, CardOutcome, CardRefusal, CardResolution, ParkedCard};
pub use checks::CheckPrinted;
pub use correction_request::CorrectionRequested;
pub use payments::{PaymentTaken, TakenPayment};
pub use reductions::DiscountAsked;
pub use void::VoidedBill;
mod open;
mod paid_in_app;
mod pay_first;
mod payments;
mod reads;
mod receipts;
mod reductions;
mod regroup;
mod retax;
mod settle;
mod void;
mod void_settled;

#[cfg(test)]
mod tests;
