//! A container console's WebSocket (C5 Task 8, decision 1): from
//! Bottleship's own page only; its first message is the one-use ticket and
//! the size. Relayed to the machine until it ends, is closed, goes 15
//! minutes without typing, reaches an hour, or the sign-in ends (checked
//! every 30 seconds). Opening and closing are logged, never what was typed.

use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use ghostship_proto::ToGhostship;
use ghostship_proto::terminal::{
    IDLE_SECONDS, MAX_INPUT, TerminalClose, TerminalInput, TerminalKind, TerminalResize, encode,
};
use serde::Deserialize;

use crate::auth::{
    AccountId, Event as LogEvent, Session, TwoStepAdminSession, record_admin_change,
};
use crate::machines::consoles::{self, Asked, Claim, Event};
use crate::machines::{self, Answer, words};
use crate::web::now;
use crate::web::request::{Context, SessionToken};

/// Whether the WebSocket comes from Bottleship's own page: an `Origin`
/// naming this host (browsers always send one for WebSockets).
pub fn same_origin(headers: &HeaderMap, host: Option<&str>) -> bool {
    let (Some(origin), Some(host)) = (
        headers
            .get(axum::http::header::ORIGIN)
            .and_then(|value| value.to_str().ok()),
        host,
    ) else {
        return false;
    };
    let named = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    named.is_some_and(|named| named.eq_ignore_ascii_case(host))
}

/// `GET /admin/machines/console/socket` (WebSocket). The page's first
/// message is `{"ticket", "rows", "cols"}`.
pub async fn socket(
    who: TwoStepAdminSession,
    (context, headers, ws): (Context, HeaderMap, WebSocketUpgrade),
) -> Response {
    if !same_origin(&headers, context.host.as_deref()) {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |mut socket| async move {
            let first = tokio::time::timeout(Duration::from_secs(10), socket.recv()).await;
            let Some(first) = (match first {
                Ok(Some(Ok(Message::Text(text)))) => first_from(text.as_str()),
                _ => None,
            }) else {
                return say_closed(socket, words::CONSOLE_GONE).await;
            };
            let Some(asked) = consoles::take(&first.ticket, who.account_id()) else {
                return say_closed(socket, words::CONSOLE_GONE).await;
            };
            let size = ghostship_proto::terminal::size(first.rows, first.cols);
            match consoles::claim(&asked) {
                Ok((session, events)) => {
                    relay(socket, context, who, asked, size, session, events).await;
                }
                Err(Claim::AlreadyOpen) => say_closed(socket, words::CONSOLE_ALREADY).await,
                Err(Claim::NoRandom) => say_closed(socket, words::CONSOLE_GONE).await,
            }
        })
}

async fn say_closed(mut socket: WebSocket, why: &str) {
    let said = serde_json::json!({ "closed": why }).to_string();
    let _ = socket.send(Message::Text(said.into())).await;
    let _ = socket.send(Message::Close(None)).await;
}

/// The longest a console stays open, typing or not.
pub const MOST_SECONDS: u64 = 60 * 60;

#[derive(Deserialize)]
struct Size {
    rows: u16,
    cols: u16,
}

/// The page's first message: its ticket and size.
#[derive(Deserialize)]
pub(crate) struct First {
    pub(crate) ticket: String,
    pub(crate) rows: u16,
    pub(crate) cols: u16,
}

pub(crate) fn first_from(text: &str) -> Option<First> {
    serde_json::from_str(text).ok()
}

pub(crate) fn size_from(text: &str) -> Option<(u16, u16)> {
    let size: Size = serde_json::from_str(text).ok()?;
    Some(ghostship_proto::terminal::size(size.rows, size.cols))
}

async fn still_signed_in(
    context: &Context,
    token: Option<&SessionToken>,
    account: AccountId,
) -> bool {
    let Some(token) = token else { return false };
    matches!(
        context.state.auth.session_for_token(token.as_str(), now()).await,
        Ok(Some(Session::TwoStepAdmin(admin))) if admin.account_id() == account
    )
}

