//! MongoDB check (0.0.5): sign in with SCRAM-SHA-256 and send `ping`.
//!
//! This is a small client of our own, not the official `mongodb` driver,
//! for faults found in the driver's source (version 3.11):
//!
//! - It looks the server's name up itself (`runtime/resolver.rs`) and has no
//!   way to be given addresses, so a check would go round
//!   [`crate::fetch::vet`], which every check's address must pass. The
//!   other drivers used here (PostgreSQL, MySQL, Redis) can be handed the
//!   vetted addresses.
//! - Its encrypted connection uses `aws-lc-rs`, a C crypto library this
//!   project keeps out, checks against its own bundle of roots rather than
//!   this computer's certificates, and cannot check an address given as a
//!   number against a name.
//! - It brings about 25 new crates for a check that needs three requests.
//!
//! What a check needs is small: `isMaster` (to learn which sign-in methods
//! the account has), `saslStart` and `saslContinue` (SCRAM-SHA-256, RFC
//! 5802), and `ping`. Hashing is `ring`'s; the password is prepared with
//! `stringprep` (SASLprep). SCRAM-SHA-1 (servers before MongoDB 4.0, or an
//! account kept with only that method) is not supported and is said so,
//! rather than called a wrong password.
//!
//! The answer comes from whatever listens at the address, so every length is
//! checked before it is used, a message may not be longer than
//! [`MOST_MESSAGE`], documents are read without recursion, and the number
//! of hashing rounds the server asks for must lie between
//! [`FEWEST_ROUNDS`] and [`MOST_ROUNDS`]. The hashing runs on a blocking
//! thread, not on the async ones. Nothing the server says is kept; only a
//! [`Why`] of our own comes out.

use std::num::NonZeroU32;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::rand::SecureRandom;
use ring::{digest, hmac, pbkdf2};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::why::Why;

/// The longest message accepted from the server.
const MOST_MESSAGE: usize = 64 * 1024;
/// SCRAM rounds: MongoDB's own minimum, and a ceiling so a stranger cannot
/// make the check spin.
const FEWEST_ROUNDS: u32 = 4096;
const MOST_ROUNDS: u32 = 250_000;
/// Longest salt accepted.
const MOST_SALT: usize = 256;
/// The wire protocol's message type that carries a command.
const OP_MSG: i32 = 2013;
/// The mechanism this check speaks.
const SCRAM: &str = "SCRAM-SHA-256";

