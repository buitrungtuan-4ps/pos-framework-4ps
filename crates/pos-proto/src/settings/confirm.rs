// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the register says needs a recorded confirmation
//! ([ADR-0169](../../../../docs/adr/0169-a-setting-value-can-require-a-recorded-confirmation.md),
//! [ADR-0374](../../../../docs/adr/0374-event-retention-is-a-setting-of-the-register.md)).

/// A value of a setting that the cloud writes only when the person writing it confirms a notice,
/// and records that they did
/// ([ADR-0169](../../../../docs/adr/0169-a-setting-value-can-require-a-recorded-confirmation.md)
/// decision 1).
///
/// For a value that records something about a person, which data protection law lets a tenant do
/// only on a lawful basis it has told its staff about, and for a number that deletes something for good
/// when it is lowered
/// ([ADR-0374](../../../../docs/adr/0374-event-retention-is-a-setting-of-the-register.md) decision 3). The
/// register says which; the notice's wording is its translation's, so nothing here names a country.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// What needs confirming.
    pub when: ConfirmWhen,
    /// The translation key of the sentence the person confirms,
    /// `settings.item.<node>.<field>.confirm`.
    pub notice: &'static str,
}

/// Which change of a setting needs a recorded confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmWhen {
    /// Running this wire token. Never the setting's default or its preset, so a store runs it only
    /// after somebody confirmed it.
    Value(&'static str),
    /// Running a smaller whole number than before, whichever it is: a store that runs none runs the
    /// default.
    Lowered,
}

impl ConfirmWhen {
    /// The one value that needs confirming, or `None` where it is a change that does.
    #[must_use]
    pub const fn value(self) -> Option<&'static str> {
        match self {
            Self::Value(value) => Some(value),
            Self::Lowered => None,
        }
    }

    /// The word a snapshot or a refusal names it by. No setting has a value `lowered`: a value is a wire
    /// token, in capitals.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Value(value) => value,
            Self::Lowered => "lowered",
        }
    }
}
