//! The mail module's own tests: messages, presets, settings and sending,
//! with an in-memory mailbox in place of a mail service.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use super::*;
use crate::auth::{Auth, SecretKey};
use crate::config::Config;

const NOW: i64 = 1_800_000_000;

async fn mail_with(sender: Arc<dyn Sender>) -> (Mail, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::db::open(&Config::with_data_dir(dir.path()))
        .await
        .unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    (Mail::new(db, auth.mail_sealer(), sender), dir)
}

fn fastmail() -> MailSettings {
    MailSettings {
        preset: "fastmail".into(),
        host: "smtp.fastmail.com".into(),
        port: 465,
        security: Security::Tls,
        username: "sam@example.com".into(),
        from_address: "sam@example.com".into(),
        from_name: "Sam's Bottleship".into(),
        link_address: "bottleship.lan:8585".into(),
        trusted_certificate: None,
        last_problem: None,
        last_sent_at: None,
    }
}

#[test]
fn a_message_with_line_breaks_in_the_subject_adds_no_header() {
    let message =
        Message::new("robin@example.com", "Hi\r\nBcc: thief@example.com", "Body").unwrap();
    let text = message.formatted(&fastmail()).unwrap();
    assert!(
        !text
            .lines()
            .any(|line| line.to_ascii_lowercase().starts_with("bcc:")),
        "{text}"
    );
    let subjects = text
        .lines()
        .filter(|line| line.to_ascii_lowercase().starts_with("subject:"))
        .count();
    assert_eq!(subjects, 1, "{text}");
}

#[test]
fn a_from_name_with_line_breaks_adds_no_header() {
    let mut settings = fastmail();
    settings.from_name = "Bottleship\r\nBcc: thief@example.com".into();
    let text = Message::new("robin@example.com", "Hello", "Body")
        .unwrap()
        .formatted(&settings)
        .unwrap();
    assert!(
        !text
            .lines()
            .any(|line| line.to_ascii_lowercase().starts_with("bcc:")),
        "{text}"
    );
}

#[test]
fn a_bad_address_is_refused() {
    for bad in [
        "",
        "robin",
        "robin@",
        "a@b\r\nBcc: c@d",
        "two@a.com, three@b.com",
    ] {
        assert_eq!(
            Message::new(bad, "Hello", "Body").unwrap_err(),
            MailRefused::NotAnAddress,
            "{bad:?}"
        );
    }
}

#[test]
fn presets_fill_in_server_port_and_security() {
    let fastmail = preset("fastmail").unwrap();
    assert_eq!(
        (fastmail.host, fastmail.port, fastmail.security),
        ("smtp.fastmail.com", 465, Security::Tls)
    );
    let outlook = preset("outlook").unwrap();
    assert_eq!(
        (outlook.host, outlook.port, outlook.security),
        ("smtp-mail.outlook.com", 587, Security::StartTls)
    );
    // Gmail is back (2026-12-04), after the privacy-friendly ones.
    let gmail = preset("gmail").unwrap();
    assert_eq!(
        (gmail.host, gmail.port, gmail.security),
        ("smtp.gmail.com", 587, Security::StartTls)
    );
    assert_eq!(PRESETS[PRESETS.len() - 2].key, "gmail");
    // Your own server: the owner types the address.
    assert_eq!(preset("own").unwrap().host, "");
    assert_eq!(PRESETS.len(), 8);
    assert_eq!(PRESETS[0].key, "own");
    assert!(preset("nope").is_none());
}

#[tokio::test]
async fn the_mail_password_is_sealed_and_never_in_settings() {
    let mailbox = Arc::new(Mailbox::default());
    let (mail, dir) = mail_with(mailbox.clone()).await;
    assert!(!mail.is_set_up().await.unwrap());
    mail.save(fastmail(), Some("app password 123".into()))
        .await
        .unwrap();
    assert!(mail.is_set_up().await.unwrap());

    // Not in the database as typed.
    let db = std::fs::read(dir.path().join("bottleship.db")).unwrap();
    assert!(!db.windows(16).any(|w| w == b"app password 123"));
    // Saving again with no password keeps the stored one.
    mail.save(fastmail(), None).await.unwrap();
    mail.send(
        Message::new("robin@example.com", "Hello", "Body").unwrap(),
        NOW,
    )
    .await
    .unwrap();
    let sent = mailbox.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].connection.password, "app password 123");
    assert_eq!(sent[0].connection.host, "smtp.fastmail.com");
    assert!(sent[0].text.contains("robin@example.com"));
}

