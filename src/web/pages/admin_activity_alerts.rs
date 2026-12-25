//! Activity → Alerts (#619): every alert of the admin looking, as a timeline
//! (2026-12-24): on one line in the order they came, those close together as
//! one card, each with its whole message folded under it. The bell keeps its
//! short lines and links here. The forms are the bell's own, so both mark
//! and delete the same way, and only the person's own rows.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, AuthError};
use crate::events::Tone;
use crate::notifications::timeline::{self, Entry, Group, words};
use crate::web::clock::{self, Moment};
use crate::web::pages::activity_tabs::{Part, strip};
use crate::web::pages::common::{
    ADMIN_ACTIVITY_ALERTS, NOTIFICATIONS_DELETE, NOTIFICATIONS_DELETE_READ, NOTIFICATIONS_READ,
    NOTIFICATIONS_READ_ALL, next_page, server_error,
};
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, page, page_head};
use crate::web::{Context, now};

/// Cards on one page.
const CARDS: usize = 20;

/// Which part of the timeline is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    /// Only the unread ones.
    new: bool,
    oldest_first: bool,
    /// From 0.
    page: usize,
}

impl Asked {
    /// This page's address for it.
    fn address(self) -> String {
        let mut parts = Vec::new();
        if self.new {
            parts.push("show=new".to_string());
        }
        if self.oldest_first {
            parts.push("order=old".to_string());
        }
        if self.page > 0 {
            parts.push(["page=", &(self.page + 1).to_string()].concat());
        }
        if parts.is_empty() {
            ADMIN_ACTIVITY_ALERTS.to_string()
        } else {
            [ADMIN_ACTIVITY_ALERTS, "?", &parts.join("&")].concat()
        }
    }
}

/// `GET /admin/activity/alerts`, `?show=new` for the unread ones,
/// `?order=old` for the oldest first, `?page=2` for more. Looking marks
/// nothing read.
pub async fn show(who: AdminSession, context: Context) -> Response {
    let asked = Asked {
        new: context.query.get("show") == Some("new"),
        oldest_first: context.query.get("order") == Some("old"),
        page: context
            .query
            .get("page")
            .and_then(|page| page.parse::<usize>().ok())
            .map_or(0, |page| page.saturating_sub(1)),
    };
    let account = who.account_id().get();
    let at = now();
    let found = context
        .state
        .db
        .read(move |db| timeline::read(db, account, asked.new, at))
        .await;
    let mut groups = match found {
        Ok(groups) => groups,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    if !asked.oldest_first {
        groups.reverse();
    }
    // A page that is no longer there (its alerts were deleted): the last one.
    let last = groups.len().saturating_sub(1) / CARDS;
    let asked = Asked {
        page: asked.page.min(last),
        ..asked
    };
    let shown: Vec<&Group> = groups.iter().skip(asked.page * CARDS).take(CARDS).collect();
    let ui = Ui::current();
    let unread = ui.shell.notifications_unread;
    let first = Asked { page: 0, ..asked };
    let main = html! {
        (page_head(&ui, &ui.t(Text::AdminActivityLink), PageHead::lead(words::LEAD)))
        (strip(&ui, Part::Alerts))
        div.alerts-bar {
            nav aria-label=(ui.t(Text::BellTabsLabel)) {
                a href=(Asked { new: false, ..first }.address()) aria-current=[(!asked.new).then_some("true")] {
                    (ui.t(Text::BellTabAll))
                }
                a href=(Asked { new: true, ..first }.address()) aria-current=[asked.new.then_some("true")] {
                    (ui.t(Text::BellTabNew)) (' ') (unread)
                }
            }
            div.alerts-acts {
                @if unread > 0 {
                    form method="post" action=(NOTIFICATIONS_READ_ALL) {
                        input type="hidden" name="back" value=(asked.address());
                        button.bell-read type="submit" { (ui.t(Text::BellMarkAllRead)) }
                    }
                }
                form method="post" action=(NOTIFICATIONS_DELETE_READ) {
                    input type="hidden" name="back" value=(asked.address());
                    button.bell-read type="submit" { (ui.t(Text::BellDeleteRead)) }
                }
            }
        }
        @if groups.is_empty() {
            p { (ui.t(if asked.new { Text::BellNothingNew } else { Text::BellNone })) }
        } @else {
            div.alerts-tools {
                nav.net-filters aria-label=(words::ORDER) {
                    ul {
                        li {
                            a href=(Asked { oldest_first: false, ..first }.address())
                                aria-current=[(!asked.oldest_first).then_some("true")] { (words::NEWEST_FIRST) }
                        }
                        li {
                            a href=(Asked { oldest_first: true, ..first }.address())
                                aria-current=[asked.oldest_first.then_some("true")] { (words::OLDEST_FIRST) }
                        }
                    }
                }
                ul.alerts-key {
                    @for tone in [Tone::Problem, Tone::Look, Tone::Good, Tone::Info] {
                        li { (mark(tone, false)) (words::tone(tone)) }
                    }
                }
            }
            @for day in shown.chunk_by(|a, b| day_of(&ui, a) == day_of(&ui, b)) {
                (one_day(&ui, day, asked, at))
            }
        }
        @if last > 0 {
            p.alerts-pages {
                @if asked.page > 0 {
                    a href=(Asked { page: asked.page - 1, ..asked }.address()) { (ui.t(Text::BellNewest)) }
                }
                @if asked.page < last {
                    a href=(Asked { page: asked.page + 1, ..asked }.address()) { (ui.t(Text::BellOlder)) }
                }
            }
        }
    };
    page(&ui, Text::BellLabel, false, main)
}

fn day_of(ui: &Ui, group: &Group) -> String {
    clock::day(group.at(), &ui.time_zone)
}

fn one_day(ui: &Ui, groups: &[&Group], asked: Asked, now: i64) -> Markup {
    let at = groups.first().map_or(0, |group| group.at());
    let day = clock::day(at, &ui.time_zone);
    let (weekday, date) = clock::day_words(at, now, &ui.time_zone);
    let is = |other: i64| day == clock::day(other, &ui.time_zone);
    let name = if is(now) {
        words::TODAY
    } else if is(now - 24 * 60 * 60) {
        words::YESTERDAY
    } else {
        &weekday
    };
    html! {
        section.alerts-day {
            h2 { (name) (' ') small { (date) } }
            ol.alerts-line {
                @for group in groups { (card(ui, group, asked)) }
            }
        }
    }
}

/// A tone's round mark. `named` when no words beside it say what it is.
fn mark(tone: Tone, named: bool) -> Markup {
    html! {
        span.alerts-mark.(tone_class(tone)) {
            @match tone {
                Tone::Problem => (icon("x")),
                Tone::Good => (icon("check")),
                Tone::Look => span aria-hidden="true" { "!" },
                Tone::Info => span aria-hidden="true" { "i" },
            }
            @if named { span.visually-hidden { (words::tone(tone)) } }
        }
    }
}

fn tone_class(tone: Tone) -> &'static str {
    match tone {
        Tone::Problem => "is-problem",
        Tone::Look => "is-look",
        Tone::Good => "is-good",
        Tone::Info => "is-info",
    }
}

