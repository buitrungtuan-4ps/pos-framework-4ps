// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The networks an API key may be used from, and the partner it names
//! ([ADR-0287](../../../../docs/adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
//! decision 2).
//!
//! A network is an IPv4 or IPv6 CIDR block. Written by hand rather than taken from a crate: the
//! whole job is a prefix compare, and the tree carries no CIDR dependency.

use core::fmt;
use core::str::FromStr;
use std::net::IpAddr;

/// The most networks one key may name.
pub const MAX_ALLOWED_NETWORKS: usize = 32;

/// The longest partner label, in characters.
pub const MAX_LABEL_CHARS: usize = 80;

/// One CIDR block. Its address is stored with the host bits cleared, so two spellings of the same
/// block compare and display alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AllowedNetwork {
    address: IpAddr,
    prefix: u8,
}

/// Why a network or a label was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PartnerFieldError {
    /// Not `address/prefix` or a bare address, or the prefix is too long for the family.
    #[error("allowed_networks: {0:?} is not a CIDR block such as 203.0.113.0/24")]
    Network(String),
    /// More than [`MAX_ALLOWED_NETWORKS`].
    #[error("allowed_networks: at most {MAX_ALLOWED_NETWORKS} networks")]
    TooManyNetworks,
    /// Empty after trimming, longer than [`MAX_LABEL_CHARS`], or holds a control character.
    #[error("label: 1 to {MAX_LABEL_CHARS} characters, no control characters")]
    Label,
}

impl AllowedNetwork {
    /// Whether `address` lies inside this block. An IPv4 address seen as IPv4-mapped IPv6
    /// (`::ffff:a.b.c.d`, what a dual-stack listener reports) is compared as IPv4.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.address, canonical(address)) {
            (IpAddr::V4(block), IpAddr::V4(candidate)) => {
                mask_v4(u32::from(candidate), self.prefix) == u32::from(block)
            }
            (IpAddr::V6(block), IpAddr::V6(candidate)) => {
                mask_v6(u128::from(candidate), self.prefix) == u128::from(block)
            }
            (IpAddr::V4(_), IpAddr::V6(_)) | (IpAddr::V6(_), IpAddr::V4(_)) => false,
        }
    }
}

impl FromStr for AllowedNetwork {
    type Err = PartnerFieldError;

    /// Parses `203.0.113.0/24`, `2001:db8::/32`, or a bare address (a block of one).
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let refused = || PartnerFieldError::Network(raw.chars().take(64).collect());
        let trimmed = raw.trim();
        let (address, prefix) = match trimmed.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (trimmed, None),
        };
        let address = canonical(address.parse::<IpAddr>().map_err(|_| refused())?);
        let width: u8 = if address.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(digits)
                if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                digits.parse::<u8>().map_err(|_| refused())?
            }
            Some(_) => return Err(refused()),
            None => width,
        };
        if prefix > width {
            return Err(refused());
        }
        let address = match address {
            IpAddr::V4(v4) => IpAddr::V4(mask_v4(u32::from(v4), prefix).into()),
            IpAddr::V6(v6) => IpAddr::V6(mask_v6(u128::from(v6), prefix).into()),
        };
        Ok(Self { address, prefix })
    }
}

impl fmt::Display for AllowedNetwork {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.address, self.prefix)
    }
}

/// Parses a list of networks: each one, and at most [`MAX_ALLOWED_NETWORKS`]. Duplicates collapse.
///
/// # Errors
///
/// [`PartnerFieldError`] naming the first entry that does not parse, or the count.
pub fn parse_networks(raw: &[String]) -> Result<Vec<AllowedNetwork>, PartnerFieldError> {
    if raw.len() > MAX_ALLOWED_NETWORKS {
        return Err(PartnerFieldError::TooManyNetworks);
    }
    let mut networks = raw
        .iter()
        .map(|entry| entry.parse())
        .collect::<Result<Vec<AllowedNetwork>, _>>()?;
    networks.sort_unstable();
    networks.dedup();
    Ok(networks)
}

/// Checks a partner label: trimmed, 1 to [`MAX_LABEL_CHARS`] characters, no control characters.
///
/// # Errors
///
/// [`PartnerFieldError::Label`] otherwise.
pub fn parse_label(raw: &str) -> Result<String, PartnerFieldError> {
    let label = raw.trim();
    let count = label.chars().count();
    if count == 0 || count > MAX_LABEL_CHARS || label.chars().any(char::is_control) {
        return Err(PartnerFieldError::Label);
    }
    Ok(label.to_owned())
}

