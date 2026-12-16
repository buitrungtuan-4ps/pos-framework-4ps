//! The SMTP dialogue against a scripted server, the message, and the date line.

use base64::Engine as _;
use pos_proto::{TenantId, Timestamp, Ulid};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};

use super::{Envelope, ask_for_tls, compose, deliver, offers, rfc5322_date};
use crate::alerts::model::{AlertKind, FiringAlert};
use crate::config::{AlertEmail, SmtpTls};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(seconds * 1_000).expect("an instant")
}

fn settings() -> AlertEmail {
    AlertEmail {
        smtp_host: "smtp.example.com".to_owned(),
        smtp_port: 465,
        tls: SmtpTls::Implicit,
        username: Some("alerts@example.com".to_owned()),
        password: Some("not-a-real-password".to_owned()),
        from: "POS Cloud <alerts@example.com>".to_owned(),
        to: vec!["ops@example.com".to_owned()],
    }
}

fn offline() -> FiringAlert {
    FiringAlert::new(
        AlertKind::StoreOffline,
        Some(TenantId::new(Ulid::from_u128(1))),
        "01STORE0000000000000000AA",
        "\u{201c}Cửa hàng 1\u{201d} has not checked in for 12 minutes",
        serde_json::json!({ "silent_secs": 720 }),
    )
}

/// A server that answers each line it reads with the next reply of `script`, and records what it
/// was sent; lines inside `DATA` are recorded as `data: …` and not answered.
async fn serve(
    server: DuplexStream,
    greeting: &'static str,
    script: Vec<&'static str>,
) -> Vec<String> {
    let (read, mut write) = tokio::io::split(server);
    let mut lines = BufReader::new(read).lines();
    write.write_all(greeting.as_bytes()).await.expect("greet");
    let mut heard = Vec::new();
    let mut replies = script.into_iter();
    let mut in_data = false;
    while let Ok(Some(line)) = lines.next_line().await {
        if in_data && line != "." {
            heard.push(format!("data: {line}"));
            continue;
        }
        heard.push(line.clone());
        let Some(reply) = replies.next() else { break };
        write.write_all(reply.as_bytes()).await.expect("reply");
        in_data = line == "DATA";
    }
    heard
}

#[tokio::test]
async fn a_batch_is_submitted_with_credentials_and_every_recipient() {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let script = vec![
        "250-smtp.example.com\r\n250 AUTH PLAIN\r\n",
        "235 ok\r\n",
        "250 ok\r\n",
        "250 ok\r\n",
        "250 ok\r\n",
        "354 go on\r\n",
        "250 queued\r\n",
        "221 bye\r\n",
    ];
    let server = tokio::spawn(serve(server, "220 smtp.example.com\r\n", script));
    let to = vec!["ops@example.com".to_owned(), "owner@example.com".to_owned()];
    let message = compose(&settings(), at(1_700_000_000), &[offline()]);
    let envelope = Envelope {
        from: "alerts@example.com".to_owned(),
        to: &to,
        credentials: Some(("alerts@example.com".to_owned(), "pw".to_owned())),
        message: message.as_bytes(),
    };
    deliver(BufReader::new(client), &envelope, true)
        .await
        .expect("delivered");
    let heard = server.await.expect("the server ran");
    let token = base64::engine::general_purpose::STANDARD.encode("\0alerts@example.com\0pw");
    assert_eq!(heard[0], "EHLO pos-cloud.invalid");
    assert_eq!(heard[1], format!("AUTH PLAIN {token}"));
    assert_eq!(heard[2], "MAIL FROM:<alerts@example.com>");
    assert_eq!(heard[3], "RCPT TO:<ops@example.com>");
    assert_eq!(heard[4], "RCPT TO:<owner@example.com>");
    assert_eq!(heard[5], "DATA");
    assert!(
        heard
            .iter()
            .any(|line| line == "data: Content-Transfer-Encoding: base64")
    );
    assert!(heard.iter().any(|line| line == "."), "the data is ended");
    assert_eq!(heard.last().map(String::as_str), Some("QUIT"));
}

#[tokio::test]
async fn a_refused_recipient_is_an_error_and_never_a_panic() {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let script = vec![
        "250 smtp.example.com\r\n",
        "250 ok\r\n",
        "550 no such user\r\n",
    ];
    let _server = tokio::spawn(serve(server, "220 hi\r\n", script));
    let to = vec!["nobody@example.com".to_owned()];
    let envelope = Envelope {
        from: "alerts@example.com".to_owned(),
        to: &to,
        credentials: None,
        message: b"Subject: x\r\n\r\nx\r\n",
    };
    let error = deliver(BufReader::new(client), &envelope, true)
        .await
        .expect_err("the server refused");
    assert!(error.to_string().contains("550"), "{error}");
}

#[tokio::test]
async fn starttls_is_required_and_mail_is_never_sent_in_the_clear() {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let _server = tokio::spawn(serve(
        server,
        "220 hi\r\n",
        vec!["250-smtp.example.com\r\n250 AUTH PLAIN\r\n"],
    ));
    let error = ask_for_tls(&mut BufReader::new(client))
        .await
        .expect_err("no STARTTLS offered");
    assert!(error.to_string().contains("STARTTLS"), "{error}");

    let (client, server) = tokio::io::duplex(64 * 1024);
    let _server = tokio::spawn(serve(
        server,
        "220 hi\r\n",
        vec![
            "250-smtp.example.com\r\n250-STARTTLS\r\n250 AUTH PLAIN\r\n",
            "220 go ahead\r\n",
        ],
    ));
    ask_for_tls(&mut BufReader::new(client))
        .await
        .expect("offered and accepted");
}

#[test]
fn an_ehlo_reply_is_read_by_its_extension_words() {
    let ehlo = "250-smtp.example.com\n250-STARTTLS\n250 AUTH PLAIN LOGIN\n";
    assert!(offers(ehlo, "starttls"));
    assert!(offers(ehlo, "AUTH"));
    assert!(!offers(ehlo, "SMTPUTF8"));
}

#[test]
fn the_message_carries_the_webhook_fields_in_base64_utf8() {
    let message = compose(&settings(), at(1_700_000_000), &[offline()]);
    assert!(message.contains("Subject: [POS Cloud] 1 alert: store_offline\r\n"));
    assert!(message.contains("To: ops@example.com\r\n"));
    assert!(message.contains("Date: Tue, 14 Nov 2023 22:13:20 +0000\r\n"));
    assert!(message.ends_with("\r\n"));
    let body = message.split("\r\n\r\n").nth(1).expect("a body");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(body.replace("\r\n", ""))
        .expect("base64");
    let text = String::from_utf8(decoded).expect("utf-8");
    assert!(text.contains("WARNING store_offline"));
    assert!(text.contains("Cửa hàng 1"), "non-ASCII survives: {text}");
    assert!(text.contains("01STORE0000000000000000AA"));
    assert!(
        !message.contains("not-a-real-password"),
        "the password is never in the message"
    );
}

#[test]
fn the_date_line_is_rfc_5322() {
    assert_eq!(rfc5322_date(at(0)), "Thu, 01 Jan 1970 00:00:00 +0000");
    assert_eq!(
        rfc5322_date(at(951_782_400)),
        "Tue, 29 Feb 2000 00:00:00 +0000"
    );
    assert_eq!(
        rfc5322_date(at(1_797_465_599)),
        "Wed, 16 Dec 2026 23:59:59 +0000"
    );
}
