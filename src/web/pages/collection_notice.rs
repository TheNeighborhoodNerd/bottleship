//! Incoming notices for a table (job 7, part B): the public address a
//! donation site posts to, and the admin form on a table's settings page.
//! See `collections::notices` for what is kept (only the listed fields) and
//! what is not (the notice itself).

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AccountId, AdminSession};
use crate::collections::notices::{self, Refused};
use crate::collections::{Changer, CollectionId};
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_COLLECTION, ADMIN_COLLECTION_NOTICE, NOTICE_PREFIX, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, TextField, Ui, danger_button, hidden_field, notice, page_titled,
    secondary_button, text_field,
};
use crate::web::{Context, Posted, now};

/// What a refused notice says to the site that sent it: nothing it could
/// learn from.
fn plain(status: StatusCode) -> Response {
    status.into_response()
}

/// `POST /notice/{secret}`: a donation site tells us about a gift.
pub async fn receive(
    Path(secret): Path<String>,
    context: Context,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    if secret.len() != 64 || !secret.bytes().all(|b| b.is_ascii_hexdigit()) {
        return plain(StatusCode::NOT_FOUND);
    }
    let Ok(body) = axum::body::to_bytes(body, notices::MAX_BODY + 1).await else {
        return plain(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let Some(json) = notices::read_body(&body) else {
        return plain(StatusCode::BAD_REQUEST);
    };
    let presented = headers
        .get("x-notice-token")
        .and_then(|value| value.to_str().ok())
        .or_else(|| notices::token_in(&json))
        .unwrap_or_default()
        .to_string();
    let looked = {
        let secret = secret.clone();
        context
            .state
            .db
            .read(move |db| notices::find(db, &secret, &presented))
            .await
    };
    let (found, same) = match looked {
        Err(_) => return plain(StatusCode::SERVICE_UNAVAILABLE),
        Ok(None) => return plain(StatusCode::NOT_FOUND),
        Ok(Some(found)) => found,
    };
    if !same {
        return plain(StatusCode::UNAUTHORIZED);
    }
    if !notices::allow(found.collection_id, now()) {
        return plain(StatusCode::TOO_MANY_REQUESTS);
    }
    let Some(made_by) = found.made_by else {
        return plain(StatusCode::NOT_FOUND);
    };
    let collections = context.state.collections();
    let collection = match collections
        .get(CollectionId::new(found.collection_id))
        .await
    {
        Ok(Some(collection)) => collection,
        Ok(None) => return plain(StatusCode::NOT_FOUND),
        Err(_) => return plain(StatusCode::SERVICE_UNAVAILABLE),
    };
    let who = Changer {
        account: AccountId::new(made_by),
        from: context.from,
        via: Some(notices::LOG_LABEL),
    };
    match collections
        .add_row(
            who,
            &collection,
            notices::values(&found, &json),
            false,
            now(),
        )
        .await
    {
        Err(_) => plain(StatusCode::SERVICE_UNAVAILABLE),
        Ok(Err(_)) => plain(StatusCode::UNPROCESSABLE_ENTITY),
        Ok(Ok(_)) => plain(StatusCode::OK),
    }
}

/// The settings page's part: on or off, and the form.
pub fn section(ui: &Ui, id: &str, on: Option<&str>) -> Markup {
    html! {
        p { (ui.t(Text::NoticeIntro)) }
        p.hint { (ui.t(Text::NoticeKept)) }
        @if on.is_some() {
            p { strong { (ui.t(Text::NoticeIsOn)) } }
        } @else {
            p { (ui.t(Text::NoticeIsOff)) }
        }
        form method="post" action=(ADMIN_COLLECTION_NOTICE) {
            (hidden_field("id", id))
            (hidden_field("do", "on"))
            div.field {
                label for="notice-mapping" { (ui.t(Text::NoticeMappingLabel)) }
                p.hint id="notice-mapping-hint" { (ui.t(Text::NoticeMappingHint)) }
                textarea id="notice-mapping" name="mapping" rows="4" maxlength="1000" aria-describedby="notice-mapping-hint" { (on.unwrap_or_default()) }
            }
            (text_field(ui, &TextField { name: "token", label: Text::NoticeTokenLabel, hint: Some(Text::NoticeTokenHint), value: "", problem: None, autocomplete: "off", input: InputKind::Code }))
            (secondary_button(ui, if on.is_some() { Text::NoticeNewButton } else { Text::NoticeOnButton }, None))
        }
        @if on.is_some() {
            form method="post" action=(ADMIN_COLLECTION_NOTICE) {
                (hidden_field("id", id))
                (hidden_field("do", "off"))
                (danger_button(ui, Text::NoticeOffButton))
            }
        }
    }
}

/// `POST /admin/collection/notice`: turn it on (shown once) or off. Asks for
/// the password lately typed, like the table's other settings (a new link
/// lets a site write to the table), and writes a line in the activity log.
pub async fn save(who: AdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").trim().parse::<i64>().unwrap_or(0);
    let back = [ADMIN_COLLECTION, "?id=", &id.to_string()].concat();
    let action = answer(&answers, "do").to_string();
    let mapping = answer(&answers, "mapping").to_string();
    let token = answer(&answers, "token").to_string();
    let made_by = who.account_id().get();
    let at = now();
    let (who, from) = (who.clone(), context.from);
    let done = context
        .state
        .db
        .call(move |db| {
            // The table's name is what the log line is about; no table, no
            // line, and nothing to turn on or off.
            let name = notices::table_name(db, id)?;
            let log = |db: &rusqlite::Connection, before: &str, after: &str| {
                crate::auth::record_admin_change(
                    db,
                    at,
                    &who,
                    crate::auth::Event::CollectionChanged,
                    name.as_deref().unwrap_or_default(),
                    Some((before, after)),
                    from,
                )
            };
            if action == "off" {
                let was_on = notices::mapping_of(db, id)?.is_some();
                notices::remove(db, id)?;
                if was_on {
                    log(db, notices::LOG_ON, notices::LOG_OFF)?;
                }
                return Ok(Ok(None));
            }
            let made = notices::make(db, id, &mapping, &token, made_by, at)?;
            if made.is_ok() {
                log(db, notices::LOG_BEFORE_NEW, notices::LOG_NEW)?;
            }
            Ok(made.map(Some))
        })
        .await;
    let ui = Ui::current();
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Ok(None)) => redirect(&[back.as_str(), "&notice=saved"].concat()),
        Ok(Err(refused)) => {
            let text = match refused {
                Refused::TokenMissing => Text::NoticeTokenMissing,
                Refused::MappingBad => Text::NoticeMappingBad,
                Refused::NoSuchTable | Refused::NoRandom => Text::NoticeTryLater,
            };
            let main = html! {
                h1 { (ui.t(Text::NoticeHeading)) }
                (notice(&ui, NoticeKind::Important, text))
                p { a href=(back) { (ui.t(Text::NoticeBack)) } }
            };
            page_titled(&ui, &ui.t(Text::NoticeHeading), true, main)
        }
        Ok(Ok(Some(secret))) => {
            let address = [
                context.scheme.as_str(),
                "://",
                context.host.as_deref().unwrap_or_default(),
                NOTICE_PREFIX,
                &secret,
            ]
            .concat();
            let main = html! {
                h1 { (ui.t(Text::NoticeHeading)) }
                (notice(&ui, NoticeKind::Done, Text::NoticeOnNow))
                p { (ui.t(Text::NoticeShownOnce)) }
                p { code.wrap-anywhere { (address) } }
                p { a href=(back) { (ui.t(Text::NoticeBack)) } }
            };
            page_titled(&ui, &ui.t(Text::NoticeHeading), false, main)
        }
    }
}
