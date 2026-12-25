//! The invites that are waiting and the ones that ended, as one list on the
//! shared list piece (Invites, 0.0.5): a Waiting / Ended switch with how many
//! each holds, a search, sortable heads, a Columns menu and a pager. The two
//! share one list's place in the address (`q`, `sort`, `page`, `per`, `cols`),
//! so only one is shown at a time, chosen by `part`.

use std::cmp::Ordering;

use maud::{Markup, html};

use crate::auth::{InviteEnd, InviteId, InviteInfo, UsedInviteInfo};
use crate::web::clock::Moment;
use crate::web::pages::admin::table_box;
use crate::web::pages::admin_invites::{access_words, like_link, works_until};
use crate::web::pages::common::{ADMIN_INVITES, ADMIN_INVITES_CANCEL, button_with_value};
use crate::web::pieces::list::{self, Bar, Column, Page, Search, View};
use crate::web::pieces::tabs::Choice;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// Which invites the list shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Waiting,
    Ended,
}

impl Part {
    /// From the address's `part`; anything but "ended" is the waiting ones.
    pub(super) fn read(word: &str) -> Self {
        if word == "ended" {
            Self::Ended
        } else {
            Self::Waiting
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Ended => "ended",
        }
    }
}

/// What the list is made of.
pub(super) struct Data<'a> {
    pub waiting: &'a [InviteInfo],
    pub ended: &'a [UsedInviteInfo],
    /// (invite, app name), by app name.
    pub apps: &'a [(i64, String)],
    /// (invite, set name) for the invites that chose a set.
    pub sets: &'a [(i64, String)],
    /// Whether any set of steps exists: only then is "Steps" a column.
    pub has_sets: bool,
}

const WAITING_OWN: [&str; 6] = ["made_by", "works_until", "used", "access", "groups", "apps"];
const WAITING_OWN_WITH_STEPS: [&str; 7] = [
    "made_by",
    "works_until",
    "used",
    "access",
    "groups",
    "apps",
    "steps",
];
const ENDED_OWN: [&str; 5] = ["made_by", "joined", "used", "access", "how"];

/// The list with its heading's card contents: switch, bar, table, pager.
/// `get` reads the page's address.
pub(super) fn lists(ui: &Ui, get: impl Fn(&str) -> Option<String>, data: &Data<'_>) -> Markup {
    let part = Part::read(&get("part").unwrap_or_default());
    let view = View::read(&[ADMIN_INVITES, "?part=", part.word()].concat(), |key| {
        get(key)
    });
    let switch_label = ui.t(Text::InvitePartsLabel);
    let waiting_label = ui.t(Text::InvitePartWaiting);
    let ended_label = ui.t(Text::InvitePartEnded);
    let choices = vec![
        Choice {
            href: [ADMIN_INVITES, "?part=waiting"].concat(),
            label: &waiting_label,
            count: Some(data.waiting.len()),
            chosen: part == Part::Waiting,
        },
        Choice {
            href: [ADMIN_INVITES, "?part=ended"].concat(),
            label: &ended_label,
            count: Some(data.ended.len()),
            chosen: part == Part::Ended,
        },
    ];
    match part {
        Part::Waiting => waiting(ui, &view, (switch_label.as_ref(), choices), data),
        Part::Ended => ended(ui, &view, (switch_label.as_ref(), choices), data),
    }
}

fn names(pairs: &[(i64, String)], invite: InviteId) -> Vec<&str> {
    pairs
        .iter()
        .filter(|(id, _)| *id == invite.get())
        .map(|(_, name)| name.as_str())
        .collect()
}

