// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The deployment's optional allow-list of webhook destinations, `webhook_allowed_hosts` in
//! `cloud.toml`
//! ([ADR-0287](../../../../docs/adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
//! decision 5).
//!
//! It narrows what the SSRF rules ([`super::ssrf`]) already allow and never widens it: a URL must
//! pass both. Empty, the default, admits any host the SSRF rules admit, which is how every
//! deployment behaved before the list existed.

/// The most entries the list may hold. A deployment that needs more is not allow-listing.
pub const MAX_ALLOWED_HOSTS: usize = 256;

/// The webhook host allow-list. Entries are lower-case host names or IP literals; `*.example.com`
/// matches any subdomain of `example.com`, not `example.com` itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowedHosts {
    entries: Vec<String>,
}

impl AllowedHosts {
    /// Checks and normalises the configured entries.
    ///
    /// # Errors
    ///
    /// A message naming the first entry that is not a bare host name, IP literal or `*.` pattern
    /// (no scheme, path, port, user or space), or the count.
    pub fn new(raw: &[String]) -> Result<Self, String> {
        if raw.len() > MAX_ALLOWED_HOSTS {
            return Err(format!(
                "webhook_allowed_hosts holds at most {MAX_ALLOWED_HOSTS} entries"
            ));
        }
        let mut entries = Vec::with_capacity(raw.len());
        for entry in raw {
            let mut normalised = entry.trim().trim_end_matches('.').to_ascii_lowercase();
            if let Ok(v6) = normalised.parse::<std::net::Ipv6Addr>() {
                // One spelling per address, the one a parsed URL's host prints.
                normalised = v6.to_string();
            }
            let host = normalised.strip_prefix("*.").unwrap_or(&normalised);
            let well_formed = !host.is_empty()
                && !host.contains('*')
                && (normalised.parse::<std::net::Ipv6Addr>().is_ok()
                    || host.chars().all(|character| {
                        character.is_ascii_alphanumeric() || matches!(character, '.' | '-')
                    }));
            if !well_formed {
                return Err(format!(
                    "webhook_allowed_hosts: {entry:?} is not a host name such as \
                     hooks.example.com or *.example.com (no scheme, port or path)"
                ));
            }
            entries.push(normalised);
        }
        entries.sort_unstable();
        entries.dedup();
        Ok(Self { entries })
    }

    /// Whether the list is empty, so every host the SSRF rules allow is allowed.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether `url`'s host is on the list. An empty list admits every URL; a URL that does not
    /// parse or has no host is refused by a non-empty one.
    #[must_use]
    pub fn admits(&self, url: &str) -> bool {
        if self.is_open() {
            return true;
        }
        let Some(host) = host_of(url) else {
            return false;
        };
        self.entries
            .iter()
            .any(|entry| match entry.strip_prefix("*.") {
                Some(parent) => host
                    .strip_suffix(parent)
                    .is_some_and(|label| label.len() > 1 && label.ends_with('.')),
                None => *entry == host,
            })
    }
}

/// `url`'s host in one spelling, so two addresses at one host compare equal; `None` if it does not parse.
pub(crate) fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url).ok().and_then(|parsed| {
        parsed.host().map(|host| match host {
            url::Host::Domain(name) => name.trim_end_matches('.').to_ascii_lowercase(),
            url::Host::Ipv4(address) => address.to_string(),
            url::Host::Ipv6(address) => address.to_string(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::AllowedHosts;

    fn list(entries: &[&str]) -> AllowedHosts {
        let owned: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
        AllowedHosts::new(&owned).unwrap_or_default()
    }

    #[test]
    fn an_empty_list_admits_everything() {
        assert!(list(&[]).admits("https://anywhere.example.net/hook"));
    }

    #[test]
    fn an_exact_host_admits_only_itself() {
        let hosts = list(&["Hooks.Example.com"]);
        assert!(hosts.admits("https://hooks.example.com/a?b=c"));
        assert!(hosts.admits("https://HOOKS.example.com.:8443/a"));
        assert!(!hosts.admits("https://evil-hooks.example.com/"));
        assert!(!hosts.admits("https://hooks.example.com.evil.net/"));
        assert!(!hosts.admits("not a url"));
    }

    #[test]
    fn a_wildcard_admits_subdomains_but_not_the_parent_or_lookalikes() {
        let hosts = list(&["*.partner.example"]);
        assert!(hosts.admits("https://a.partner.example/"));
        assert!(hosts.admits("https://a.b.partner.example/"));
        assert!(!hosts.admits("https://partner.example/"));
        assert!(!hosts.admits("https://evilpartner.example/"));
    }

    #[test]
    fn an_ip_literal_is_matched_as_written() {
        let hosts = list(&["203.0.113.5", "2001:DB8:0::5"]);
        assert!(hosts.admits("https://203.0.113.5/hook"));
        assert!(hosts.admits("https://[2001:db8::5]/hook"));
        assert!(!hosts.admits("https://203.0.113.6/hook"));
    }

    #[test]
    fn a_malformed_entry_is_refused_at_load() {
        for bad in [
            "https://hooks.example.com",
            "hooks.example.com/path",
            "hooks.example.com:443",
            "a b.example.com",
            "*",
            "*.",
            "foo.*.example.com",
            "",
        ] {
            assert!(
                AllowedHosts::new(&[bad.to_owned()]).is_err(),
                "{bad} should be refused"
            );
        }
        let too_many: Vec<String> = (0..257).map(|n| format!("h{n}.example.com")).collect();
        assert!(AllowedHosts::new(&too_many).is_err());
    }
}
