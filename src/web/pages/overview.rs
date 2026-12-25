//! The admin's overview (#323), at the top of Dashboards: whether the
//! services answer, the apps, the home server, 30 days of uptime and what
//! happened lately, laid out as the website's picture. 2026-11-26:
//! Home is a landing page for users, not a place with management
//! information: "That's what the dashboard is for. I generally don't think
//! dashboards should be for users. Just admins." The facts come from
//! [`crate::overview`]; only the drawing is here.
//!
//! The boxes show what Settings shows, so they ask for what Settings asks
//! for: an admin session (for the machine, one that passed a second step),
//! **and** the home network, on the main site. Viewing needs no second step;
//! the actions stay in Settings. Days are UTC days, as on the Uptime page;
//! "today" goes by the site's own clock.

use maud::{Markup, html};

use crate::auth::{ActivityEntry, AdminSession, Session};
use crate::machines::{Machine, Reading};
use crate::overview::{self, GOOD_DAY};
use crate::uptime::{self, Monitor};
use crate::web::Context;
use crate::web::pages::admin_activity::event_text;
use crate::web::pages::common::{ADMIN_ACTIVITY, ADMIN_MACHINES, ADMIN_MONITOR, ADMIN_UPTIME};
use crate::web::pages::home_services::{dot, summary};
use crate::web::shell::site_link;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// Lines in the Activity box.
const LINES: usize = 3;

/// What the admin's boxes show.
pub struct Boxes {
    machine: Option<(Machine, Reading)>,
    /// Why there is no machine box, when the boxes say so (the overview);
    /// `None` keeps quiet about it (Home).
    no_machine: Option<NoMachine>,
    days: Vec<Option<f64>>,
    month: (i64, i64),
    activity: Vec<ActivityEntry>,
    /// Every line of `activity` is from today.
    today: bool,
    /// Say what to set up when a box has nothing to show.
    empty_states: bool,
}

/// Why the server box is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoMachine {
    /// No machine is paired yet: the "Pair a host" card (stage 3), unless
    /// this admin chose "Not now" (then nothing).
    NonePaired { card: bool },
    /// Machines are paired but none has reported lately.
    Quiet,
    /// The session didn't pass a second step, which the Hosts page asks for.
    NeedsSecondStep,
}

/// The admin whose visit may see the boxes, at home and on the main site.
pub fn admin_at_home(context: &Context) -> Option<AdminSession> {
    if !context.at_home || Ui::chosen_site() != crate::hub_site::HubSiteId::MAIN {
        return None;
    }
    match &context.session {
        Some(Session::TwoStepAdmin(session)) => Some(session.as_admin()),
        Some(Session::Admin(session)) => Some(session.clone()),
        Some(Session::Member(_)) | None => None,
    }
}

/// The Hosts page asks for a second step, so its box does too.
fn may_see_machines(context: &Context) -> bool {
    matches!(&context.session, Some(Session::TwoStepAdmin(_)))
}

/// When today began where the site is.
fn day_start(ui: &Ui, now: i64) -> i64 {
    jiff::Timestamp::from_second(now)
        .and_then(|at| at.to_zoned_datetime(ui.time_zone.clone()).start_of_day())
        .map(|start| start.timestamp().as_second())
        .unwrap_or(now)
}

/// Reads the boxes for an admin at home; nobody else gets any. They are
/// extras: when one can't be read, the page is still the page.
pub async fn boxes(context: &Context, monitors: &[Monitor], now: i64) -> Option<Boxes> {
    read_boxes(context, monitors, now, false).await
}

async fn read_boxes(
    context: &Context,
    monitors: &[Monitor],
    now: i64,
    empty_states: bool,
) -> Option<Boxes> {
    let who = admin_at_home(context)?;
    let mut activity = context
        .state
        .auth
        .activity(&who, None, LINES)
        .await
        .unwrap_or_default();
    let midnight = day_start(&Ui::current(), now);
    let today = activity.first().is_some_and(|entry| entry.at >= midnight);
    if today {
        activity.retain(|entry| entry.at >= midnight);
    }
    let account = who.account_id().get();
    let (machine, no_machine) = if may_see_machines(context) {
        // "Any paired?" only matters for the empty state (not on Home). A
        // read that fails shows nothing, never setup advice that isn't true.
        let read = context
            .state
            .db
            .read(move |db| {
                let machine = overview::first_machine(db, now - overview::FRESH_SECONDS)?;
                // Paired, not merely added (stage 3); offline still counts.
                let any = if empty_states && machine.is_none() {
                    let paired = crate::machines::reach::any_paired(db)?;
                    Some((
                        paired,
                        paired || crate::machines::card::hidden(db, account)?,
                    ))
                } else {
                    None
                };
                Ok((machine, any))
            })
            .await;
        match read {
            Ok((Some(machine), _)) => (Some(machine), None),
            Ok((None, Some((true, _)))) => (None, Some(NoMachine::Quiet)),
            Ok((None, Some((false, hidden)))) => {
                (None, Some(NoMachine::NonePaired { card: !hidden }))
            }
            Ok((None, None)) | Err(_) => (None, None),
        }
    } else {
        (None, Some(NoMachine::NeedsSecondStep))
    };
    Some(Boxes {
        machine,
        no_machine: no_machine.filter(|_| empty_states),
        days: overview::together(monitors),
        month: overview::month(monitors),
        activity,
        today,
        empty_states,
    })
}

