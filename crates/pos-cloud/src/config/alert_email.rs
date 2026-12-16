// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `[alert_email]` in `cloud.toml`: the deployer's SMTP server for the email alert channel
//! ([ADR-0282](../../../../docs/adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)).
//!
//! Every value is the deployer's: there is no default host, account or password in the source. The
//! password is never printed (`Debug` redacts it) and never leaves for anywhere but this server.

use serde::Deserialize;

/// The most recipients one deployment's alerts go to.
pub(crate) const MAX_RECIPIENTS: usize = 10;

/// How TLS is set up with the SMTP server. There is no plain mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SmtpTls {
    /// TLS from the first byte, usually port 465.
    #[default]
    Implicit,
    /// `STARTTLS` after the greeting, usually port 587; refused when the server does not offer it.
    Starttls,
}

const fn default_smtp_port() -> u16 {
    465
}

/// The deployer's SMTP server and who the alerts go to.
#[derive(Clone, Deserialize)]
pub struct AlertEmail {
    /// The SMTP server's host name, as its certificate names it.
    pub smtp_host: String,
    /// Its port; 465 unless set.
    #[serde(default = "default_smtp_port")]
    pub smtp_port: u16,
    /// `implicit` (the default) or `starttls`.
    #[serde(default)]
    pub tls: SmtpTls,
    /// The account to sign in as, with [`Self::password`]; both or neither.
    #[serde(default)]
    pub username: Option<String>,
    /// The account's password. Deployer-owned; rotated by editing `cloud.toml` and restarting.
    #[serde(default)]
    pub password: Option<String>,
    /// The `From:` line, `alerts@example.com` or `POS Cloud <alerts@example.com>`.
    pub from: String,
    /// Who the alerts go to, 1 to [`MAX_RECIPIENTS`] addresses.
    pub to: Vec<String>,
}

impl core::fmt::Debug for AlertEmail {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("AlertEmail")
            .field("smtp_host", &self.smtp_host)
            .field("smtp_port", &self.smtp_port)
            .field("tls", &self.tls)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("recipients", &self.to.len())
            .finish_non_exhaustive()
    }
}

/// Whether `address` is a bare mailbox: one `@`, something on each side, a dot in the domain, and
/// nothing that could break an SMTP command line or a header.
fn is_mailbox(address: &str) -> bool {
    let bad = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | '"');
    match address.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.contains('@')
                && !address.chars().any(bad)
        }
        None => false,
    }
}

impl AlertEmail {
    /// The bare address of the `From:` line, for `MAIL FROM`.
    #[must_use]
    pub fn from_address(&self) -> String {
        match (self.from.rfind('<'), self.from.rfind('>')) {
            (Some(open), Some(close)) if open < close => self.from[open + 1..close].to_owned(),
            _ => self.from.trim().to_owned(),
        }
    }

    /// The username and password, when both are set.
    #[must_use]
    pub fn credentials(&self) -> Option<(String, String)> {
        Some((self.username.clone()?, self.password.clone()?))
    }

    /// Checks the section at boot.
    ///
    /// # Errors
    ///
    /// A message naming the `alert_email` key that cannot be honoured. Never the password.
    pub fn validate(&self) -> Result<(), String> {
        let host_ok = !self.smtp_host.is_empty()
            && self
                .smtp_host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
        if !host_ok {
            return Err(
                "alert_email.smtp_host must be a host name, such as smtp.example.com".into(),
            );
        }
        if self.smtp_port == 0 {
            return Err("alert_email.smtp_port must be a port, such as 465 or 587".into());
        }
        if self.username.is_some() != self.password.is_some() {
            return Err(
                "alert_email.username and alert_email.password come as a pair: set both or neither"
                    .into(),
            );
        }
        let printable = |text: &str| !text.chars().any(char::is_control);
        if !printable(&self.from) || !is_mailbox(&self.from_address()) {
            return Err("alert_email.from must be an address, such as alerts@example.com".into());
        }
        if self.to.is_empty() || self.to.len() > MAX_RECIPIENTS {
            return Err(format!(
                "alert_email.to must name 1 to {MAX_RECIPIENTS} addresses"
            ));
        }
        if let Some(bad) = self.to.iter().position(|address| !is_mailbox(address)) {
            return Err(format!("alert_email.to[{bad}] is not an address"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{AlertEmail, SmtpTls};

    fn parsed(toml: &str) -> AlertEmail {
        toml::from_str(toml).expect("parses")
    }

    const MINIMAL: &str = "smtp_host = \"smtp.example.com\"\nfrom = \"alerts@example.com\"\nto = [\"ops@example.com\"]\n";

    #[test]
    fn a_minimal_section_takes_implicit_tls_on_465_and_validates() {
        let email = parsed(MINIMAL);
        assert_eq!(email.smtp_port, 465);
        assert_eq!(email.tls, SmtpTls::Implicit);
        assert_eq!(email.credentials(), None);
        assert!(email.validate().is_ok());
    }

    #[test]
    fn what_cannot_be_honoured_is_refused_at_boot() {
        let mut email = parsed(MINIMAL);
        email.username = Some("alerts".into());
        assert!(email.validate().expect_err("half a pair").contains("pair"));
        email.password = Some("not-a-real-password".into());
        assert!(email.validate().is_ok());

        let mut email = parsed(MINIMAL);
        email.to = vec!["ops@example.com\r\nRCPT TO:<x@y.z>".into()];
        assert!(email.validate().is_err(), "no line break into the envelope");
        email.to = Vec::new();
        assert!(email.validate().is_err());
        email.to = (0..11).map(|n| format!("ops{n}@example.com")).collect();
        assert!(email.validate().is_err());

        let mut email = parsed(MINIMAL);
        email.smtp_host = "smtp.example.com:25".into();
        assert!(email.validate().is_err());
        let email = parsed(&MINIMAL.replace("alerts@example.com", "nobody"));
        assert!(email.validate().is_err());
        assert!(toml::from_str::<AlertEmail>(&format!("{MINIMAL}tls = \"none\"\n")).is_err());
    }

    #[test]
    fn the_from_line_may_carry_a_name() {
        let email = parsed(&MINIMAL.replace(
            "\"alerts@example.com\"",
            "\"POS Cloud <alerts@example.com>\"",
        ));
        assert_eq!(email.from_address(), "alerts@example.com");
        assert!(email.validate().is_ok());
    }

    #[test]
    fn the_password_is_never_printed() {
        let mut email = parsed(MINIMAL);
        email.username = Some("alerts".into());
        email.password = Some("not-a-real-password".into());
        let printed = format!("{email:?}");
        assert!(!printed.contains("not-a-real-password"), "{printed}");
        assert!(!printed.contains("ops@example.com"), "{printed}");
    }
}
