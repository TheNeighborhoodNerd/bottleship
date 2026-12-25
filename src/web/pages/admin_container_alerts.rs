//! Settings → Container settings → Alert rules (C6, from the Dozzle study): rules on containers'
//! log lines, processor and memory use, and things that happen to them. Forms, never an
//! expression; each rule reads back as a sentence, with how often it fired. Two-step admins,
//! as the machine pages; changes are logged, the Admin is told when a Co-Admin deletes or
//! pauses one of theirs, and connected machines get the new rules at once.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{Event, TwoStepAdminSession, record_admin_change};
use crate::machines::Machine;
use crate::machines::alert_rules::{self, PER_HOUR, Saved};
use crate::machines::alert_rules_form::{self as form, describe};
use crate::web::clock::Moment;
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_CONTAINERS, answer, redirect, server_error,
};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, now};

mod forms;

pub use crate::web::pages::common::{
    ADMIN_CONTAINER_ALERTS as PAGE, ADMIN_CONTAINER_ALERTS_SAVE as SAVE,
};

#[path = "../container_alerts_words.rs"]
mod words;
use words::{notice, watching_words};

fn rule_row(
    ui: &Ui,
    saved: &Saved,
    machines: &[Machine],
    machine_name: &dyn Fn(&str) -> String,
    tried: Option<&Tried>,
) -> Markup {
    let id = saved.id.to_string();
    let name = saved.rule.name();
    html! {
        tr id=(format!("rule-{id}")) class=[(!saved.enabled).then_some("rule-paused")] {
            th scope="row" data-label=(words::COL_RULE) {
                span.rule-name { (name) }
                @if !saved.enabled { (words::SPACE) span.tag { (words::PAUSED_TAG) } }
                span.rule-sentence { (describe(&saved.rule, machine_name)) }
            }
            td data-label=(words::COL_WATCHING) {
                (watching_words(alert_rules::watching_now(&saved.rule, machines)))
                @if let alert_rules::Rule::Log(_) = &saved.rule {
                    @if tried.is_none() {
                        br;
                        a href=(words::preview_address(PAGE, saved.id)) { (words::TRY) span.visually-hidden { (words::SPACE) (name) } }
                    }
                }
            }
            td data-label=(words::COL_SENT) {
                @match &saved.last {
                    None => span.rule-quiet { (words::NEVER) },
                    Some((at, detail)) => {
                        @let when = Moment::in_zone(*at, &ui.time_zone);
                        span.rule-count { (saved.fired) }
                        (words::in_containers(saved.containers))
                        time datetime=(when.machine) { (when.shown) }
                        code.rule-last { (detail) }
                    }
                }
                @if let Some(until) = saved.held_until.filter(|until| *until > now()) {
                    @let when = Moment::in_zone(until, &ui.time_zone);
                    span.rule-held {
                        (words::held(PER_HOUR))
                        time datetime=(when.machine) { (when.shown) } "."
                    }
                }
            }
            td.rule-actions {
                form.row-form method="post" action=(SAVE) {
                    (hidden_field("do", if saved.enabled { "pause" } else { "resume" }))
                    (hidden_field("id", &id))
                    button.button.button-secondary type="submit" {
                        (if saved.enabled { words::PAUSE } else { words::RESUME })
                        span.visually-hidden { (words::SPACE) (name) }
                    }
                }
                form.row-form method="post" action=(SAVE) {
                    (hidden_field("do", "delete"))
                    (hidden_field("id", &id))
                    button.button.button-secondary type="submit" {
                        (words::DELETE) span.visually-hidden { (words::SPACE) (name) }
                    }
                }
            }
        }
        @if let Some(tried) = tried {
            tr.rule-tried {
                td colspan="4" {
                    div.notice role="status" id=(format!("tried-{id}")) {
                        p { strong { (name) (words::COLON) } (tried.said) }
                        @if !tried.samples.is_empty() {
                            ul { @for sample in &tried.samples { li { code { (sample) } } } }
                        }
                    }
                }
            }
        }
    }
}