async fn log(context: &Context, who: &TwoStepAdminSession, machine: &str, what: String) {
    let (admin, from, at, name) = (who.as_admin(), context.from, now(), machine.to_string());
    let logged = context
        .state
        .db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                LogEvent::SettingChanged,
                words::LOG_SUBJECT,
                Some((&name, &what)),
                from,
            )
        })
        .await;
    if let Err(error) = logged {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

async fn relay(
    mut socket: WebSocket,
    context: Context,
    who: TwoStepAdminSession,
    asked: Asked,
    (rows, cols): (u16, u16),
    session: String,
    mut events: tokio::sync::mpsc::Receiver<Event>,
) {
    let hub = machines::Hub::new(context.state.db.clone());
    let machine = asked.machine.clone();
    let attach = asked.kind == TerminalKind::Attach;
    let opened = hub
        .terminal_open(&machine, &session, &asked, rows, cols)
        .await;
    if !matches!(opened, Answer::Done(_)) {
        consoles::release(&session);
        let said = words::answer(&opened).1;
        say_closed(socket, &said).await;
        return;
    }
    let machine_name = machine_name(&context, &machine).await;
    log(
        &context,
        &who,
        &machine_name,
        words::console_log(&asked.container, attach, true),
    )
    .await;
    let token = context.token.clone();
    let began = Instant::now();
    let mut last_typed = began;
    let mut check = tokio::time::interval(Duration::from_secs(30));
    check.tick().await;
    let mut ended_there = false;
    let why = loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Binary(typed))) => {
                    last_typed = Instant::now();
                    for chunk in typed.chunks(MAX_INPUT) {
                        let input = ToGhostship::TerminalInput(TerminalInput { at: now(), session: session.clone(), data: encode(chunk) });
                        if !hub.terminal_send(&machine, input) {
                            break;
                        }
                    }
                }
                Some(Ok(Message::Text(text))) => {
                    if let Some((rows, cols)) = size_from(text.as_str()) {
                        let resize = ToGhostship::TerminalResize(TerminalResize { at: now(), session: session.clone(), rows, cols });
                        hub.terminal_send(&machine, resize);
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break words::CONSOLE_CLOSED.to_string(),
                Some(Ok(_)) => {}
            },
            event = events.recv() => match event {
                Some(Event::Output(shown)) => {
                    if socket.send(Message::Binary(shown.into())).await.is_err() {
                        break words::CONSOLE_CLOSED.to_string();
                    }
                }
                Some(Event::Closed(why)) => {
                    ended_there = true;
                    break why;
                }
                None => break words::CONSOLE_CLOSED.to_string(),
            },
            _ = check.tick() => {
                if last_typed.elapsed() >= Duration::from_secs(IDLE_SECONDS) {
                    break words::CONSOLE_IDLE.to_string();
                }
                if began.elapsed() >= Duration::from_secs(MOST_SECONDS) {
                    break words::CONSOLE_TIME_UP.to_string();
                }
                if !still_signed_in(&context, token.as_ref(), who.account_id()).await {
                    break words::CONSOLE_SIGNED_OUT.to_string();
                }
            }
        }
    };
    if !ended_there {
        hub.terminal_send(
            &machine,
            ToGhostship::TerminalClose(TerminalClose {
                at: now(),
                session: session.clone(),
            }),
        );
    }
    consoles::release(&session);
    say_closed(socket, &why).await;
    log(
        &context,
        &who,
        &machine_name,
        words::console_log(&asked.container, attach, false),
    )
    .await;
}

async fn machine_name(context: &Context, id: &str) -> String {
    let lookup = id.to_string();
    context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
        .ok()
        .flatten()
        .map_or_else(|| id.to_string(), |machine| machine.name)
}