/// A value written into a command.
enum Value<'a> {
    Int(i32),
    Text(&'a str),
    Bytes(&'a [u8]),
    Bool(bool),
    Doc(Vec<(&'a str, Value<'a>)>),
}

fn put_name(out: &mut Vec<u8>, kind: u8, name: &str) {
    out.push(kind);
    out.extend_from_slice(name.as_bytes());
    out.push(0);
}

fn put_doc(out: &mut Vec<u8>, fields: &[(&str, Value<'_>)]) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    for (name, value) in fields {
        match value {
            Value::Int(number) => {
                put_name(out, 0x10, name);
                out.extend_from_slice(&number.to_le_bytes());
            }
            Value::Text(text) => {
                put_name(out, 0x02, name);
                let len = i32::try_from(text.len() + 1).unwrap_or(i32::MAX);
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(text.as_bytes());
                out.push(0);
            }
            Value::Bytes(bytes) => {
                put_name(out, 0x05, name);
                let len = i32::try_from(bytes.len()).unwrap_or(i32::MAX);
                out.extend_from_slice(&len.to_le_bytes());
                out.push(0);
                out.extend_from_slice(bytes);
            }
            Value::Bool(yes) => {
                put_name(out, 0x08, name);
                out.push(u8::from(*yes));
            }
            Value::Doc(inner) => {
                put_name(out, 0x03, name);
                put_doc(out, inner);
            }
        }
    }
    out.push(0);
    let len = i32::try_from(out.len() - start).unwrap_or(i32::MAX);
    out[start..start + 4].copy_from_slice(&len.to_le_bytes());
}

/// One command as a whole message.
fn message(request: i32, fields: &[(&str, Value<'_>)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&0u32.to_le_bytes()); // flags
    body.push(0); // one section: a document
    put_doc(&mut body, fields);
    let mut out = Vec::with_capacity(16 + body.len());
    let len = i32::try_from(16 + body.len()).unwrap_or(i32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&request.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes()); // responding to nothing
    out.extend_from_slice(&OP_MSG.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// What was read from the server was not a message we understand.
#[derive(Debug, PartialEq, Eq)]
struct Bad;

/// The parts of a reply the check uses.
#[derive(Debug, Default, PartialEq, Eq)]
struct Reply {
    ok: bool,
    code: Option<i64>,
    conversation: Option<i32>,
    done: Option<bool>,
    payload: Option<Vec<u8>>,
    /// `saslSupportedMechs`, when the server sent it (it does for an
    /// account it knows).
    mechs: Option<Vec<String>>,
}

fn i32_at(data: &[u8], at: usize) -> Result<i32, Bad> {
    data.get(at..at + 4)
        .and_then(|bytes| bytes.try_into().ok())
        .map(i32::from_le_bytes)
        .ok_or(Bad)
}

/// How many bytes a value of this type takes at the start of `rest`.
fn value_len(kind: u8, rest: &[u8]) -> Result<usize, Bad> {
    let len = match kind {
        0x01 | 0x09 | 0x11 | 0x12 => 8,
        0x02 => {
            let n = usize::try_from(i32_at(rest, 0)?).map_err(|_| Bad)?;
            4usize.checked_add(n).ok_or(Bad)?
        }
        0x03 | 0x04 => {
            let n = usize::try_from(i32_at(rest, 0)?).map_err(|_| Bad)?;
            if n < 5 {
                return Err(Bad);
            }
            n
        }
        0x05 => {
            let n = usize::try_from(i32_at(rest, 0)?).map_err(|_| Bad)?;
            5usize.checked_add(n).ok_or(Bad)?
        }
        0x07 => 12,
        0x08 => 1,
        0x0A => 0,
        0x10 => 4,
        0x13 => 16,
        _ => return Err(Bad),
    };
    (len <= rest.len()).then_some(len).ok_or(Bad)
}

/// An element: its type, its name and its value's bytes.
type Element<'a> = (u8, &'a str, &'a [u8]);

/// The elements of a document body (after its length, before its last 0
/// byte): each as its type, name and value bytes. Nothing recursive: a
/// nested document is handed back as bytes.
fn elements(body: &[u8]) -> Result<Vec<Element<'_>>, Bad> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < body.len() {
        let kind = body[at];
        at += 1;
        let end = body[at..].iter().position(|&b| b == 0).ok_or(Bad)?;
        let name = std::str::from_utf8(&body[at..at + end]).map_err(|_| Bad)?;
        at += end + 1;
        let len = value_len(kind, &body[at..])?;
        out.push((kind, name, &body[at..at + len]));
        at += len;
        // A message never holds more than a few dozen fields.
        if out.len() > 512 {
            return Err(Bad);
        }
    }
    Ok(out)
}

/// A whole document (length, elements, 0 byte): its elements.
fn document(data: &[u8]) -> Result<Vec<Element<'_>>, Bad> {
    let len = usize::try_from(i32_at(data, 0)?).map_err(|_| Bad)?;
    if len < 5 || len > data.len() || data[len - 1] != 0 {
        return Err(Bad);
    }
    elements(&data[4..len - 1])
}

fn number(kind: u8, value: &[u8]) -> Option<i64> {
    match kind {
        0x10 => i32_at(value, 0).ok().map(i64::from),
        0x12 => value
            .get(..8)
            .and_then(|bytes| bytes.try_into().ok())
            .map(i64::from_le_bytes),
        0x01 => value
            .get(..8)
            .and_then(|bytes| bytes.try_into().ok())
            .map(f64::from_le_bytes)
            .filter(|n| n.is_finite())
            // The server's small whole numbers (`ok: 1.0`).
            .map(|n| n as i64),
        _ => None,
    }
}

/// The text of a string value (its length, the bytes, a 0 byte).
fn text(value: &[u8]) -> Option<&str> {
    let n = usize::try_from(i32_at(value, 0).ok()?).ok()?;
    if n < 1 || value.len() < 4 + n || value[4 + n - 1] != 0 {
        return None;
    }
    std::str::from_utf8(&value[4..4 + n - 1]).ok()
}

/// The reply in a message body (after its 16-byte header).
fn parse_body(body: &[u8]) -> Result<Reply, Bad> {
    let flags = u32::from_le_bytes(body.get(..4).ok_or(Bad)?.try_into().map_err(|_| Bad)?);
    // A checksum, or a "more to come" the check never asked for.
    if flags != 0 || body.get(4) != Some(&0) {
        return Err(Bad);
    }
    let mut reply = Reply::default();
    for (kind, name, value) in document(&body[5..])? {
        match (name, kind) {
            ("ok", _) => reply.ok = number(kind, value).ok_or(Bad)? != 0,
            ("code", _) => reply.code = number(kind, value),
            ("conversationId", 0x10) => reply.conversation = i32_at(value, 0).ok(),
            ("done", 0x08) => reply.done = value.first().map(|&b| b != 0),
            ("payload", 0x05) => {
                let n = usize::try_from(i32_at(value, 0)?).map_err(|_| Bad)?;
                reply.payload = Some(value.get(5..5 + n).ok_or(Bad)?.to_vec());
            }
            ("saslSupportedMechs", 0x04) => {
                let inner = document(value)?;
                let words: Vec<String> = inner
                    .iter()
                    .filter(|(kind, _, _)| *kind == 0x02)
                    .filter_map(|(_, _, value)| text(value).map(str::to_string))
                    .take(16)
                    .collect();
                reply.mechs = Some(words);
            }
            _ => {}
        }
    }
    Ok(reply)
}

/// Reads one message and what it says. A cut-off or silent connection is no
/// answer; a message that is wrong is a question that failed.
async fn read_reply<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Reply, Why> {
    let mut head = [0u8; 16];
    stream
        .read_exact(&mut head)
        .await
        .map_err(|_| Why::NoAnswer)?;
    let len = i32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let op = i32::from_le_bytes([head[12], head[13], head[14], head[15]]);
    // The header, flags, section kind and an empty document, at least.
    let len = usize::try_from(len).map_err(|_| Why::DatabaseQuestion)?;
    if !(16 + 4 + 1 + 5..=MOST_MESSAGE).contains(&len) || op != OP_MSG {
        return Err(Why::DatabaseQuestion);
    }
    let mut body = vec![0u8; len - 16];
    stream
        .read_exact(&mut body)
        .await
        .map_err(|_| Why::NoAnswer)?;
    parse_body(&body).map_err(|Bad| Why::DatabaseQuestion)
}

async fn send<S: AsyncWrite + Unpin>(stream: &mut S, bytes: &[u8]) -> Result<(), Why> {
    stream.write_all(bytes).await.map_err(|_| Why::NoAnswer)?;
    stream.flush().await.map_err(|_| Why::NoAnswer)
}

/// MongoDB's own codes for a sign-in that did not work.
fn refused(reply: &Reply) -> Why {
    match reply.code {
        // 18 AuthenticationFailed, 11 UserNotFound, 13 Unauthorized
        Some(18 | 11 | 13) => Why::DatabaseLogin,
        // 334 MechanismUnavailable
        Some(334) => Why::DatabaseMethod,
        _ => Why::DatabaseQuestion,
    }
}

/// `n=user` with the two characters SCRAM keeps for itself written out.
fn scram_name(user: &str) -> String {
    user.replace('=', "=3D").replace(',', "=2C")
}

/// The first message's part after the channel-binding flags: `n=..,r=..`.
fn first_bare(user: &str, nonce: &str) -> String {
    format!("n={},r={nonce}", scram_name(user))
}

/// What the server said first: `r=<nonce>,s=<salt>,i=<rounds>`.
struct ServerFirst {
    nonce: String,
    salt: Vec<u8>,
    rounds: u32,
}

fn parse_server_first(said: &str, ours: &str) -> Option<ServerFirst> {
    let mut nonce = None;
    let mut salt = None;
    let mut rounds = None;
    for part in said.split(',') {
        let (key, value) = part.split_once('=')?;
        match key {
            "r" => nonce = Some(value),
            "s" => salt = Some(value),
            "i" => rounds = Some(value),
            // `m=` is a mandatory extension nobody supports.
            "m" => return None,
            _ => {}
        }
    }
    let nonce = nonce?;
    // The server's nonce must start with ours, and add to it.
    if !nonce.starts_with(ours) || nonce.len() <= ours.len() {
        return None;
    }
    let salt = STANDARD
        .decode(salt?)
        .ok()
        .filter(|s| s.len() <= MOST_SALT)?;
    let rounds: u32 = rounds?.parse().ok()?;
    if !(FEWEST_ROUNDS..=MOST_ROUNDS).contains(&rounds) {
        return None;
    }
    Some(ServerFirst {
        nonce: nonce.to_string(),
        salt,
        rounds,
    })
}

/// The proof to send, and the signature the server must send back.
struct Proof {
    client_final: String,
    server_key: hmac::Key,
    auth_message: String,
}

fn sign(key: &[u8], data: &[u8]) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), data)
}

