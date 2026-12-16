// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The email alert channel
//! ([ADR-0282](../../../../docs/adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)
//! decisions 1 to 5).
//!
//! Newly-opened alerts go to a deployer's SMTP server as one plain-text message per batch, beside
//! the signed webhook. It is SMTP submission over the TLS stack the cloud already has, with no mail
//! crate:
//!
//! - **TLS always.** `implicit` (port 465) opens TLS first; `starttls` (port 587) asks for it and
//!   refuses to go on when the server does not offer it. There is no plain mode. The certificate is
//!   verified against the same roots the webhook sender uses.
//! - **Credentials only inside TLS**, as `AUTH PLAIN`. They are the deployer's, set in their own
//!   `cloud.toml`, never logged and never sent anywhere but their server.
//! - **The body is the webhook body's fields and nothing more**, base64-encoded UTF-8, so a store's
//!   name with non-ASCII letters arrives intact and no line can be mistaken for the end of the data.
//! - **One attempt, bounded in time.** A failure goes to the evaluator's health detail and the log,
//!   as the webhook's does; it never fails the pass.

use core::fmt::Write as _;
use core::time::Duration;
use std::sync::Arc;

use base64::Engine as _;
use pos_proto::Timestamp;
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader,
};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};

use super::channel::{AlertChannel, ChannelError};
use super::model::FiringAlert;
use crate::config::{AlertEmail, SmtpTls};

/// The most a whole delivery may take, connection to `QUIT`.
pub const DELIVERY_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest reply line read from the server, in bytes.
const MAX_REPLY_LINE: u64 = 1024;

/// The most lines one reply may have.
const MAX_REPLY_LINES: usize = 64;

/// The name the cloud greets the server with.
const HELO_NAME: &str = "pos-cloud.invalid";

/// The email channel over a deployer's SMTP server.
#[derive(Clone)]
pub struct EmailAlertChannel {
    settings: Arc<AlertEmail>,
    tls: Arc<ClientConfig>,
}

impl core::fmt::Debug for EmailAlertChannel {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The settings carry the password; only the host is safe to print.
        formatter
            .debug_struct("EmailAlertChannel")
            .field("smtp_host", &self.settings.smtp_host)
            .finish_non_exhaustive()
    }
}

impl EmailAlertChannel {
    /// The channel over `settings`, verifying the server against the bundled web PKI roots.
    ///
    /// # Panics
    ///
    /// If the `ring` provider cannot supply the safe default TLS versions, which it always can.
    #[must_use]
    pub fn new(settings: AlertEmail) -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls = ClientConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("the ring provider supplies the safe default protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        Self {
            settings: Arc::new(settings),
            tls: Arc::new(tls),
        }
    }

    async fn send(&self, message: &[u8]) -> Result<(), ChannelError> {
        let settings = &*self.settings;
        let tcp = TcpStream::connect((settings.smtp_host.as_str(), settings.smtp_port))
            .await
            .map_err(|error| {
                ChannelError::new(format!("could not reach the SMTP server: {error}"))
            })?;
        let name = ServerName::try_from(settings.smtp_host.clone())
            .map_err(|_| ChannelError::new("the SMTP host is not a valid TLS server name"))?;
        let connector = TlsConnector::from(Arc::clone(&self.tls));
        let envelope = Envelope {
            from: settings.from_address(),
            to: &settings.to,
            credentials: settings.credentials(),
            message,
        };
        match settings.tls {
            SmtpTls::Implicit => {
                let stream = connector
                    .connect(name, tcp)
                    .await
                    .map_err(|error| tls_failed(&error))?;
                deliver(BufReader::new(stream), &envelope, true).await
            }
            SmtpTls::Starttls => {
                let mut plain = BufReader::new(tcp);
                ask_for_tls(&mut plain).await?;
                let stream = connector
                    .connect(name, plain.into_inner())
                    .await
                    .map_err(|error| tls_failed(&error))?;
                deliver(BufReader::new(stream), &envelope, false).await
            }
        }
    }
}

fn tls_failed(error: &std::io::Error) -> ChannelError {
    ChannelError::new(format!("TLS with the SMTP server failed: {error}"))
}

impl AlertChannel for EmailAlertChannel {
    async fn deliver(&self, now: Timestamp, alerts: &[FiringAlert]) -> Result<(), ChannelError> {
        let message = compose(&self.settings, now, alerts);
        tokio::time::timeout(DELIVERY_TIMEOUT, self.send(message.as_bytes()))
            .await
            .map_err(|_| ChannelError::new("the SMTP server did not answer in time"))?
    }
}

/// What one delivery says to the server.
struct Envelope<'a> {
    from: String,
    to: &'a [String],
    credentials: Option<(String, String)>,
    message: &'a [u8],
}

fn write_failed(error: &std::io::Error) -> ChannelError {
    ChannelError::new(format!("writing to the SMTP server failed: {error}"))
}

/// Reads one reply, multi-line or not, and checks its code is `expected`.
async fn expect_reply<S>(stream: &mut BufReader<S>, expected: u16) -> Result<String, ChannelError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut text = String::new();
    for _ in 0..MAX_REPLY_LINES {
        let mut line = Vec::new();
        let read = (&mut *stream)
            .take(MAX_REPLY_LINE)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|error| {
                ChannelError::new(format!("reading the SMTP reply failed: {error}"))
            })?;
        if read == 0 || !line.ends_with(b"\n") {
            return Err(ChannelError::new("the SMTP server sent no complete reply"));
        }
        let line = String::from_utf8_lossy(&line).trim_end().to_owned();
        let more = line.as_bytes().get(3) == Some(&b'-');
        text.push_str(&line);
        text.push('\n');
        if !more {
            let code = line.get(..3).unwrap_or("");
            if code.parse::<u16>().ok() == Some(expected) {
                return Ok(text);
            }
            return Err(ChannelError::new(format!(
                "the SMTP server answered {code:?} where {expected} was expected"
            )));
        }
    }
    Err(ChannelError::new("the SMTP server's reply was too long"))
}