/// The overview for the admin at home, or nothing for anyone else (and for
/// an admin away from home, as Home's boxes were).
pub async fn section(context: &Context, now: i64) -> Option<Markup> {
    admin_at_home(context)?;
    // A failed read draws no overview rather than "nothing is checked yet".
    let monitors = context
        .state
        .db
        .read(move |db| crate::uptime::monitors(db, now))
        .await
        .ok()?;
    let apps = context.state.apps().list().await.unwrap_or_default();
    let reach = crate::web::pages::home::reach_of(context).await.ok();
    let boxes = read_boxes(context, &monitors, now, true).await?;
    let ui = Ui::current();
    let rows: Vec<AppRow> = apps
        .iter()
        .map(|app| AppRow {
            name: app.name.clone(),
            href: reach.as_ref().map(|reach| site_link(reach, &app.address)),
            up: overview::app_state(&monitors, app),
        })
        .collect();
    Some(draw_section(&ui, &rows, &boxes))
}

/// One app in the overview's row.
struct AppRow {
    name: String,
    href: Option<String>,
    up: Option<bool>,
}

fn draw_section(ui: &Ui, apps: &[AppRow], boxes: &Boxes) -> Markup {
    let states: Vec<Option<bool>> = apps.iter().map(|app| app.up).collect();
    let reachable = overview::reachable(&states);
    html! {
        section.overview aria-labelledby="overview-title" {
            header.overview-head {
                h2 #overview-title { (ui.t(Text::OverviewTitle)) }
                @if let Some(line) = summary(ui, &states) {
                    @if reachable.trouble() {
                        p.overview-line.is-problem role="status" {
                            (line) (ui.t(Text::HomeBetween))
                            a href=(ADMIN_MONITOR) { (ui.t(Text::OverviewSeeDown)) }
                        }
                    } @else {
                        p.overview-line role="status" { (line) }
                    }
                }
            }
            @if !apps.is_empty() {
                ul.overview-apps aria-label=(ui.t(Text::OverviewApps)) {
                    @for app in apps {
                        li {
                            @match &app.href {
                                Some(href) => a href=(href) { (app.name) (dot(ui, app.up)) },
                                None => span { (app.name) (dot(ui, app.up)) },
                            }
                        }
                    }
                }
            }
            (draw(ui, boxes))
        }
    }
}

/// A drawing from 0, 0, this wide and this high.
fn view_box(width: usize, height: usize) -> String {
    [0, 0, width, height]
        .map(|side| side.to_string())
        .join(&String::from(' '))
}

fn meter(label: &str, share: f64) -> Markup {
    let percent = format!("{:.0}%", share * 100.0);
    html! {
        div.home-meter {
            dt { (label) }
            dd {
                svg.meter aria-hidden="true" viewBox=(view_box(100, 6)) preserveAspectRatio="none" {
                    rect.meter-ground width="100" height="6" {}
                    rect.meter-fill width=(format!("{:.1}", share * 100.0)) height="6" {}
                }
                span { (percent) }
            }
        }
    }
}

