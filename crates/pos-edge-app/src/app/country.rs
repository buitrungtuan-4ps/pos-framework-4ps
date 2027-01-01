// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store's country and the law it brings
//! ([ADR-0390](../../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)).
//!
//! The store server carries every country the framework supports, and the country the cloud published for
//! this store chooses the one that acts. What that country states is held here as values, read with the
//! `locale` node that names it, so it changes with each configuration and never with the build.

use pos_proto::einvoice::IssueLimit;
use pos_proto::locale::CountryCode;

use crate::app::{AppError, Edge, EdgeSession};

/// The country published for the store, and its law where this build carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreCountry {
    /// The country the store's `locale` node names.
    pub code: CountryCode,
    /// What its module states, or `None` where this build carries no module for it: the store then
    /// sells with no country's rules and says so on every screen (decision 3).
    pub law: Option<CountryLaw>,
}

/// What a country's module states that the store server itself holds to, whatever the store's settings say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CountryLaw {
    /// Whether a weight may not be typed by hand (ADR-0223 decision 3).
    pub manual_weight_forbidden: bool,
    /// The latest an e-invoice may be issued after its sale (ADR-0229 decision 2).
    pub invoice_issue_limit: Option<IssueLimit>,
    /// Whether a receipt must show its modifier rows, and if so whether the store may not make them
    /// optional either (ADR-0298 decision 1).
    pub modifier_rows: Option<bool>,
}

/// How the store stands with its country, as the till is told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountryStanding {
    /// None is published: the store opens no bill.
    None,
    /// One is published that this build does not carry: the store sells without its rules.
    NotCarried,
    /// Its rules act.
    Acting,
}

impl CountryStanding {
    /// The token `GET /api/menu` carries.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::None => "COUNTRY_NONE",
            Self::NotCarried => "COUNTRY_NOT_CARRIED",
            Self::Acting => "COUNTRY_ACTING",
        }
    }
}

impl EdgeSession {
    /// The session of a store that has never been configured: [`Self::bootstrap`] with no country, so
    /// it opens no bill until the cloud publishes one. What a store server starts on.
    #[must_use]
    pub fn before_setup() -> Self {
        Self {
            country: None,
            ..Self::bootstrap()
        }
    }

    /// The law of the store's country: none of it where no country is published or carried.
    #[must_use]
    pub fn country_law(&self) -> CountryLaw {
        self.country
            .and_then(|country| country.law)
            .unwrap_or_default()
    }

    /// How the store stands with its country.
    #[must_use]
    pub const fn country_standing(&self) -> CountryStanding {
        match self.country {
            None => CountryStanding::None,
            Some(StoreCountry { law: None, .. }) => CountryStanding::NotCarried,
            Some(_) => CountryStanding::Acting,
        }
    }
}

impl<S> Edge<S> {
    /// Refuses a bill at a store with no country published (decision 3).
    ///
    /// # Errors
    ///
    /// [`AppError::CountryNotPublished`].
    pub(in crate::app) fn require_country(&self) -> Result<(), AppError> {
        match self.session().country_standing() {
            CountryStanding::None => Err(AppError::CountryNotPublished),
            CountryStanding::NotCarried | CountryStanding::Acting => Ok(()),
        }
    }

    /// Whether a receipt prints its modifier rows whatever its template says: while the country
    /// requires them, unless the store's `receipt.modifier_rows` is `OPTIONAL` and the country does
    /// not forbid that value. The country's required list, as the setting edits it, is the one rule
    /// the cloud's template check reads too.
    #[must_use]
    pub fn modifier_rows_required(&self) -> bool {
        let session = self.session();
        session
            .country_law()
            .modifier_rows
            .is_some_and(|optional_forbidden| {
                optional_forbidden
                    || session.receipt.modifier_rows()
                        != pos_proto::receipt::ReceiptModifierRows::Optional
            })
    }

    /// Whether a weight may be typed by hand here: the store's `weighing.manual_entry`, unless the
    /// country forbids it.
    #[must_use]
    pub fn manual_weight_allowed(&self) -> bool {
        let session = self.session();
        !session.country_law().manual_weight_forbidden && session.weighing.manual_entry()
    }
}
