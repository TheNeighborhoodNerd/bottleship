//! Links Bottleship emails (roadmap step 16): the link that confirms an address,
//! and sending it. The reset link is in [`super::forgot`].

use axum::http::HeaderValue;
use axum::http::header::REFERRER_POLICY;
use axum::response::Response;
use maud::html;

use crate::auth::{EmailConfirmed, Exposure};
use crate::mail::{Mail, Message};
use crate::web::pages::common::{EMAIL_CONFIRM, answer, server_error};
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, page, submit_button};
use crate::web::{AppState, Context, Posted, now};

/// How sending a link went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSent {
    Sent,
    /// No mail service is set up: nothing was sent.
    NoMail,
    /// The mail service said no (logged on the server, and shown on the Mail
    /// page).
    Failed,
}

/// The full address of one of Bottleship's pages, for a link in an email. It is
/// built from Bottleship's **own** address, never from an address a request named:
/// otherwise a stranger (or an admin's browser) could have Bottleship email a real
/// link that points at another machine. Online that is the domain set on
/// the Caddy page (https); at home, the address set on the Mail page (http).
/// Both need an admin signed in with two-factor to change. `None` while
/// neither is known.
pub async fn full_link(state: &AppState, path_and_query: &str) -> Option<String> {
    match state.auth.exposure().await.ok()? {
        Exposure::Online => {
            let domain = state.caddy.settings().await.ok()?.domain?;
            Some(format!("https://{domain}{path_and_query}"))
        }
        Exposure::HomeNetworkOnly => {
            let address = state.mail.settings().await.ok()??.link_address;
            (!address.is_empty()).then(|| format!("http://{address}{path_and_query}"))
        }
    }
}

/// A message holding one link: the words, the link, then a footer.
/// `None` if `to` isn't an address.
pub fn link_message(
    ui: &Ui,
    to: &str,
    subject: Text,
    body: Text,
    link: &str,
    footer: Text,
) -> Option<Message> {
    let text = format!("{}\n\n{link}\n\n{}", ui.t(body), ui.t(footer));
    Message::new(to, &ui.t(subject), &text).ok()
}

/// Sends `messages` after the answer has gone (one connection for all), so
/// answering takes no longer when there is something to send. A failure is
/// said on the server and shown on the Mail page.
pub fn send_in_background(mail: Mail, messages: Vec<Message>) {
    tokio::spawn(async move {
        if let Err(error) = mail.send_all(messages, now()).await {
            crate::mail::log_failure(&error);
        }
    });
}

/// Emails `address` its confirm link.
pub async fn send_confirm(context: &Context, address: &str, code: &str) -> LinkSent {
    let mail = &context.state.mail;
    match mail.is_set_up().await {
        Ok(true) => {}
        Ok(false) => return LinkSent::NoMail,
        Err(error) => {
            crate::mail::log_failure(&error);
            return LinkSent::Failed;
        }
    }
    let Some(link) = full_link(&context.state, &format!("/email/confirm?code={code}")).await else {
        crate::mail::log_no_address();
        return LinkSent::Failed;
    };
    let ui = Ui::current();
    let Some(message) = link_message(
        &ui,
        address,
        Text::ConfirmMailSubject,
        Text::ConfirmMailBody,
        &link,
        Text::ConfirmMailFooter,
    ) else {
        return LinkSent::Failed;
    };
    match mail.send(message, now()).await {
        Ok(()) => LinkSent::Sent,
        Err(error) => {
            crate::mail::log_failure(&error);
            LinkSent::Failed
        }
    }
}

/// The address holds a one-time code: it must not be sent on to another
/// site as the "page you came from", nor to Bottleship's own Home (an
/// admin's uploaded page can read where its visitor came from).
/// `strict-origin` names only `http://address`, never the page; not
/// `no-referrer`, with which browsers send `Origin: null` on the page's own
/// form over plain http, and the CSRF check refuses it.
pub fn private(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("strict-origin"));
    response
}

/// `GET /email/confirm?code=…`: a page with a button. Opening the link
/// changes nothing, since mail scanners open links on their own (a review
/// of step 16): only the button confirms.
pub async fn confirm_page(context: Context) -> Response {
    let code = context.query.get("code").unwrap_or("").to_string();
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::ConfirmEmailTitle)) }
        p { (ui.t(Text::ConfirmEmailIntro)) }
        form method="post" action=(EMAIL_CONFIRM) {
            (hidden_field("code", &code))
            (submit_button(&ui, Text::ConfirmEmailButton))
        }
    };
    private(page(&ui, Text::ConfirmEmailTitle, false, main))
}

/// `POST /email/confirm`: confirms the address the link was sent to (only
/// that one, within a day, once).
pub async fn confirm(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let code = answer(&answers, "code");
    let confirmed = match context.state.auth.confirm_email(code, now()).await {
        Ok(confirmed) => confirmed,
        Err(error) => return server_error(error),
    };
    let ui = Ui::current();
    let (title, body) = match confirmed {
        EmailConfirmed::Yes => (Text::EmailConfirmedTitle, Text::EmailConfirmedBody),
        EmailConfirmed::NotValid => (Text::EmailLinkNotValidTitle, Text::EmailLinkNotValidBody),
        // Said only here, to whoever reads this mailbox (see EmailChange).
        EmailConfirmed::UsedElsewhere => (Text::EmailLinkNotValidTitle, Text::EmailTaken),
    };
    let main = html! {
        h1 { (ui.t(title)) }
        p { (ui.t(body)) }
    };
    private(page(&ui, title, false, main))
}
