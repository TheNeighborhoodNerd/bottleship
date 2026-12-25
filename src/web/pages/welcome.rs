//! The welcome guide a new member sees after joining with an invite: one
//! step to a page, with a progress line, Back and Next. A plain page per
//! step (`?step=2`), so it works without a script, on a phone and by keyboard.

use axum::response::Response;
use maud::html;

use crate::auth::UserSession;
use crate::web::Context;
use crate::web::pages::common::{HOME, WELCOME, server_error};
use crate::web::text::Text;
use crate::web::ui::{Ui, page};
use crate::welcome;

fn address(step: usize) -> String {
    if step <= 1 {
        WELCOME.to_string()
    } else {
        welcome::with_query(WELCOME, &welcome::step_query(step))
    }
}

pub async fn show(who: UserSession, context: Context) -> Response {
    // Only this member's own steps: for everyone, and for the apps their
    // invite gave them. The numbers count the same list.
    let account = who.account_id().get();
    let (site_name, username) = {
        let ui = Ui::current();
        (ui.site_name.to_string(), ui.shell.username.to_string())
    };
    let steps = match context
        .state
        .db
        .read(move |db| {
            let steps = welcome::for_member(db, account)?;
            welcome::fill_steps(db, steps, &site_name, Some(&username))
        })
        .await
    {
        Ok(steps) => steps,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    // Finishing or skipping the guide goes to the start page (else Home).
    let onward = match &context.session {
        Some(session) => crate::web::pages::start_page::landing(&context, session).await,
        None => HOME.to_string(),
    };
    let ui = Ui::current();
    let total = steps.len();
    let step = context
        .query
        .get("step")
        .and_then(|text| text.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, total.max(1));
    let main = html! {
        @if let Some(current) = steps.get(step - 1) {
            article.welcome {
                p.welcome-progress {
                    (ui.t(Text::WelcomeStepOf { step, total }))
                    (' ')
                    progress max=(total) value=(step) aria-hidden="true" {}
                }
                h1 { (current.title) }
                div.welcome-body { (crate::whats_new::render(&current.body)) }
                @if let Some((label, url)) = &current.button {
                    p { a.button href=(url) rel="noopener" data-step-action[current.must_click] { (label) } }
                }
                nav.welcome-nav aria-label=(ui.t(Text::WelcomeTitle)) {
                    @if step > 1 {
                        a.button.button-secondary rel="prev" href=(address(step - 1)) { (ui.t(Text::WelcomeBack)) }
                        (' ')
                    }
                    @if step < total {
                        a.button rel="next" href=(address(step + 1))
                            data-must-click[current.must_click && current.button.is_some()] { (ui.t(Text::WelcomeNext)) }
                    } @else {
                        a.button href=(onward)
                            data-must-click[current.must_click && current.button.is_some()] { (ui.t(Text::WelcomeFinish)) }
                    }
                }
                @if step < total {
                    p { a href=(onward) { (ui.t(Text::WelcomeSkip)) } }
                }
            }
        } @else {
            h1 { (ui.t(Text::WelcomeTitle)) }
            p { (ui.t(Text::WelcomeNone)) }
            p { a.button href=(onward) { (ui.t(Text::WelcomeFinish)) } }
        }
        script src=(crate::web::assets::STEPS_SCRIPT_PATH) defer {}
    };
    page(&ui, Text::WelcomeTitle, false, main)
}