#[tokio::test]
async fn nothing_is_sent_until_mail_is_set_up() {
    let mailbox = Arc::new(Mailbox::default());
    let (mail, _dir) = mail_with(mailbox.clone()).await;
    let sent = mail
        .send(
            Message::new("robin@example.com", "Hello", "Body").unwrap(),
            NOW,
        )
        .await;
    assert!(matches!(sent, Err(MailError::NotSetUp)));
    assert!(mailbox.sent().is_empty());
}

#[tokio::test]
async fn a_failed_send_is_remembered_for_the_admin() {
    let mailbox = Arc::new(Mailbox::failing("535 authentication failed"));
    let (mail, _dir) = mail_with(mailbox).await;
    mail.save(fastmail(), Some("wrong".into())).await.unwrap();
    let sent = mail
        .send(
            Message::new("robin@example.com", "Hello", "Body").unwrap(),
            NOW,
        )
        .await;
    assert!(sent.is_err());
    let settings = mail.settings().await.unwrap().unwrap();
    assert!(settings.last_problem.unwrap().contains("535"));
    assert_eq!(settings.last_sent_at, None);
    // The problem never shows the password.
    assert!(!format!("{:?}", mail.settings().await.unwrap()).contains("wrong"));
}

#[tokio::test]
async fn forgetting_mail_removes_the_settings_and_password() {
    let mailbox = Arc::new(Mailbox::default());
    let (mail, _dir) = mail_with(mailbox).await;
    mail.save(fastmail(), Some("secret".into())).await.unwrap();
    mail.forget().await.unwrap();
    assert!(!mail.is_set_up().await.unwrap());
    assert!(mail.settings().await.unwrap().is_none());
}

#[tokio::test]
async fn several_messages_go_over_one_connection() {
    let mailbox = Arc::new(Mailbox::default());
    let (mail, _dir) = mail_with(mailbox.clone()).await;
    mail.save(fastmail(), Some("secret".into())).await.unwrap();
    let messages = ["a@example.com", "b@example.com", "c@example.com"]
        .into_iter()
        .map(|to| Message::new(to, "Alert", "Body").unwrap())
        .collect();
    mail.send_all(messages, NOW).await.unwrap();
    assert_eq!(mailbox.sent().len(), 3);
    assert_eq!(mailbox.connections(), 1);
    // Nothing to send: no connection at all.
    mail.send_all(Vec::new(), NOW).await.unwrap();
    assert_eq!(mailbox.connections(), 1);
}

#[tokio::test]
async fn a_trusted_certificate_must_be_the_one_shown() {
    let mailbox = Arc::new(Mailbox::default());
    let (mail, _dir) = mail_with(mailbox.clone()).await;
    mailbox.set_certificate(&[1; 32]);
    let fingerprint = mail
        .look_at_certificate("bridge.lan", 1025, Security::StartTls)
        .await
        .unwrap();
    assert_eq!(fingerprint, vec![1; 32]);
    let mut settings = fastmail();
    settings.trusted_certificate = Some(fingerprint);
    mail.save(settings, Some("bridge password".into()))
        .await
        .unwrap();
    let saved = mail.settings().await.unwrap().unwrap();
    assert_eq!(saved.trusted_certificate, Some(vec![1; 32]));

    let hello = || Message::new("robin@example.com", "Hello", "Body").unwrap();
    mail.send(hello(), NOW).await.unwrap();
    assert_eq!(
        mailbox.sent()[0].connection.trusted_certificate,
        Some(vec![1; 32])
    );

    // The server now shows another certificate: nothing goes, and the Mail
    // page says why.
    mailbox.set_certificate(&[2; 32]);
    let sent = mail.send(hello(), NOW + 1).await;
    assert!(matches!(sent, Err(MailError::CertificateChanged)));
    assert_eq!(mailbox.sent().len(), 1);
    let problem = mail
        .settings()
        .await
        .unwrap()
        .unwrap()
        .last_problem
        .unwrap();
    assert!(problem.contains("different certificate"));
}

#[test]
fn fingerprints_are_shown_as_people_compare_them() {
    assert_eq!(fingerprint_text(&[0xab, 0x01, 0xff]), "AB:01:FF");
}

/// #129: the mail server's address gets the same check as widgets: the
/// cloud metadata address and Caddy's admin port are refused before any
/// connection is made.
#[tokio::test]
async fn mail_never_connects_to_a_back_room() {
    for (host, port) in [
        ("169.254.169.254", 587),
        ("127.0.0.1", 2019),
        ("[fe80::1]", 465),
    ] {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let refused = open(host, port, Security::StartTls, None, true).await;
        let Err(MailError::Service(why)) = refused else {
            panic!("{host}:{port} was not refused");
        };
        assert!(why.contains("does not read"), "{host}:{port}: {why}");
    }
}