fn waiting(ui: &Ui, view: &View, choices: (&str, Vec<Choice<'_>>), data: &Data<'_>) -> Markup {
    let own: &[&str] = if data.has_sets {
        &WAITING_OWN_WITH_STEPS
    } else {
        &WAITING_OWN
    };
    let wanted = view.search.to_lowercase();
    let mut rows: Vec<&InviteInfo> = data
        .waiting
        .iter()
        .filter(|invite| {
            wanted.is_empty()
                || invite
                    .made_by
                    .iter()
                    .chain(invite.groups.iter())
                    .any(|text| text.to_lowercase().contains(&wanted))
                || names(data.apps, invite.id)
                    .iter()
                    .chain(names(data.sets, invite.id).iter())
                    .any(|name| name.to_lowercase().contains(&wanted))
        })
        .collect();
    if let Some((key, up)) = &view.sort {
        rows.sort_by(|a, b| {
            let order = match key.as_str() {
                "made_by" => lower(&a.made_by).cmp(&lower(&b.made_by)),
                "works_until" => a.expires_at.cmp(&b.expires_at),
                "used" => a.uses.cmp(&b.uses).then(a.max_uses.cmp(&b.max_uses)),
                "access" => access_key(a.access_days).cmp(&access_key(b.access_days)),
                _ => Ordering::Equal,
            };
            if *up { order } else { order.reverse() }
        });
    }
    let page = Page::of(rows.len(), view);
    let shown = view.shown(own);
    let search_label = ui.t(Text::InviteSearchWaiting);
    let labels = [
        ("made_by", ui.t(Text::ColumnMadeBy)),
        ("works_until", ui.t(Text::ColumnWorksUntil)),
        ("used", ui.t(Text::ColumnUsed)),
        ("access", ui.t(Text::ColumnAccess)),
        ("groups", ui.t(Text::ColumnGroups)),
        ("apps", ui.t(Text::ColumnInviteApps)),
        ("steps", ui.t(Text::ColumnInviteSteps)),
    ];
    let columns: Vec<Column<'_>> = labels
        .iter()
        .filter(|(key, _)| *key != "steps" || data.has_sets)
        .map(|(key, label)| Column {
            key,
            label,
            fixed: *key == "made_by",
        })
        .collect();
    let sortable = ["made_by", "works_until", "used", "access"];
    html! {
        (list::bar(view, &Bar {
            choices: Some(choices),
            search: Some(Search { label: &search_label, keep: vec![("part", "waiting".to_string())] }),
            columns,
            own_columns: own,
            actions: html! {},
        }))
        @if data.waiting.is_empty() {
            (crate::web::ui::empty_state(ui, Text::InvitesNoneWaiting, Text::InvitesNoneWaitingHow, Some("#make")))
        } @else if rows.is_empty() {
            p { (ui.t(Text::InviteNoneMatch)) }
        } @else {
            (table_box("invites-heading", html! {
                table {
                    thead {
                        tr {
                            @for (key, label) in &labels {
                                @if *key == "made_by" || shown.contains(key) {
                                    @if sortable.contains(key) {
                                        (list::sort_head(view, key, label))
                                    } @else {
                                        th scope="col" { (label) }
                                    }
                                }
                            }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        }
                    }
                    tbody {
                        @for invite in page.rows(&rows) {
                            tr {
                                td { (maker(ui, &invite.made_by)) }
                                @if shown.contains(&"works_until") { td { (works_until(ui, invite.expires_at)) } }
                                @if shown.contains(&"used") { td { (ui.t(Text::InviteUsesOf { used: invite.uses, max: invite.max_uses })) } }
                                @if shown.contains(&"access") { td { (access_words(ui, invite.access_days)) } }
                                @if shown.contains(&"groups") {
                                    td { (stacked(ui, invite.groups.iter().map(String::as_str).collect())) }
                                }
                                @if shown.contains(&"apps") {
                                    td { (stacked(ui, names(data.apps, invite.id))) }
                                }
                                @if shown.contains(&"steps") {
                                    td {
                                        @let chosen = names(data.sets, invite.id);
                                        @if chosen.is_empty() {
                                            (ui.t(Text::InviteStepsStandard))
                                        } @else {
                                            (chosen.join(crate::machines::words::LIST_JOIN))
                                        }
                                    }
                                }
                                td.row-actions {
                                    a href=([ADMIN_INVITES, "?edit=", &invite.id.get().to_string(), "#make"].concat()) { (ui.t(Text::InviteEditLink)) }
                                    (' ') span aria-hidden="true" { ("·") } (' ')
                                    a href=(like_link(invite.id)) { (ui.t(Text::InviteLikeLink)) }
                                    (' ')
                                    (button_with_value(ui, ADMIN_INVITES_CANCEL, "id", &invite.id.get().to_string(), Text::CancelInviteButton, None))
                                }
                            }
                        }
                    }
                }
            }))
            (list::pager(view, &page))
        }
    }
}

fn ended(ui: &Ui, view: &View, choices: (&str, Vec<Choice<'_>>), data: &Data<'_>) -> Markup {
    let wanted = view.search.to_lowercase();
    let mut rows: Vec<&UsedInviteInfo> = data
        .ended
        .iter()
        .filter(|invite| {
            wanted.is_empty()
                || invite
                    .made_by
                    .iter()
                    .chain(
                        invite
                            .joins
                            .iter()
                            .filter_map(|join| join.username.as_ref()),
                    )
                    .any(|text| text.to_lowercase().contains(&wanted))
        })
        .collect();
    if let Some((key, up)) = &view.sort {
        rows.sort_by(|a, b| {
            let order = match key.as_str() {
                "made_by" => lower(&a.made_by).cmp(&lower(&b.made_by)),
                "used" => a.uses.cmp(&b.uses).then(a.max_uses.cmp(&b.max_uses)),
                "access" => access_key(a.access_days).cmp(&access_key(b.access_days)),
                _ => Ordering::Equal,
            };
            if *up { order } else { order.reverse() }
        });
    }
    let page = Page::of(rows.len(), view);
    let shown = view.shown(&ENDED_OWN);
    let search_label = ui.t(Text::InviteSearchEnded);
    let labels = [
        ("made_by", ui.t(Text::ColumnMadeBy)),
        ("joined", ui.t(Text::ColumnJoined)),
        ("used", ui.t(Text::ColumnUsed)),
        ("access", ui.t(Text::ColumnAccess)),
        ("how", ui.t(Text::ColumnHowItEnded)),
    ];
    let columns: Vec<Column<'_>> = labels
        .iter()
        .map(|(key, label)| Column {
            key,
            label,
            fixed: *key == "made_by",
        })
        .collect();
    let sortable = ["made_by", "used", "access"];
    html! {
        (list::bar(view, &Bar {
            choices: Some(choices),
            search: Some(Search { label: &search_label, keep: vec![("part", "ended".to_string())] }),
            columns,
            own_columns: &ENDED_OWN,
            actions: html! {},
        }))
        @if data.ended.is_empty() {
            p { (ui.t(Text::InvitesNoneUsed)) }
        } @else if rows.is_empty() {
            p { (ui.t(Text::InviteNoneMatch)) }
        } @else {
            (table_box("invites-heading", html! {
                table {
                    thead {
                        tr {
                            @for (key, label) in &labels {
                                @if *key == "made_by" || shown.contains(key) {
                                    @if sortable.contains(key) {
                                        (list::sort_head(view, key, label))
                                    } @else {
                                        th scope="col" { (label) }
                                    }
                                }
                            }
                            th scope="col" { (ui.t(Text::ColumnActions)) }
                        }
                    }
                    tbody {
                        @for invite in page.rows(&rows) {
                            tr {
                                td { (maker(ui, &invite.made_by)) }
                                @if shown.contains(&"joined") {
                                    td {
                                        @if invite.joins.is_empty() {
                                            (ui.t(Text::InviteNobodyJoined))
                                        } @else {
                                            @for join in &invite.joins {
                                                @let when = Moment::in_zone(join.used_at, &ui.time_zone);
                                                @match &join.username {
                                                    Some(name) => (name),
                                                    None => (ui.t(Text::DeletedAccount)),
                                                }
                                                br;
                                                time datetime=(when.machine) { (when.shown) }
                                                br;
                                            }
                                        }
                                    }
                                }
                                @if shown.contains(&"used") { td { (ui.t(Text::InviteUsesOf { used: invite.uses, max: invite.max_uses })) } }
                                @if shown.contains(&"access") { td { (access_words(ui, invite.access_days)) } }
                                @if shown.contains(&"how") {
                                    td {
                                        @match invite.ended {
                                            InviteEnd::UsedUp => (ui.t(Text::InviteEndUsedUp)),
                                            InviteEnd::Cancelled => (ui.t(Text::InviteEndCancelled)),
                                            InviteEnd::RunOut => (ui.t(Text::InviteEndRunOut)),
                                            InviteEnd::MakerNotAdmin => (ui.t(Text::InviteEndMakerNotAdmin)),
                                        }
                                    }
                                }
                                td.row-actions { a href=(like_link(invite.id)) { (ui.t(Text::InviteLikeLink)) } }
                            }
                        }
                    }
                }
            }))
            (list::pager(view, &page))
        }
    }
}

/// Who made it: their name, or "deleted account".
fn maker(ui: &Ui, made_by: &Option<String>) -> Markup {
    html! {
        @match made_by {
            Some(name) => (name),
            None => (ui.t(Text::DeletedAccount)),
        }
    }
}

/// One name a line, or "none".
fn stacked(ui: &Ui, names: Vec<&str>) -> Markup {
    html! {
        @if names.is_empty() {
            (ui.t(Text::NoneShort))
        } @else {
            @for name in names {
                (name) br;
            }
        }
    }
}

fn lower(name: &Option<String>) -> String {
    name.as_deref().unwrap_or_default().to_lowercase()
}

/// No end sorts after every number of days.
fn access_key(days: Option<u16>) -> u32 {
    days.map_or(u32::MAX, u32::from)
}
