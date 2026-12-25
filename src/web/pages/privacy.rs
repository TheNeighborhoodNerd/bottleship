//! The privacy notice (job 8): `/privacy`, for anyone, built from what is
//! switched on (see `privacy`), with an OK for people who are signed in and
//! the admin's own part for admins.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, Session, record_admin_change};
use crate::privacy::places;
use crate::privacy::{self, Facts, Feature, Share, words};
use crate::web::pages::common::{
    ACCOUNT, PRIVACY, PRIVACY_ADMIN, PRIVACY_APP, PRIVACY_CHOICE, PRIVACY_OK, answer, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    NoticeKind, Ui, hidden_field, notice, page_titled, secondary_button, submit_button,
};
use crate::web::{Context, Posted, now};

fn feature_box(feature: Feature, facts: &Facts) -> Markup {
    let sheet = words::sheet(feature);
    let how_long = words::how_long(feature, facts);
    html! {
        section.privacy-item {
            @if feature.admins_only() { p.hint { (words::ADMINS_ONLY) } }
            dl {
                div { dt { (words::WHAT) } dd { (sheet.what) } }
                div { dt { (words::WHY) } dd { (sheet.why) } }
                div { dt { (words::HOW_LONG) } dd { (how_long) } }
                div { dt { (words::WHO) } dd { (sheet.who) } }
            }
        }
    }
}

/// The question for one optional feature.
fn ask(_feature: Feature) -> Text {
    // Visits is the only thing members are asked about today.
    Text::PrivacyAskVisits
}

/// What the member said, in words.
fn now_said(answer: Option<bool>) -> Text {
    match answer {
        Some(true) => Text::PrivacyChoiceNowYes,
        Some(false) => Text::PrivacyChoiceNowNo,
        None => Text::PrivacyChoiceNotYet,
    }
}

/// The Yes / No thanks form for each optional thing that is on. The two
/// buttons are the same size and weight, nothing is chosen in advance, and it
/// works without a script. `back` is where to go afterwards: `/privacy` or
/// `/account`.
pub fn choices_form(ui: &Ui, choices: &[(Feature, Option<bool>)], back: &str) -> Markup {
    html! {
        @for (feature, answer) in choices {
            form.privacy-choices method="post" action=(PRIVACY_CHOICE) {
                (hidden_field("feature", feature.key()))
                (hidden_field("back", back))
                p id=(format!("ask-{}", feature.key())) { (ui.t(ask(*feature))) }
                p.hint { (ui.t(now_said(*answer))) }
                div.privacy-choice-buttons role="group" aria-labelledby=(format!("ask-{}", feature.key())) {
                    button.button.button-secondary.privacy-choice type="submit" name="yes" value="1" { (ui.t(Text::PrivacyChoiceYes)) }
                    button.button.button-secondary.privacy-choice type="submit" name="yes" value="0" { (ui.t(Text::PrivacyChoiceNoThanks)) }
                }
            }
        }
    }
}

/// One other app's sheet: what it records, why, for how long, whether
/// members have an account in it, and the admin's line if they marked it. An
/// admin also gets the "Members don't use this" form beside it.
fn app_box(ui: &Ui, app: &crate::privacy::apps::AppOnServer, admin: bool) -> Markup {
    let Some(sheet) = &app.sheet else {
        return html! {};
    };
    html! {
        section.privacy-item.privacy-app {
            h3 { (app.name) }
            dl {
                div { dt { (words::WHAT) } dd { ul { @for record in &sheet.records { li { (record) } } } } }
                div { dt { (words::WHY) } dd { (sheet.why) } }
                div { dt { (words::HOW_LONG) } dd {
                    @if let Some(days) = app.limit_days { (ui.t(Text::PrivacyKeptDays { days })) } @else { (sheet.how_long) }
                } }
            }
            p { (ui.t(if sheet.member_accounts { Text::PrivacyHasAccount } else { Text::PrivacyNoAccount })) }
            @if let Some(reason) = &app.marked {
                p { (ui.t(Text::PrivacyAdminSaysUnused).replacen("{app}", &app.name, 1).replacen("{reason}", reason, 1)) }
            }
            @if admin {
                @if app.marked.is_some() {
                    form method="post" action=(PRIVACY_APP) {
                        (hidden_field("app", &app.key))
                        (hidden_field("do", "unmark"))
                        (secondary_button(ui, Text::PrivacyMarkUndo, None))
                    }
                } @else {
                    form method="post" action=(PRIVACY_APP) {
                        (hidden_field("app", &app.key))
                        (hidden_field("do", "mark"))
                        div.field {
                            label for=(format!("mark-{}", app.key)) { (ui.t(Text::PrivacyMarkReason)) }
                            input type="text" id=(format!("mark-{}", app.key)) name="reason" maxlength="200" required;
                        }
                        (secondary_button(ui, Text::PrivacyMarkUnused, None))
                    }
                }
            }
        }
    }
}