fn render(
    ui: &Ui,
    rules: &[Saved],
    machines: &[Machine],
    show: &str,
    said: Option<(bool, String)>,
    problem: Option<&str>,
    tried: Option<&Tried>,
) -> Markup {
    let machine_name = |id: &str| {
        machines
            .iter()
            .find(|m| m.id == id)
            .map_or_else(|| words::REMOVED_MACHINE.to_owned(), |m| m.name.clone())
    };
    let names: Vec<(String, String)> = machines
        .iter()
        .map(|m| (m.id.clone(), m.name.clone()))
        .collect();
    let shown: Vec<&Saved> = rules
        .iter()
        .filter(|saved| match show {
            "on" => saved.enabled,
            "paused" => !saved.enabled,
            _ => true,
        })
        .collect();
    html! {
        (crate::web::ui::page_head(ui, words::TITLE, crate::web::ui::PageHead::lead(words::LEAD).more(words::HOW)))
        p { a href=(ADMIN_CONTAINERS) { (words::BACK) } (words::DOT) a href=(ADMIN_ALERTS_PAGE) { (words::NOTIFICATIONS) } }
        @if let Some(problem) = problem {
            div.notice.important role="alert" { p { (problem) } }
        }
        @if let Some((good, text)) = said {
            div.notice.(if good { "done" } else { "important" }) role="status" { p { (text) } }
        }
        @if !rules.is_empty() {
        nav.tabs aria-label=(words::SHOW) {
            ul {
                @for (key, label, count) in [
                    ("all", words::ALL, rules.len()),
                    ("on", words::ON, rules.iter().filter(|r| r.enabled).count()),
                    ("paused", words::PAUSED, rules.iter().filter(|r| !r.enabled).count()),
                ] {
                    li { a href=(words::show_address(PAGE, key)) aria-current=[(key == show).then_some("page")] { (label) (words::SPACE) span.tab-count { (count) } } }
                }
            }
        }
        }
        @if shown.is_empty() {
            p { (if rules.is_empty() { words::NONE } else { words::NONE_HERE }) }
            @if rules.is_empty() { (crate::web::ui::import_link(crate::imports::words::LINK_ALERTS, &[crate::web::pages::common::ADMIN_IMPORT, "?from=dozzle"].concat())) }
        } @else {
            div.table-wrap {
                table.stack.alert-rules {
                    thead { tr {
                        th scope="col" { (words::COL_RULE) }
                        th scope="col" { (words::COL_WATCHING) }
                        th scope="col" { (words::COL_SENT) }
                        th scope="col" { span.visually-hidden { (words::COL_ACTIONS) } }
                    } }
                    tbody {
                        @for saved in shown {
                            (rule_row(ui, saved, machines, &machine_name, tried.filter(|t| t.rule == saved.id)))
                        }
                    }
                }
            }
        }
        (forms::add_forms(&names, rules.is_empty()))
    }
}

async fn load(context: &Context) -> Result<(Vec<Saved>, Vec<Machine>), crate::db::DbError> {
    context
        .state
        .db
        .read(|db| {
            let rules = alert_rules::list(db)?;
            Ok((rules, crate::machines::list(db)?))
        })
        .await
}

