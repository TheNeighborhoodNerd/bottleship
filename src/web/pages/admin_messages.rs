//! Settings → Messages (step 33, `s21`): what people sent with the contact
//! forms on pages. Likely spam is listed apart, never lost.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::contact::{Messages, Stored};
use crate::web::pages::common::{
    ADMIN_MESSAGES, ADMIN_MESSAGES_CHANGE, ADMIN_MESSAGES_DELETE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, secondary_button};
use crate::web::{Context, Posted, now};

/// `GET /admin/messages`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    if let Some(refused) = super::admin_features::off(&context, |on| on.contact).await {
        return refused;
    }
    let all = match Messages::new(context.state.db.clone()).list().await {
        Err(error) => return server_error(error),
        Ok(all) => all,
    };
    let ui = Ui::current();
    let (spam, messages): (Vec<&Stored>, Vec<&Stored>) = all.iter().partition(|m| m.spam);
    let message = match context.query.get("notice") {
        Some("deleted") => Some(Text::MessageDeleted),
        Some("changed") => Some(Text::MessageChanged),
        _ => None,
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::MessagesTitle), crate::web::ui::PageHead::lead(ui.t(Text::MessagesIntro)).more(ui.t(Text::MessagesIntroMore))))
        @if let Some(message) = message {
            (notice(&ui, NoticeKind::Done, message))
        }
        @if messages.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::MessagesNone, Text::MessagesNoneHow, Some(crate::web::pages::common::ADMIN_PAGES)))
        }
        ul.messages {
            @for item in &messages { (one(&ui, item)) }
        }
        @if !spam.is_empty() {
            h2 { (ui.t(Text::MessagesSpamHeading)) }
            p { (ui.t(Text::MessagesSpamIntro)) }
            form method="post" action=(ADMIN_MESSAGES_DELETE) {
                (hidden_field("do", "delete-spam"))
                (secondary_button(&ui, Text::MessagesDeleteSpamButton, None))
            }
            ul.messages {
                @for item in &spam { (one(&ui, item)) }
            }
        }
    };
    page(&ui, Text::MessagesTitle, false, main)
}

fn one(ui: &Ui, item: &Stored) -> Markup {
    let when = crate::web::clock::Moment::in_zone(item.received_at, &ui.time_zone);
    // Only a plain address becomes a link: nothing after `?` can ride along.
    let reply = crate::contact::reply_address_ok(&item.reply_to)
        .then(|| ["mailto:", item.reply_to.as_str()].concat());
    let button = |action: &'static str, text: Text| {
        let to = if action == "delete" {
            ADMIN_MESSAGES_DELETE
        } else {
            ADMIN_MESSAGES_CHANGE
        };
        html! {
            form method="post" action=(to) {
                (hidden_field("do", action))
                (hidden_field("id", &item.id.to_string()))
                (secondary_button(ui, text, Some((Text::ForName, &item.page_title))))
            }
        }
    };
    html! {
        li.message.message-new[!item.read && !item.spam] {
            p.message-about {
                @if !item.read && !item.spam {
                    strong { (ui.t(Text::MessageNewBadge)) } (' ')
                }
                (ui.t(Text::MessageFromPage)) (' ') strong { (item.page_title) }
                (' ') ("·") (' ') time datetime=(when.machine) { (when.shown) }
            }
            p.message-who {
                @if item.name.is_empty() { (ui.t(Text::MessageNoName)) } @else { (item.name) }
                @if let Some(reply) = &reply {
                    (' ') ("·") (' ') a href=(reply) { (item.reply_to) }
                }
            }
            p.message-body { (item.body) }
            div.message-actions {
                @if !item.read && !item.spam { (button("read", Text::MessageMarkRead)) }
                @if item.spam {
                    (button("not-spam", Text::MessageNotSpam))
                } @else {
                    (button("spam", Text::MessageIsSpam))
                }
                (button("delete", Text::MessageDelete))
            }
        }
    }
}

/// `POST /admin/messages/change`: read, spam or not (any admin).
pub async fn change(_who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.contact).await {
        return refused;
    }
    let id: Option<i64> = answer(&answers, "id").parse().ok();
    let messages = Messages::new(context.state.db.clone());
    let done = match (answer(&answers, "do"), id) {
        ("read", Some(id)) => messages.mark_read(id).await.map(|_| "changed"),
        ("spam", Some(id)) => messages.set_spam(id, true).await.map(|_| "changed"),
        ("not-spam", Some(id)) => messages.set_spam(id, false).await.map(|_| "changed"),
        _ => return redirect(ADMIN_MESSAGES),
    };
    match done {
        Err(error) => server_error(error),
        Ok(said) => redirect(&[ADMIN_MESSAGES, "?notice=", said].concat()),
    }
}

/// `POST /admin/messages/delete`: one message, or all spam (two-step,
/// logged).
pub async fn delete(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if let Some(refused) = super::admin_features::off(&context, |on| on.contact).await {
        return refused;
    }
    let id: Option<i64> = answer(&answers, "id").parse().ok();
    let done = match (answer(&answers, "do"), id) {
        (which @ ("delete" | "delete-spam"), _) => {
            let one = if which == "delete" { id } else { None };
            if which == "delete" && one.is_none() {
                return redirect(ADMIN_MESSAGES);
            }
            let admin = who.as_admin();
            let from = context.from;
            let at = now();
            context
                .state
                .db
                .call(move |db| {
                    let transaction = db.transaction()?;
                    let title = match one {
                        Some(id) => Messages::title_of(&transaction, id)?,
                        None => None,
                    };
                    let deleted = Messages::delete(&transaction, one)?;
                    if deleted > 0 {
                        let what = crate::contact::deleted_words(title.as_deref(), deleted);
                        record_admin_change(
                            &transaction,
                            at,
                            &admin,
                            Event::SettingChanged,
                            crate::contact::LOG_SUBJECT,
                            Some(("", what.as_str())),
                            from,
                        )?;
                    }
                    transaction.commit()?;
                    Ok(())
                })
                .await
                .map_err(crate::auth::AuthError::Db)
                .map(|()| "deleted")
        }
        _ => return redirect(ADMIN_MESSAGES),
    };
    match done {
        Err(error) => server_error(error),
        Ok(said) => redirect(&[ADMIN_MESSAGES, "?notice=", said].concat()),
    }
}