/// The notice itself, for a viewer who is an admin or not.
pub fn notice_body(ui: &Ui, facts: &Facts, admin: bool) -> Markup {
    html! {
        p { (words::INTRO) }
        h2 { (words::KEEP_HEADING) }
        @for feature in Feature::ALL {
            @if facts.keeps(feature) && (admin || !feature.admins_only()) { (feature_box(feature, facts)) }
        }
        @if facts.stream_places { p { (ui.t(Text::PrivacyStreamPlaces)) } }
        @if !facts.apps.is_empty() || facts.unknown_apps {
            h2 { (ui.t(Text::PrivacyOtherAppsHeading)) }
            @for app in &facts.apps { (app_box(ui, app, admin)) }
            @if facts.unknown_apps { p { (ui.t(Text::PrivacyUnknownApps)) } }
        }
        h2 { (words::SHARE_HEADING) }
        @if facts.shares_anything() {
            ul { @for share in Share::ALL { @if facts.shares(share) { li { (words::share(share)) } } } }
        } @else {
            p { (words::SHARE_NOTHING) }
        }
        @if facts.sell_nothing {
            h2 { (words::SELL_HEADING) }
            p { strong { (words::SELL_NOTHING) } (' ') (words::SELL_NOTE) }
        }
        @if !facts.extra.is_empty() {
            h2 { (words::ADDED_HEADING) }
            @for paragraph in facts.extra.split('\n').filter(|line| !line.trim().is_empty()) { p { (paragraph) } }
        }
    }
}