/// The slow part: from the password and the server's salt to the proof.
fn prove(password: &str, first: &ServerFirst, bare: &str, server_first: &str) -> Option<Proof> {
    let rounds = NonZeroU32::new(first.rounds)?;
    let mut salted = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        rounds,
        &first.salt,
        password.as_bytes(),
        &mut salted,
    );
    let client_key = sign(&salted, b"Client Key");
    let stored = digest::digest(&digest::SHA256, client_key.as_ref());
    let without_proof = format!("c=biws,r={}", first.nonce);
    let auth_message = format!("{bare},{server_first},{without_proof}");
    let signature = sign(stored.as_ref(), auth_message.as_bytes());
    let proof: Vec<u8> = client_key
        .as_ref()
        .iter()
        .zip(signature.as_ref())
        .map(|(a, b)| a ^ b)
        .collect();
    let server_key = sign(&salted, b"Server Key");
    Some(Proof {
        client_final: format!("{without_proof},p={}", STANDARD.encode(proof)),
        server_key: hmac::Key::new(hmac::HMAC_SHA256, server_key.as_ref()),
        auth_message,
    })
}

/// Does the server's last message carry the signature only a server that
/// knows the password's key could make?
fn server_is_genuine(proof: &Proof, said: &str) -> bool {
    said.strip_prefix("v=")
        .and_then(|signature| STANDARD.decode(signature.trim_end()).ok())
        .is_some_and(|signature| {
            hmac::verify(&proof.server_key, proof.auth_message.as_bytes(), &signature).is_ok()
        })
}