fn time(ui: &Ui, at: i64) -> Markup {
    let whole = Moment::in_zone(at, &ui.time_zone);
    html! {
        time datetime=(whole.machine) title=(whole.shown) { (clock::time_of_day(at, &ui.time_zone)) }
    }
}

/// An alert's title, linked to the page it is about if it has one.
fn title(entry: &Entry) -> Markup {
    html! {
        @match next_page(&entry.link) {
            Some(open) => a href=(open) { (entry.title) },
            None => (entry.title),
        }
    }
}

fn tags(entry: &Entry) -> Markup {
    html! {
        @if let Some(course) = words::course(entry.course) {
            (' ') span.alerts-tag { (course) }
        }
        @if entry.held {
            (' ') span.alerts-held { (crate::alerts::quiet::words::HELD) }
        }
    }
}

/// One card on the line: a single alert, or those that came close together.
fn card(ui: &Ui, group: &Group, asked: Asked) -> Markup {
    let one = match group.entries.as_slice() {
        [one] => Some(one),
        _ => None,
    };
    let heading = one.map_or_else(|| group.heading(), |one| one.title.clone());
    let tone = group.tone();
    html! {
        li class=(tone_class(tone)) {
            (time(ui, group.at()))
            (mark(tone, true))
            article.alerts-card {
                div.alerts-top {
                    @if group.unread() { span.alerts-new { (ui.t(Text::BellTabNew)) } }
                    @if let Some(one) = one {
                        h3 { (title(one)) }
                        @if !one.subject.is_empty() { span.alerts-about { (one.subject) } }
                        (tags(one))
                    } @else {
                        h3 { (heading) }
                    }
                    (acts(ui, group, &heading, asked))
                }
                @if one.is_none() {
                    p { (group.summary()) }
                    ol.alerts-steps {
                        @for entry in &group.entries {
                            li {
                                (time(ui, entry.at))
                                (mark(entry.tone, true))
                                span {
                                    (title(entry))
                                    @if let Some(said) = entry.short() { (' ') small { (said) } }
                                    (tags(entry))
                                }
                            }
                        }
                    }
                } @else if let Some(said) = one.and_then(Entry::plain) {
                    p { (said) }
                }
                (messages(group))
            }
        }
    }
}

/// What the alerts say, each different message once.
fn messages(group: &Group) -> Markup {
    let mut said: Vec<&Entry> = Vec::new();
    for entry in &group.entries {
        if entry.plain().is_none()
            && !entry.message.is_empty()
            && !said.iter().any(|one| one.message == entry.message)
        {
            said.push(entry);
        }
    }
    let many = said.len() > 1;
    html! {
        @if !said.is_empty() {
            details.alerts-said {
                summary { (if many { words::WHOLE_MESSAGES } else { words::WHOLE_MESSAGE }) }
                @for entry in said {
                    p { @if many { strong { (entry.title) } (' ') } (entry.message) }
                }
            }
        }
    }
}

/// Mark read and Delete, for every alert on the card.
fn acts(ui: &Ui, group: &Group, heading: &str, asked: Asked) -> Markup {
    let whose = html! {
        span.visually-hidden { (' ') (ui.t(Text::ForName)) (' ') (heading) }
    };
    let ids = group.ids();
    let many = group.entries.len();
    html! {
        div.alerts-acts {
            @if group.unread() {
                form method="post" action=(NOTIFICATIONS_READ) {
                    input type="hidden" name="ids" value=(ids);
                    input type="hidden" name="back" value=(asked.address());
                    button.bell-read type="submit" { (ui.t(Text::BellMarkRead)) (whose) }
                }
            }
            form method="post" action=(NOTIFICATIONS_DELETE) {
                input type="hidden" name="ids" value=(ids);
                input type="hidden" name="back" value=(asked.address());
                button.bell-read type="submit" {
                    @if many > 1 { (words::delete_all(many)) } @else { (ui.t(Text::BellDelete)) }
                    (whose)
                }
            }
        }
    }
}