/// `GET /privacy`.
pub async fn show(context: Context) -> Response {
    let ui = Ui::current();
    let session = context.session.clone();
    let who = match &session {
        Some(Session::Admin(admin)) => Some((admin.account_id().get(), true)),
        Some(other) => Some((other.account_id().get(), false)),
        None => None,
    };
    let loaded = context
        .state
        .db
        .read(move |db| {
            let facts = match who {
                Some((account, admin)) => privacy::facts_for(db, account, admin)?,
                // A visitor has no account in any app, so sees none of them.
                None => Facts {
                    apps: Vec::new(),
                    ..privacy::facts(db)?
                },
            };
            let needs = match who {
                Some((account, admin)) => Some(privacy::needs_ok(db, account, admin)?),
                None => None,
            };
            let choices = match who {
                Some((account, _)) => privacy::choices(db, account)?,
                None => Vec::new(),
            };
            Ok((facts, needs, choices))
        })
        .await;
    let (facts, needs, choices) = match loaded {
        Ok(found) => found,
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let admin = matches!(session, Some(Session::Admin(_)));
    let said = context.query.get("said");
    let main = html! {
        h1 { (words::HEADING) }
        @if said == Some("ok") { (notice(&ui, NoticeKind::Done, Text::PrivacyThanks)) }
        @if said == Some("saved") { (notice(&ui, NoticeKind::Done, Text::PrivacySaved)) }
        @if said == Some("refused_mark") { (notice(&ui, NoticeKind::Important, Text::PrivacyMarkRefusedReason)) }
        @if said == Some("refused_full") { (notice(&ui, NoticeKind::Important, Text::PlacesRefusedFull)) }
        @if said == Some("refused_place") { (notice(&ui, NoticeKind::Important, Text::PlacesRefusedPlace)) }
        @if said == Some("choice") { (notice(&ui, NoticeKind::Done, Text::PrivacyChoiceSaved)) }
        (notice_body(&ui, &facts, admin))
        @if !choices.is_empty() {
            h2 { (ui.t(Text::PrivacyChoicesHeading)) }
            (choices_form(&ui, &choices, PRIVACY))
        }
        @if let Some(needs) = needs {
            h2 { (words::ACK_HEADING) }
            @if needs {
                p { (words::ACK_NEEDED) }
                form method="post" action=(PRIVACY_OK) { (submit_button(&ui, Text::PrivacyOk)) }
            } @else {
                p { (words::ACK_DONE) }
            }
        }
        @if admin {
            h2 { (words::ADMIN_HEADING) }
            form method="post" action=(PRIVACY_ADMIN) {
                div.field {
                    label for="privacy-extra" { (words::EXTRA_LABEL) }
                    p.hint id="privacy-extra-hint" { (words::EXTRA_HINT) }
                    textarea id="privacy-extra" name="extra" rows="4" maxlength="1000" aria-describedby="privacy-extra-hint" { (facts.extra) }
                }
                div.choice {
                    input type="checkbox" id="privacy-sell" name="sell" value="1" checked[facts.sell_nothing];
                    label for="privacy-sell" { (words::SELL_LABEL) }
                }
                p.hint { (words::SELL_HINT) }
                div.field {
                    label for="privacy-full-days" { (ui.t(Text::PrivacyFullDaysLabel)) }
                    input type="number" id="privacy-full-days" name="full_days" min="1" max="30" value=(facts.member_full_days) aria-describedby="privacy-limits-hint";
                    (' ') (ui.t(Text::PrivacyDaysUnit))
                }
                div.field {
                    label for="privacy-place-days" { (ui.t(Text::PrivacyPlaceDaysLabel)) }
                    input type="number" id="privacy-place-days" name="place_days" min="1" max="365" value=(facts.member_place_days) aria-describedby="privacy-limits-hint";
                    (' ') (ui.t(Text::PrivacyDaysUnit))
                }
                p.hint id="privacy-limits-hint" { (ui.t(Text::PrivacyLimitsHint)) }
                (secondary_button(&ui, Text::PrivacySave, None))
            }
        }
    };
    page_titled(&ui, words::HEADING, false, main)
}

/// `POST /privacy/ok`: this person read it and says OK.
pub async fn ok(who: crate::auth::UserSession, posted: Posted) -> Response {
    let context = posted.context;
    let admin = matches!(context.session, Some(Session::Admin(_)));
    let account = who.account_id().get();
    let at = now();
    match context
        .state
        .db
        .call(move |db| privacy::acknowledge(db, account, admin, at))
        .await
    {
        Ok(()) => redirect(&[PRIVACY, "?said=ok"].concat()),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// `POST /admin/privacy`: the admin's own text and the sell line.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let sell = answer(&answers, "sell") == "1";
    let extra = answer(&answers, "extra").to_string();
    // The two limits: left alone when the form has none.
    let days = |name: &str| answer(&answers, name).trim().parse::<i64>().ok();
    let asked = (days("full_days"), days("place_days"));
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let before = privacy::admin_part(&db)?;
            privacy::save_admin_part(&db, sell, &extra)?;
            // What every visitor reads on the privacy page: a line in the log
            // when it changed, with no text in it.
            if privacy::admin_part(&db)? != before {
                record_admin_change(
                    &db,
                    at,
                    &who,
                    Event::PrivacyTextsChanged,
                    privacy::LOG_SUBJECT,
                    None,
                    from,
                )?;
            }
            let (full, place) = places::limits(&db)?;
            let (new_full, new_place) = (asked.0.unwrap_or(full), asked.1.unwrap_or(place));
            let mut said = "saved";
            if (new_full, new_place) != (full, place) {
                match places::set_limits(&db, new_full, new_place)? {
                    Err(places::Refused::FullTooLong) => said = "refused_full",
                    Err(_) => said = "refused_place",
                    Ok(()) => record_admin_change(
                        &db,
                        at,
                        &who,
                        Event::SettingChanged,
                        privacy::places::LOG_SUBJECT,
                        Some((
                            &privacy::places::limits_words(full, place),
                            &privacy::places::limits_words(new_full, new_place),
                        )),
                        from,
                    )?,
                }
            }
            db.commit()?;
            Ok(said)
        })
        .await;
    match done {
        Ok(said) => redirect(&[PRIVACY, "?said=", said].concat()),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// `POST /privacy/choice`: a member's Yes or No thanks.
pub async fn choice(who: crate::auth::UserSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let back = match answer(&answers, "back") {
        ACCOUNT => ACCOUNT,
        _ => PRIVACY,
    };
    let Some(feature) = Feature::from_key(answer(&answers, "feature")).filter(|f| f.asks_members())
    else {
        return redirect(back);
    };
    let yes = match answer(&answers, "yes") {
        "1" => true,
        "0" => false,
        _ => return redirect(back),
    };
    let admin = matches!(context.session, Some(Session::Admin(_)));
    let account = who.account_id().get();
    let at = now();
    let saved = context
        .state
        .db
        .call(move |db| {
            let shown = privacy::items(&privacy::facts_for(db, account, admin)?, admin);
            privacy::choose(
                db,
                account,
                feature,
                yes,
                &privacy::notice_version(&shown),
                at,
            )
        })
        .await;
    match saved {
        Ok(()) => {
            if feature == Feature::Visits {
                context.state.visits.set_counted(account, yes);
            }
            let to = if back == ACCOUNT {
                [ACCOUNT, "?notice=choice_saved"].concat()
            } else {
                [PRIVACY, "?said=choice"].concat()
            };
            redirect(&to)
        }
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// `POST /admin/privacy/app`: "Members don't use this", or undo it. The
/// app's sentences stay on the notice either way.
pub async fn mark(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let key = answer(&answers, "app").to_string();
    let reason = answer(&answers, "reason").to_string();
    let undo = answer(&answers, "do") == "unmark";
    let (by, at) = (who.account_id().get(), now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let said = if undo {
                privacy::apps::unmark(&db, &key, by, at)?;
                "saved"
            } else {
                match privacy::apps::mark_unused(&db, &key, &reason, by, at)? {
                    Ok(()) => "saved",
                    Err(_) => "refused_mark",
                }
            };
            db.commit()?;
            Ok(said)
        })
        .await;
    match done {
        Ok(said) => redirect(&[PRIVACY, "?said=", said].concat()),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}
