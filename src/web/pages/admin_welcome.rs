//! Users → Invites → Welcome guide: an admin writes the steps new members
//! see after joining (from Wizarr's wizard). Plain forms, no script.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, record_admin_change};
use crate::web::pages::common::{ADMIN_WELCOME, WELCOME, answer, redirect, server_error};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, PageHead, Ui, hidden_field, notice, page, page_head, secondary_button,
    submit_button,
};
use crate::web::{Context, Posted};
use crate::welcome::{self, MAX_BODY, MAX_LABEL, MAX_TITLE, MAX_URL, Step};
use crate::welcome_rules;

fn problem_text(code: &str) -> Option<Text> {
    match code {
        "title" => Some(Text::WelcomeProblemTitle),
        "body" => Some(Text::WelcomeProblemBody),
        "button" => Some(Text::WelcomeProblemButton),
        "too_many" => Some(Text::WelcomeProblemTooMany),
        "app" => Some(Text::WelcomeProblemApp),
        "about" => Some(Text::JoinRulesProblemAbout),
        "rules" => Some(Text::JoinRulesProblemRules),
        _ => None,
    }
}

/// The boxes of one step, or of a new one.
fn fields(ui: &Ui, key: &str, step: Option<&Step>, apps: &[(i64, String)]) -> Markup {
    let (title, body, label, url) = step.map_or(("", "", "", ""), |step| {
        let (label, url) = step
            .button
            .as_ref()
            .map_or(("", ""), |(label, url)| (label.as_str(), url.as_str()));
        (step.title.as_str(), step.body.as_str(), label, url)
    });
    let id = |name: &str| format!("{name}-{key}");
    let chosen = step.and_then(|step| step.connection_id);
    html! {
        p {
            label for=(id("for")) { (ui.t(Text::WelcomeStepFor)) }
            (' ')
            select id=(id("for")) name="for" {
                option value="everyone" selected[chosen.is_none()] { (ui.t(Text::WelcomeStepForEveryone)) }
                @for (app, name) in apps {
                    option value=(app) selected[chosen == Some(*app)] { (name) }
                }
            }
        }
        p {
            label for=(id("title")) { (ui.t(Text::WelcomeTitleLabel)) }
            (' ')
            input id=(id("title")) name="title" value=(title) maxlength=(MAX_TITLE) required;
        }
        p {
            label for=(id("body")) { (ui.t(Text::WelcomeBodyLabel)) }
            br;
            textarea.welcome-text id=(id("body")) name="body" rows="6" cols="60" maxlength=(MAX_BODY) required { (body) }
        }
        p {
            label for=(id("label")) { (ui.t(Text::WelcomeButtonLabelLabel)) }
            (' ')
            input id=(id("label")) name="label" value=(label) maxlength=(MAX_LABEL);
        }
        p {
            label for=(id("url")) { (ui.t(Text::WelcomeButtonUrlLabel)) }
            (' ')
            input id=(id("url")) name="url" value=(url) maxlength=(MAX_URL) autocomplete="off";
        }
    }
}