/// Whether a key with `networks` may be used from `client`. An empty list admits any address; a
/// non-empty list admits only an address inside it, and refuses an unknown one (fail closed).
#[must_use]
pub fn admits(networks: &[AllowedNetwork], client: Option<IpAddr>) -> bool {
    if networks.is_empty() {
        return true;
    }
    client.is_some_and(|client| networks.iter().any(|network| network.contains(client)))
}

fn canonical(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, IpAddr::V4),
        IpAddr::V4(_) => address,
    }
}

fn mask_v4(value: u32, prefix: u8) -> u32 {
    u32::MAX
        .checked_shl(32 - u32::from(prefix))
        .map_or(0, |mask| value & mask)
}

fn mask_v6(value: u128, prefix: u8) -> u128 {
    u128::MAX
        .checked_shl(128 - u32::from(prefix))
        .map_or(0, |mask| value & mask)
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::{AllowedNetwork, PartnerFieldError, admits, parse_label, parse_networks};

    fn ip(raw: &str) -> IpAddr {
        raw.parse().unwrap_or(IpAddr::from([0, 0, 0, 0]))
    }

    fn net(raw: &str) -> AllowedNetwork {
        raw.parse().unwrap_or(AllowedNetwork {
            address: IpAddr::from([255, 255, 255, 255]),
            prefix: 32,
        })
    }

    #[test]
    fn a_block_holds_its_own_addresses_and_nothing_else() {
        let block = net("203.0.113.0/24");
        assert!(block.contains(ip("203.0.113.1")));
        assert!(block.contains(ip("203.0.113.255")));
        assert!(!block.contains(ip("203.0.114.1")));
        assert!(!block.contains(ip("2001:db8::1")));
        let v6 = net("2001:db8::/32");
        assert!(v6.contains(ip("2001:db8:ffff::1")));
        assert!(!v6.contains(ip("2001:db9::1")));
    }

    #[test]
    fn a_mapped_v4_address_is_compared_as_v4() {
        assert!(net("198.51.100.0/24").contains(ip("::ffff:198.51.100.7")));
        assert_eq!(net("::ffff:198.51.100.7"), net("198.51.100.7/32"));
    }

    #[test]
    fn host_bits_are_cleared_and_a_bare_address_is_a_block_of_one() {
        assert_eq!(net("203.0.113.77/24").to_string(), "203.0.113.0/24");
        assert_eq!(net("203.0.113.77").to_string(), "203.0.113.77/32");
        assert_eq!(net("2001:db8::1").to_string(), "2001:db8::1/128");
        assert_eq!(net("0.0.0.0/0").to_string(), "0.0.0.0/0");
        assert!(net("0.0.0.0/0").contains(ip("192.0.2.1")));
        assert!(net("::/0").contains(ip("2001:db8::1")));
    }

    #[test]
    fn a_malformed_block_is_refused() {
        for raw in [
            "",
            "203.0.113.0/",
            "203.0.113.0/33",
            "2001:db8::/129",
            "203.0.113.0/-1",
            "203.0.113.0/+8",
            "example.com",
            "203.0.113.0/24/1",
        ] {
            assert!(
                matches!(
                    raw.parse::<AllowedNetwork>(),
                    Err(PartnerFieldError::Network(_))
                ),
                "{raw}"
            );
        }
    }

    #[test]
    fn a_list_is_bounded_and_deduplicated() {
        let too_many: Vec<String> = (0..33).map(|n| format!("10.0.{n}.0/24")).collect();
        assert_eq!(
            parse_networks(&too_many),
            Err(PartnerFieldError::TooManyNetworks)
        );
        let twice = vec!["10.0.0.1/24".to_owned(), "10.0.0.0/24".to_owned()];
        assert_eq!(parse_networks(&twice).map(|list| list.len()), Ok(1));
    }

    #[test]
    fn an_empty_list_admits_anyone_and_a_list_fails_closed() {
        assert!(admits(&[], None));
        assert!(admits(&[], Some(ip("192.0.2.1"))));
        let list = [net("192.0.2.0/24")];
        assert!(admits(&list, Some(ip("192.0.2.9"))));
        assert!(!admits(&list, Some(ip("198.51.100.9"))));
        assert!(!admits(&list, None), "an unknown address is refused");
    }

    #[test]
    fn a_label_is_trimmed_and_bounded() {
        assert_eq!(
            parse_label("  Acme Delivery "),
            Ok("Acme Delivery".to_owned())
        );
        assert_eq!(parse_label("   "), Err(PartnerFieldError::Label));
        assert_eq!(parse_label(&"x".repeat(81)), Err(PartnerFieldError::Label));
        assert_eq!(parse_label("a\nb"), Err(PartnerFieldError::Label));
        assert_eq!(
            parse_label(&"ầ".repeat(80)).map(|label| label.chars().count()),
            Ok(80)
        );
    }
}