/// Sends one command line and reads its reply.
async fn command<S>(
    stream: &mut BufReader<S>,
    line: &str,
    expected: u16,
) -> Result<String, ChannelError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let inner = stream.get_mut();
    inner
        .write_all(format!("{line}\r\n").as_bytes())
        .await
        .map_err(|error| write_failed(&error))?;
    inner.flush().await.map_err(|error| write_failed(&error))?;
    expect_reply(stream, expected).await
}

/// The plain half of STARTTLS: the greeting, `EHLO`, and `STARTTLS`, refusing a server that does not
/// offer it, so credentials and alerts never cross in the clear.
async fn ask_for_tls<S>(stream: &mut BufReader<S>) -> Result<(), ChannelError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    expect_reply(stream, 220).await?;
    let ehlo = command(stream, &format!("EHLO {HELO_NAME}"), 250).await?;
    if !offers(&ehlo, "STARTTLS") {
        return Err(ChannelError::new(
            "the SMTP server does not offer STARTTLS; mail is never sent in the clear",
        ));
    }
    command(stream, "STARTTLS", 220).await?;
    Ok(())
}

/// Whether an `EHLO` reply lists `extension`.
fn offers(ehlo: &str, extension: &str) -> bool {
    ehlo.lines().any(|line| {
        line.get(4..)
            .and_then(|rest| rest.split_whitespace().next())
            .is_some_and(|word| word.eq_ignore_ascii_case(extension))
    })
}

/// The protected half: the greeting (for implicit TLS), `EHLO`, `AUTH PLAIN`, the envelope, the
/// data and `QUIT`.
async fn deliver<S>(
    mut stream: BufReader<S>,
    envelope: &Envelope<'_>,
    greeted_here: bool,
) -> Result<(), ChannelError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if greeted_here {
        expect_reply(&mut stream, 220).await?;
    }
    command(&mut stream, &format!("EHLO {HELO_NAME}"), 250).await?;
    if let Some((username, password)) = &envelope.credentials {
        let token =
            base64::engine::general_purpose::STANDARD.encode(format!("\0{username}\0{password}"));
        command(&mut stream, &format!("AUTH PLAIN {token}"), 235)
            .await
            .map_err(|_| ChannelError::new("the SMTP server refused the credentials"))?;
    }
    command(&mut stream, &format!("MAIL FROM:<{}>", envelope.from), 250).await?;
    for recipient in envelope.to {
        command(&mut stream, &format!("RCPT TO:<{recipient}>"), 250).await?;
    }
    command(&mut stream, "DATA", 354).await?;
    stream
        .get_mut()
        .write_all(envelope.message)
        .await
        .map_err(|error| write_failed(&error))?;
    command(&mut stream, ".", 250).await?;
    // The message is accepted; a server that drops the line before answering `QUIT` changes nothing.
    let _ignored = command(&mut stream, "QUIT", 221).await;
    Ok(())
}

/// The whole message: headers, then the batch as base64 UTF-8 text, CRLF line endings throughout,
/// ending with a CRLF so the caller's `.` line terminates the data.
#[must_use]
pub fn compose(settings: &AlertEmail, now: Timestamp, alerts: &[FiringAlert]) -> String {
    let mut kinds: Vec<&str> = alerts.iter().map(|alert| alert.kind.as_str()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    let subject = format!(
        "[POS Cloud] {} alert{}: {}",
        alerts.len(),
        if alerts.len() == 1 { "" } else { "s" },
        kinds.join(", ")
    );
    let mut body = String::new();
    for alert in alerts {
        let tenant = alert
            .tenant_id
            .map_or_else(|| "server-wide".to_owned(), |id| id.as_ulid().to_string());
        let _ = writeln!(
            body,
            "{} {}\n  {}\n  tenant: {tenant}\n  key: {}\n  detail: {}\n",
            alert.severity.as_str().to_ascii_uppercase(),
            alert.kind.as_str(),
            alert.summary,
            alert.dedup_key,
            alert.detail,
        );
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(body.as_bytes());
    let mut lines = String::new();
    for chunk in encoded.as_bytes().chunks(76) {
        lines.push_str(&String::from_utf8_lossy(chunk));
        lines.push_str("\r\n");
    }
    format!(
        "From: {}\r\nTo: {}\r\nSubject: {subject}\r\nDate: {}\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n\
         {lines}",
        settings.from,
        settings.to.join(", "),
        rfc5322_date(now),
    )
}

/// `Wed, 16 Dec 2026 09:30:00 +0000`, from the pass's instant, without a date crate.
fn rfc5322_date(now: Timestamp) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let seconds = now.as_milliseconds_since_epoch().div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let in_day = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days, for the proleptic Gregorian calendar.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let weekday = usize::try_from(days.rem_euclid(7))
        .ok()
        .and_then(|index| WEEKDAYS.get(index))
        .copied()
        .unwrap_or("Thu");
    let month_name = usize::try_from(month - 1)
        .ok()
        .and_then(|index| MONTHS.get(index))
        .copied()
        .unwrap_or("Jan");
    format!(
        "{weekday}, {day:02} {month_name} {year} {:02}:{:02}:{:02} +0000",
        in_day / 3600,
        (in_day % 3600) / 60,
        in_day % 60
    )
}

#[cfg(test)]
#[path = "email/tests.rs"]
mod tests;