pub async fn show(_who: AdminSession, context: Context) -> Response {
    let steps = match context.state.db.read(welcome::list).await {
        Ok(steps) => steps,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let apps = match context.state.db.read(welcome::apps).await {
        Ok(apps) => apps,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let before = match context.state.db.read(welcome_rules::get).await {
        Ok(before) => before,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::WelcomeSavedNotice)),
        Some("added") => Some((NoticeKind::Done, Text::WelcomeAddedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::WelcomeDeletedNotice)),
        Some("rules_saved") => Some((NoticeKind::Done, Text::JoinRulesSavedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::WelcomeGoneNotice)),
        _ => context
            .query
            .get("problem")
            .and_then(problem_text)
            .map(|text| (NoticeKind::Important, text)),
    };
    let main = html! {
        (page_head(&ui, &ui.t(Text::WelcomeAdminTitle), PageHead::lead(ui.t(Text::WelcomeAdminIntro)).more(html! { (ui.t(Text::WelcomeAdminIntroMore)) })))
        @if let Some((kind, text)) = message { (notice(&ui, kind, text)) }
        section.join-before aria-labelledby="before-joining" {
            h2 #before-joining { (ui.t(Text::JoinBeforeHeading)) }
            form method="post" action=(ADMIN_WELCOME) {
                (hidden_field("do", "rules"))
                p {
                    label for="join-about-text" { (ui.t(Text::JoinAboutLabel)) }
                    br;
                    textarea.welcome-text id="join-about-text" name="about" rows="4" cols="60" maxlength=(welcome_rules::MAX_ABOUT) { (before.about) }
                }
                p {
                    label for="join-rules-text" { (ui.t(Text::JoinRulesLabel)) }
                    br;
                    textarea.welcome-text id="join-rules-text" name="rules" rows="6" cols="60" maxlength=(welcome_rules::MAX_RULES) aria-describedby="join-rules-hint" { (before.rules) }
                }
                p.hint #join-rules-hint { (ui.t(Text::JoinRulesHint)) }
                (submit_button(&ui, Text::JoinRulesSaveButton))
            }
        }
        @if !steps.is_empty() {
            p { a href=(WELCOME) { (ui.t(Text::WelcomePreviewLink)) } }
        }
        @if steps.is_empty() { p { (ui.t(Text::WelcomeNoSteps)) } }
        ol.welcome-steps {
            @for step in &steps {
                li {
                    form method="post" action=(ADMIN_WELCOME) {
                        (hidden_field("do", "save"))
                        (hidden_field("id", &step.id.to_string()))
                        (fields(&ui, &step.id.to_string(), Some(step), &apps))
                        (submit_button(&ui, Text::WelcomeSaveButton))
                    }
                    @for (action, text) in [("up", Text::WelcomeUpButton), ("down", Text::WelcomeDownButton), ("delete", Text::WelcomeDeleteButton)] {
                        form method="post" action=(ADMIN_WELCOME) class="inline" {
                            (hidden_field("do", action))
                            (hidden_field("id", &step.id.to_string()))
                            (secondary_button(&ui, text, Some((Text::WelcomeStepContext, &step.title))))
                        }
                    }
                }
            }
        }
        h2 { (ui.t(Text::WelcomeAddHeading)) }
        form method="post" action=(ADMIN_WELCOME) {
            (hidden_field("do", "add"))
            (fields(&ui, "new", None, &apps))
            (submit_button(&ui, Text::WelcomeAddButton))
        }
    };
    page(&ui, Text::WelcomeAdminTitle, false, main)
}

/// `POST /admin/welcome`: add, save, move or delete a step.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let (from, at) = (context.from, crate::web::now());
    let action = answer(&answers, "do").to_string();
    let id = answer(&answers, "id").parse::<i64>().unwrap_or(0);
    let (title, body, label, url) = (
        answer(&answers, "title").to_string(),
        answer(&answers, "body").to_string(),
        answer(&answers, "label").to_string(),
        answer(&answers, "url").to_string(),
    );
    // "everyone" (or nothing) is for all; a number is an app; anything else
    // is refused rather than guessed.
    let shown_to = match answer(&answers, "for") {
        "" | "everyone" => Ok(None),
        other => other.parse::<i64>().map(Some),
    };
    let (about, rules) = (
        answer(&answers, "about").to_string(),
        answer(&answers, "rules").to_string(),
    );
    let done = context
        .state
        .db
        .call(move |db| {
            Ok(match action.as_str() {
                "rules" => {
                    let before = welcome_rules::get(db)?;
                    match welcome_rules::set(db, &about, &rules)? {
                        Ok(()) => {
                            // What every new member is shown: a line in the log when
                            // it changed, with no text in it.
                            if welcome_rules::get(db)? != before {
                                record_admin_change(
                                    db,
                                    at,
                                    &who,
                                    Event::JoinRulesChanged,
                                    welcome_rules::LOG_SUBJECT,
                                    None,
                                    from,
                                )?;
                            }
                            "notice=rules_saved".to_string()
                        }
                        Err(problem) => format!("problem={}", problem.code()),
                    }
                }
                "add" | "save" if shown_to.is_err() => "problem=app".to_string(),
                "add" => match welcome::add(
                    db,
                    &title,
                    &body,
                    &label,
                    &url,
                    shown_to.clone().unwrap_or(None),
                )? {
                    Ok(_) => "notice=added".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "save" => match welcome::change(
                    db,
                    id,
                    &title,
                    &body,
                    &label,
                    &url,
                    shown_to.clone().unwrap_or(None),
                )? {
                    Ok(true) => "notice=saved".to_string(),
                    Ok(false) => "notice=gone".to_string(),
                    Err(problem) => format!("problem={}", problem.code()),
                },
                "up" | "down" => {
                    welcome::shift(db, id, action == "up")?;
                    String::new()
                }
                "delete" => {
                    if welcome::remove(db, id)? {
                        "notice=deleted".to_string()
                    } else {
                        "notice=gone".to_string()
                    }
                }
                _ => String::new(),
            })
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(query) if query.is_empty() => redirect(ADMIN_WELCOME),
        Ok(query) => redirect(&welcome::with_query(ADMIN_WELCOME, &query)),
    }
}