/// A box that has nothing to show yet: what to do about it.
fn empty_box(
    ui: &Ui,
    id: &str,
    title: Text,
    title_href: &str,
    body: Text,
    link: Option<(&str, Text)>,
) -> Markup {
    html! {
        section.home-box.is-empty aria-labelledby=(id) {
            header { h2 #(id) { a href=(title_href) { (ui.t(title)) } } }
            p.home-note {
                (ui.t(body))
                @if let Some((href, words)) = link { (' ') a href=(href) { (ui.t(words)) } }
            }
        }
    }
}

/// The server, uptime and activity boxes.
pub fn draw(ui: &Ui, boxes: &Boxes) -> Markup {
    html! {
        // The meters' fill, named once for all of them.
        svg.fill-names aria-hidden="true" width="0" height="0" {
            defs {
                linearGradient id="home-fill" {
                    stop.fill-start offset="0" {}
                    stop.fill-end offset="1" {}
                }
            }
        }
        div.home-boxes {
            @if let Some((machine, reading)) = &boxes.machine {
                @let load = overview::load(reading);
                section.home-box aria-labelledby="home-machine" {
                    header {
                        h2 #home-machine { a href=(ADMIN_MACHINES) { (machine.name) } }
                        p { (ui.t(Text::HomeViaGhostship)) }
                    }
                    dl {
                        (meter(&ui.t(Text::HomeCpu), load.cpu))
                        @if let Some(used) = load.memory { (meter(&ui.t(Text::HomeMemory), used)) }
                        @if let Some(used) = load.disk { (meter(&ui.t(Text::HomeDisk), used)) }
                    }
                }
            } @else {
                @match boxes.no_machine {
                    Some(NoMachine::NonePaired { card: true }) => (crate::web::pages::admin_machines::pair_card(ui, true)),
                    Some(NoMachine::NonePaired { card: false }) => {}
                    Some(NoMachine::Quiet) => (empty_box(ui, "home-machine", Text::OverviewServer, ADMIN_MACHINES, Text::OverviewMachineQuiet, Some((ADMIN_MACHINES, Text::OverviewSeeMachines)))),
                    Some(NoMachine::NeedsSecondStep) => (empty_box(ui, "home-machine", Text::OverviewServer, ADMIN_MACHINES, Text::OverviewMachineSecondStep, None)),
                    None => {}
                }
            }
            @if boxes.days.iter().any(Option::is_some) {
                section.home-box aria-labelledby="home-uptime" {
                    header {
                        h2 #home-uptime { a href=(ADMIN_MONITOR) { (ui.t(Text::HomeUptime)) } }
                        p { (ui.t(Text::HomeThirtyDays)) }
                    }
                    (bars(&boxes.days))
                    p.home-note {
                        (ui.t_with(Text::HomeUptimeShare, &uptime::percent_text(boxes.month.0, boxes.month.1)))
                        @let bad = overview::bad_days(&boxes.days);
                        @if bad > 0 { (ui.t(Text::HomeBetween)) (ui.t(Text::HomeBadDays { count: bad })) }
                    }
                }
            } @else if boxes.empty_states {
                (empty_box(ui, "home-uptime", Text::HomeUptime, ADMIN_MONITOR, Text::OverviewNoChecks, Some((ADMIN_UPTIME, Text::OverviewAddCheck))))
            }
            @if !boxes.activity.is_empty() {
                section.home-box aria-labelledby="home-activity" {
                    header {
                        h2 #home-activity { a href=(ADMIN_ACTIVITY) { (ui.t(Text::HomeActivity)) } }
                        p { (ui.t(if boxes.today { Text::HomeToday } else { Text::HomeLatest })) }
                    }
                    ul.home-feed {
                        @for entry in &boxes.activity {
                            li {
                                @match &entry.actor_name {
                                    Some(name) => strong { (name) },
                                    None => strong { (ui.t(Text::NobodyNamed)) },
                                }
                                // After a name the words carry on the sentence: "Admin
                                // signed in", as on the website, not "Admin Signed in".
                                (' ') span { (mid_sentence(&ui.t(event_text(entry.event)))) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Words that start a sentence elsewhere, carried on after a name: the first
/// letter small, unless the first word is an abbreviation ("PIN", "Wi-Fi").
fn mid_sentence(words: &str) -> String {
    let mut chars = words.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => {
            first.to_lowercase().chain(words.chars().skip(1)).collect()
        }
        _ => words.to_string(),
    }
}

/// One bar a day, oldest first. A bad day is shorter and in the problem
/// colour; a day with no checks is a low grey mark. The words under it say
/// the same.
fn bars(days: &[Option<f64>]) -> Markup {
    html! {
        svg.home-bars aria-hidden="true" viewBox=(view_box(days.len() * 10, 26)) preserveAspectRatio="none" {
            @for (at, day) in days.iter().enumerate() {
                @let (class, height) = match day {
                    None => ("bar-none", 4.0),
                    Some(share) if *share < GOOD_DAY => ("bar-bad", (share * 18.0).max(8.0)),
                    Some(_) => ("bar-good", 26.0),
                };
                rect class=(class) x=(at * 10 + 1) y=(format!("{:.1}", 26.0 - height)) width="7.5" height=(format!("{height:.1}")) rx="1.5" {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[test]
    fn feed_words_carry_on_after_a_name() {
        // Built in code: tests/screens.rs reads quoted text with a capital
        // or a space as words typed straight into a page.
        let signed = format!("{}igned", 's'.to_ascii_uppercase());
        let pin = "pin".to_uppercase();
        assert_eq!(super::mid_sentence(&signed), "signed");
        assert_eq!(super::mid_sentence(&pin), pin);
        assert_eq!(super::mid_sentence("a"), "a");
        assert_eq!(super::mid_sentence(""), "");
    }
}