/// Signs in with SCRAM-SHA-256 and asks `ping`. `auth_db` is where the
/// account is kept (`admin` unless the check says otherwise).
pub async fn ping<S>(stream: &mut S, user: &str, password: &str, auth_db: &str) -> Result<(), Why>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if user.is_empty() {
        return Err(Why::DatabaseLogin);
    }
    let auth_db = if auth_db.is_empty() { "admin" } else { auth_db };

    // 1. Which methods does the account have?
    let wanted = format!("{auth_db}.{user}");
    send(
        stream,
        &message(
            1,
            &[
                ("isMaster", Value::Int(1)),
                ("saslSupportedMechs", Value::Text(&wanted)),
                ("$db", Value::Text("admin")),
            ],
        ),
    )
    .await?;
    let hello = read_reply(stream).await?;
    if !hello.ok {
        return Err(Why::DatabaseQuestion);
    }
    if let Some(mechs) = &hello.mechs
        && !mechs.iter().any(|mech| mech == SCRAM)
    {
        // Another method only (SCRAM-SHA-1 for an account made before
        // MongoDB 4.0): not a wrong password.
        return Err(Why::DatabaseMethod);
    }

    // 2. First message.
    let prepared = stringprep::saslprep(password).map_err(|_| Why::DatabaseLogin)?;
    let mut random = [0u8; 24];
    ring::rand::SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| Why::NoAnswer)?;
    let nonce = STANDARD.encode(random);
    let bare = first_bare(user, &nonce);
    let client_first = format!("n,,{bare}");
    send(
        stream,
        &message(
            2,
            &[
                ("saslStart", Value::Int(1)),
                ("mechanism", Value::Text(SCRAM)),
                ("payload", Value::Bytes(client_first.as_bytes())),
                ("autoAuthorize", Value::Int(1)),
                (
                    "options",
                    Value::Doc(vec![("skipEmptyExchange", Value::Bool(true))]),
                ),
                ("$db", Value::Text(auth_db)),
            ],
        ),
    )
    .await?;
    let started = read_reply(stream).await?;
    if !started.ok {
        return Err(refused(&started));
    }
    let (Some(conversation), Some(payload)) = (started.conversation, started.payload) else {
        return Err(Why::DatabaseQuestion);
    };
    let server_first = String::from_utf8(payload).map_err(|_| Why::DatabaseQuestion)?;
    let first = parse_server_first(&server_first, &nonce).ok_or(Why::DatabaseQuestion)?;

    // 3. The proof (hashing, on a thread of its own).
    let prepared = prepared.into_owned();
    let proof = {
        let server_first = server_first.clone();
        let bare = bare.clone();
        tokio::task::spawn_blocking(move || prove(&prepared, &first, &bare, &server_first))
            .await
            .ok()
            .flatten()
            .ok_or(Why::DatabaseQuestion)?
    };
    send(
        stream,
        &message(
            3,
            &[
                ("saslContinue", Value::Int(1)),
                ("conversationId", Value::Int(conversation)),
                ("payload", Value::Bytes(proof.client_final.as_bytes())),
                ("$db", Value::Text(auth_db)),
            ],
        ),
    )
    .await?;
    let continued = read_reply(stream).await?;
    if !continued.ok {
        return Err(refused(&continued));
    }
    let said = continued
        .payload
        .and_then(|payload| String::from_utf8(payload).ok())
        .ok_or(Why::DatabaseQuestion)?;
    if !server_is_genuine(&proof, &said) {
        return Err(Why::DatabaseQuestion);
    }
    if continued.done != Some(true) {
        // A server that does not skip the empty last exchange.
        send(
            stream,
            &message(
                4,
                &[
                    ("saslContinue", Value::Int(1)),
                    ("conversationId", Value::Int(conversation)),
                    ("payload", Value::Bytes(b"")),
                    ("$db", Value::Text(auth_db)),
                ],
            ),
        )
        .await?;
        let last = read_reply(stream).await?;
        if !last.ok || last.done != Some(true) {
            return Err(refused(&last));
        }
    }

    // 4. The one fixed question.
    send(
        stream,
        &message(5, &[("ping", Value::Int(1)), ("$db", Value::Text("admin"))]),
    )
    .await?;
    let pong = read_reply(stream).await?;
    if pong.ok {
        Ok(())
    } else {
        Err(Why::DatabaseQuestion)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A reply as the server would write it: a header, flags, a document.
    fn reply_bytes(fields: &[(&str, Value<'_>)]) -> Vec<u8> {
        message(9, fields)
    }

    fn parse_whole(bytes: &[u8]) -> Result<Reply, Bad> {
        parse_body(&bytes[16..])
    }

    #[test]
    fn a_reply_is_read_back_from_its_bytes() {
        let bytes = reply_bytes(&[
            ("conversationId", Value::Int(7)),
            ("done", Value::Bool(true)),
            ("payload", Value::Bytes(b"v=abc")),
            ("ok", Value::Int(1)),
        ]);
        let reply = parse_whole(&bytes).unwrap();
        assert!(reply.ok);
        assert_eq!(reply.conversation, Some(7));
        assert_eq!(reply.done, Some(true));
        assert_eq!(reply.payload.as_deref(), Some(&b"v=abc"[..]));
    }

    #[test]
    fn a_reply_cut_off_anywhere_is_refused_and_never_panics() {
        let bytes = reply_bytes(&[
            ("conversationId", Value::Int(7)),
            ("payload", Value::Bytes(b"r=abc,s=c2FsdA==,i=4096")),
            ("ok", Value::Int(1)),
        ]);
        for cut in 17..bytes.len() {
            assert!(
                parse_body(&bytes[16..cut]).is_err(),
                "cut at {cut} was accepted"
            );
        }
    }

    #[test]
    fn nonsense_bodies_are_refused_and_never_panic() {
        // Every possible first byte, and some lengths that lie.
        for first in 0..=255u8 {
            let _ = parse_body(&[0, 0, 0, 0, 0, 9, 0, 0, 0, first, b'a', 0, 1, 2, 3, 0]);
            let _ = parse_body(&[first; 40]);
        }
        // A string that claims more than the message has.
        let mut lying = reply_bytes(&[("ok", Value::Int(1))]);
        let at = 16 + 5; // the document
        lying.splice(
            at + 4..at + 4,
            [0x02, b'x', 0, 0xff, 0xff, 0xff, 0x7f].iter().copied(),
        );
        let len = (lying.len() - at) as i32;
        lying[at..at + 4].copy_from_slice(&len.to_le_bytes());
        assert!(parse_whole(&lying).is_err());
        // A nested document that claims a negative length.
        assert!(
            parse_body(&[
                0, 0, 0, 0, 0, 12, 0, 0, 0, 0x03, b'a', 0, 0xff, 0xff, 0xff, 0xff, 0, 0
            ])
            .is_err()
        );
        // A checksum flag nobody asked for.
        let mut flagged = reply_bytes(&[("ok", Value::Int(1))]);
        flagged[16] = 1;
        assert!(parse_whole(&flagged).is_err());
    }

    #[tokio::test]
    async fn an_oversized_or_wrong_message_is_a_failed_question() {
        for (len, op) in [
            (MOST_MESSAGE as i32 + 1, OP_MSG),
            (i32::MAX, OP_MSG),
            (-5, OP_MSG),
            (30, 1),
        ] {
            let mut head = Vec::new();
            head.extend_from_slice(&len.to_le_bytes());
            head.extend_from_slice(&[0; 8]);
            head.extend_from_slice(&op.to_le_bytes());
            head.extend_from_slice(&[0; 40]);
            let mut stream = &head[..];
            assert_eq!(read_reply(&mut stream).await, Err(Why::DatabaseQuestion));
        }
        // Silence, and a connection that closes mid-message, are no answer.
        let mut nothing: &[u8] = &[];
        assert_eq!(read_reply(&mut nothing).await, Err(Why::NoAnswer));
        let bytes = reply_bytes(&[("ok", Value::Int(1))]);
        let mut cut = &bytes[..bytes.len() - 3];
        assert_eq!(read_reply(&mut cut).await, Err(Why::NoAnswer));
    }

    #[test]
    fn the_servers_first_message_is_checked() {
        let ours = "abcdef";
        let good = "r=abcdefXYZ,s=c2FsdHNhbHQ=,i=15000";
        let first = parse_server_first(good, ours).unwrap();
        assert_eq!((first.rounds, first.salt.len()), (15000, 8));
        // The nonce must start with ours and add to it.
        assert!(parse_server_first("r=zzzdefXYZ,s=c2FsdA==,i=15000", ours).is_none());
        assert!(parse_server_first("r=abcdef,s=c2FsdA==,i=15000", ours).is_none());
        // Rounds below the floor or above the ceiling.
        assert!(parse_server_first("r=abcdefX,s=c2FsdA==,i=4095", ours).is_none());
        assert!(parse_server_first("r=abcdefX,s=c2FsdA==,i=4096", ours).is_some());
        assert!(parse_server_first("r=abcdefX,s=c2FsdA==,i=250000", ours).is_some());
        assert!(parse_server_first("r=abcdefX,s=c2FsdA==,i=250001", ours).is_none());
        assert!(parse_server_first("r=abcdefX,s=c2FsdA==,i=4294967295", ours).is_none());
        // A salt that is not base64, or is too long; a missing part; an
        // extension we do not know.
        assert!(parse_server_first("r=abcdefX,s=!!!,i=15000", ours).is_none());
        let long = STANDARD.encode([1u8; MOST_SALT + 1]);
        assert!(parse_server_first(&format!("r=abcdefX,s={long},i=15000"), ours).is_none());
        assert!(parse_server_first("r=abcdefX,i=15000", ours).is_none());
        assert!(parse_server_first("m=x,r=abcdefX,s=c2FsdA==,i=15000", ours).is_none());
    }

    #[test]
    fn user_names_keep_scrams_two_characters_out_of_the_way() {
        assert_eq!(scram_name("a=b,c"), "a=3Db=2Cc");
    }

    /// The server's side of SCRAM, for the test: the proof must verify,
    /// and a server that does not know the password must be told apart.
    #[test]
    fn the_proof_matches_what_a_server_that_knows_the_password_expects() {
        let nonce = "clientnonce";
        let bare = first_bare("watch", nonce);
        let server_first = "r=clientnonceSERVER,s=c2FsdHNhbHQ=,i=4096";
        let first = parse_server_first(server_first, nonce).unwrap();
        let proof = prove("pencil", &first, &bare, server_first).unwrap();

        // What the server stores for the account.
        let mut salted = [0u8; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            NonZeroU32::new(4096).unwrap(),
            b"saltsalt",
            b"pencil",
            &mut salted,
        );
        let stored = digest::digest(&digest::SHA256, sign(&salted, b"Client Key").as_ref());
        // It recovers the client key from the proof and checks the stored one.
        let sent = proof
            .client_final
            .rsplit_once(",p=")
            .map(|(_, p)| STANDARD.decode(p).unwrap())
            .unwrap();
        let signature = sign(stored.as_ref(), proof.auth_message.as_bytes());
        let key: Vec<u8> = sent
            .iter()
            .zip(signature.as_ref())
            .map(|(a, b)| a ^ b)
            .collect();
        assert_eq!(
            digest::digest(&digest::SHA256, &key).as_ref(),
            stored.as_ref()
        );

        // Its own signature is accepted; anything else is not.
        let server_key = sign(&salted, b"Server Key");
        let good = sign(server_key.as_ref(), proof.auth_message.as_bytes());
        assert!(server_is_genuine(
            &proof,
            &format!("v={}", STANDARD.encode(good))
        ));
        assert!(!server_is_genuine(&proof, "v=AAAA"));
        assert!(!server_is_genuine(&proof, "e=invalid-proof"));
        assert!(!server_is_genuine(&proof, ""));
    }

    #[test]
    fn a_wrong_password_makes_a_different_proof() {
        let nonce = "n";
        let bare = first_bare("watch", nonce);
        let server_first = "r=nX,s=c2FsdHNhbHQ=,i=4096";
        let first = parse_server_first(server_first, nonce).unwrap();
        let a = prove("right", &first, &bare, server_first).unwrap();
        let b = prove("wrong", &first, &bare, server_first).unwrap();
        assert_ne!(a.client_final, b.client_final);
    }

    #[test]
    fn mongodbs_codes_for_a_refused_sign_in_are_sorted() {
        let with = |code| Reply {
            code: Some(code),
            ..Reply::default()
        };
        assert_eq!(refused(&with(18)), Why::DatabaseLogin);
        assert_eq!(refused(&with(11)), Why::DatabaseLogin);
        assert_eq!(refused(&with(334)), Why::DatabaseMethod);
        assert_eq!(refused(&with(2)), Why::DatabaseQuestion);
        assert_eq!(refused(&Reply::default()), Why::DatabaseQuestion);
    }

    #[tokio::test]
    async fn an_account_with_only_scram_sha_1_is_said_to_be_so_not_a_wrong_password() {
        // The server's `isMaster` answer, then nothing more is asked.
        let hello = {
            let mut body = Vec::new();
            body.extend_from_slice(&0u32.to_le_bytes());
            body.push(0);
            // { ok: 1, saslSupportedMechs: ["SCRAM-SHA-1"] }, by hand: the
            // array is a nested document with a string element.
            let mut array = vec![0, 0, 0, 0, 0x02, b'0', 0];
            array.extend_from_slice(&12i32.to_le_bytes());
            array.extend_from_slice(b"SCRAM-SHA-1\0");
            array.push(0);
            let n = array.len() as i32;
            array[..4].copy_from_slice(&n.to_le_bytes());
            let mut elements = vec![0x10, b'o', b'k', 0, 1, 0, 0, 0];
            elements.extend_from_slice(&[0x04]);
            elements.extend_from_slice(b"saslSupportedMechs\0");
            elements.extend_from_slice(&array);
            let mut full = ((elements.len() + 5) as i32).to_le_bytes().to_vec();
            full.extend_from_slice(&elements);
            full.push(0);
            body.extend_from_slice(&full);
            let mut out = Vec::new();
            out.extend_from_slice(&((16 + body.len()) as i32).to_le_bytes());
            out.extend_from_slice(&[0; 8]);
            out.extend_from_slice(&OP_MSG.to_le_bytes());
            out.extend_from_slice(&body);
            out
        };
        let (mut client, mut server) = tokio::io::duplex(4096);
        let answer = tokio::spawn(async move {
            let mut ask = [0u8; 1024];
            let _ = server.read(&mut ask).await;
            let _ = server.write_all(&hello).await;
            server
        });
        let result = ping(&mut client, "watch", "pencil", "").await;
        let _ = answer.await;
        assert_eq!(result, Err(Why::DatabaseMethod));
    }
}