/// `GET /admin/containers/alerts`.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let ui = Ui::current();
    let show = context.query.get("show").unwrap_or("all").to_owned();
    let said = context.query.get("notice").and_then(notice);
    let loaded = load(&context).await;
    let tried = match (
        &loaded,
        context
            .query
            .get("preview")
            .and_then(|id| id.parse::<i64>().ok()),
    ) {
        (Ok((rules, machines)), Some(id)) => match rules.iter().find(|saved| saved.id == id) {
            Some(saved) => Some(try_rule(&context, saved, machines).await),
            None => None,
        },
        _ => None,
    };
    match loaded {
        Ok((rules, machines)) => page_titled(
            &ui,
            words::TITLE,
            false,
            render(&ui, &rules, &machines, &show, said, None, tried.as_ref()),
        ),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

/// A log rule tried on the last two hours of the containers it watches now.
pub struct Tried {
    rule: i64,
    said: String,
    samples: Vec<String>,
}

async fn try_rule(context: &Context, saved: &Saved, machines: &[Machine]) -> Tried {
    use crate::machines::alert_rules::preview::{CONTAINERS, LINES, LOOK_BACK_S, Preview};
    let tried = |said: String, samples| Tried {
        rule: saved.id,
        said,
        samples,
    };
    let alert_rules::Rule::Log(rule) = &saved.rule else {
        return tried(words::TRY_ONLY_LOGS.to_owned(), vec![]);
    };
    let Some(watched) = alert_rules::watched(&saved.rule, machines) else {
        return tried(words::TRY_ON_MACHINE.to_owned(), vec![]);
    };
    let hub = crate::machines::Hub::new(context.state.db.clone());
    let since_ns = (now() - LOOK_BACK_S).saturating_mul(1_000_000_000);
    let mut preview = Preview::default();
    let mut read = 0;
    let mut refused = Vec::new();
    for (machine, machine_name, container) in watched.iter().take(CONTAINERS) {
        match hub.logs(machine, container, since_ns, LINES).await {
            Ok(lines) => {
                read += 1;
                preview.add(rule, container, &lines);
            }
            Err(_) => refused.push(words::container_on(container, machine_name)),
        }
    }
    let mut said = if read == 0 && refused.is_empty() {
        words::WATCHING_NONE.to_owned()
    } else {
        words::tried(preview.matched, read)
    };
    if !refused.is_empty() {
        said.push_str(&words::not_read(&refused));
    }
    if watched.len() > CONTAINERS {
        said.push_str(&words::only_first(CONTAINERS));
    }
    tried(said, preview.samples)
}

/// `POST /admin/containers/alerts/save`: add, pause, resume, delete.
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let action = answer(&answers, "do").to_owned();
    let id: Option<i64> = answer(&answers, "id").parse().ok();
    let rule = if action == "add" {
        // A machine is typed by its name: kept by its id.
        let machines = load(&context).await.map(|(_, m)| m).unwrap_or_default();
        let typed = answer(&answers, "pick_value").trim().to_owned();
        let machine_id = machines
            .iter()
            .find(|m| m.name == typed)
            .map(|m| m.id.clone());
        let read = form::read(
            |name| answer(&answers, name),
            |name| answers.all(name).map(str::to_owned).collect(),
        );
        match (read, answer(&answers, "pick_by")) {
            (Ok(mut rule), "machine") => match machine_id {
                Some(machine) => {
                    set_machine(&mut rule, machine);
                    Some(rule)
                }
                None => return problem(&context, words::NO_SUCH_MACHINE).await,
            },
            (Ok(rule), _) => Some(rule),
            (Err(why), _) => return problem(&context, &why).await,
        }
    } else {
        None
    };
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let before = id
                .map(|id| alert_rules::get(&db, id))
                .transpose()?
                .flatten();
            let (said, words) = match (action.as_str(), rule, &before) {
                ("add", Some(rule), _) => {
                    let sentence = describe(&rule, str::to_owned);
                    match alert_rules::add(&db, rule, Some(admin.account_id().get()), at)? {
                        Ok(_) => ("added", words::log_added(&sentence)),
                        Err(why) => return Ok(Err(why)),
                    }
                }
                ("pause" | "resume", _, Some(saved)) => {
                    alert_rules::set_enabled(&db, saved.id, action == "resume")?;
                    (
                        "saved",
                        words::log_paused(action == "resume", saved.rule.name()),
                    )
                }
                ("delete", _, Some(saved)) => {
                    alert_rules::remove(&db, saved.id)?;
                    ("deleted", words::log_deleted(saved.rule.name()))
                }
                _ => return Ok(Ok(None)),
            };
            record_admin_change(
                &db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some(("", &words)),
                from,
            )?;
            // The Admin hears of a Co-Admin pausing or deleting a rule the Admin made.
            let admins_own = match before.as_ref().and_then(|saved| saved.made_by) {
                Some(by) => alert_rules::made_by_the_admin(&db, by)?,
                None => false,
            };
            if admins_own {
                crate::auth::tell_admin(&db, admin.account_id(), at, |co_admin| {
                    words::told_admin(co_admin, &words)
                })?;
            }
            db.commit()?;
            Ok(Ok(Some(said)))
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(why)) => problem(&context, &why).await,
        Ok(Ok(None)) => redirect(PAGE),
        Ok(Ok(Some(said))) => {
            crate::machines::Hub::new(context.state.db.clone())
                .send_alert_rules()
                .await;
            redirect(&[PAGE, "?notice=", said].concat())
        }
    }
}

/// The page's name, for a link to it.
pub(super) fn title() -> &'static str {
    words::TITLE
}

/// Adds the alerts brought over from another app (the Import page), paused
/// ones paused: how many were added, and why the others weren't.
pub(super) async fn bring_over(
    context: &Context,
    admin: crate::auth::AdminSession,
    rules: Vec<(alert_rules::Rule, bool)>,
) -> Result<(usize, Vec<String>), crate::db::DbError> {
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let (mut added, mut problems) = (0usize, Vec::new());
            for (rule, paused) in rules {
                let name = rule.name().to_owned();
                let sentence = describe(&rule, str::to_owned);
                match alert_rules::add(&db, rule, Some(admin.account_id().get()), at)? {
                    Err(why) => {
                        problems.push(crate::imports::words::alert_not_added(&name, &why));
                    }
                    Ok(id) => {
                        if paused {
                            alert_rules::set_enabled(&db, id, false)?;
                        }
                        record_admin_change(
                            &db,
                            at,
                            &admin,
                            Event::SettingChanged,
                            words::LOG_SUBJECT,
                            Some(("", &words::log_added(&sentence))),
                            from,
                        )?;
                        added += 1;
                    }
                }
            }
            db.commit()?;
            Ok((added, problems))
        })
        .await?;
    crate::machines::Hub::new(context.state.db.clone())
        .send_alert_rules()
        .await;
    Ok(done)
}

fn set_machine(rule: &mut alert_rules::Rule, machine: String) {
    match rule {
        alert_rules::Rule::Log(rule) => rule.pick.machine = Some(machine),
        alert_rules::Rule::Metric(rule) => rule.pick.machine = Some(machine),
        alert_rules::Rule::Event(rule) => rule.pick.machine = Some(machine),
    }
}

async fn problem(context: &Context, why: &str) -> Response {
    let ui = Ui::current();
    match load(context).await {
        Ok((rules, machines)) => page_titled(
            &ui,
            words::TITLE,
            true,
            render(&ui, &rules, &machines, "all", None, Some(why), None),
        ),
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "../admin_container_alerts_tests.rs"]
mod tests;
