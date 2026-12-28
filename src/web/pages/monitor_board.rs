//! Status's groups as a board: a panel per group, one line per check, groups
//! inside groups, "No group" last. Every change is a form, so it all works
//! with the keyboard and without a script; monitor.js adds dragging.

use std::collections::HashMap;
use std::ops::Range;

use maud::{Markup, html};

use crate::uptime::groups::{self, Group};
use crate::uptime::{self, Monitor};
use crate::web::pages::common::{ADMIN_MONITOR_GROUPS, ADMIN_MONITOR_ORGANISE};
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, secondary_button, submit_button};

/// How many checks a page of the board holds unless another number is picked.
pub(crate) const PAGE: usize = 100;

/// The pages of a board whose panels hold these many checks: whole panels
/// only, so no page break cuts a group in two. A panel bigger than a page has
/// one to itself.
pub(crate) fn pages(panels: &[usize], size: usize) -> Vec<Range<usize>> {
    let mut pages = Vec::new();
    let (mut start, mut held) = (0, 0);
    for (at, &checks) in panels.iter().enumerate() {
        if held > 0 && checks > 0 && held + checks > size {
            pages.push(start..at);
            (start, held) = (at, 0);
        }
        held += checks;
    }
    pages.push(start..panels.len());
    pages
}

/// What the board is drawn from.
pub(crate) struct Board<'a> {
    /// Every group, each followed by those inside it.
    pub groups: &'a [Group],
    /// Every check, for the counts in the headings.
    pub all: &'a [Monitor],
    /// How many checks sit in each group itself, whatever the page is cut
    /// down to (one host's): what deleting the group would move.
    pub direct: &'a HashMap<i64, usize>,
    /// The checks that are shown (searched and filtered), down ones first.
    pub shown: &'a [&'a Monitor],
    /// A check's group.
    pub group_of: &'a dyn Fn(&Monitor) -> Option<i64>,
    /// One check's line.
    pub row: &'a dyn Fn(&Monitor) -> Markup,
    /// A search or a filter is on: panels with nothing to show are left out.
    pub narrowed: bool,
    pub may_change: bool,
}

impl Board<'_> {
    /// A check's group, if the group is there.
    fn group(&self, monitor: &Monitor) -> Option<i64> {
        (self.group_of)(monitor).filter(|id| self.groups.iter().any(|group| group.id == *id))
    }

    /// The panels across the board, in order, with how many checks each
    /// shows. `None` is the panel of the checks in no group.
    pub(crate) fn panels(&self) -> Vec<(Option<i64>, usize)> {
        let mut panels: Vec<(Option<i64>, usize)> = self
            .groups
            .iter()
            .filter(|group| group.parent.is_none())
            .map(|group| {
                let inside = groups::and_inside(self.groups, group.id);
                let checks = self
                    .shown
                    .iter()
                    .filter(|monitor| self.group(monitor).is_some_and(|id| inside.contains(&id)))
                    .count();
                (Some(group.id), checks)
            })
            .filter(|(_, checks)| *checks > 0 || !self.narrowed)
            .collect();
        let loose = self
            .shown
            .iter()
            .filter(|monitor| self.group(monitor).is_none())
            .count();
        if loose > 0 {
            panels.push((None, loose));
        }
        panels
    }

    /// The panels given (one page of them). `empty_loose` adds an empty "No
    /// group" panel, hidden until a check is dragged, to drop it out of its
    /// group.
    pub(crate) fn draw(
        &self,
        ui: &Ui,
        panels: &[(Option<i64>, usize)],
        empty_loose: bool,
    ) -> Markup {
        html! {
            ul.monitor-board {
                @for (id, _) in panels {
                    @match id.and_then(|id| self.groups.iter().find(|group| group.id == id)) {
                        Some(group) => (self.panel(ui, group)),
                        None => (self.loose(ui, false)),
                    }
                }
                @if empty_loose && self.may_change && !panels.iter().any(|(id, _)| id.is_none()) {
                    (self.loose(ui, true))
                }
            }
        }
    }

    fn loose(&self, ui: &Ui, hidden: bool) -> Markup {
        let checks: Vec<&Monitor> = self
            .all
            .iter()
            .filter(|monitor| self.group(monitor).is_none())
            .collect();
        html! {
            li.monitor-panel.monitor-panel-loose data-group="none" hidden[hidden] {
                div.monitor-panel-head {
                    (heading(ui, &ui.t(Text::MonitorGroupNone), &checks))
                }
                ul.monitor-rows {
                    // The hidden one is only somewhere to drop: its checks
                    // are on another page.
                    @for monitor in self.shown.iter().filter(|monitor| !hidden && self.group(monitor).is_none()) {
                        ((self.row)(monitor))
                    }
                }
            }
        }
    }

    fn panel(&self, ui: &Ui, group: &Group) -> Markup {
        let inside = groups::and_inside(self.groups, group.id);
        // Counted over every check in it and in the groups inside it,
        // whatever is searched for.
        let checks: Vec<&Monitor> = self
            .all
            .iter()
            .filter(|monitor| self.group(monitor).is_some_and(|id| inside.contains(&id)))
            .collect();
        let shown: Vec<&&Monitor> = self
            .shown
            .iter()
            .filter(|monitor| self.group(monitor) == Some(group.id))
            .collect();
        let children: Vec<&Group> =
            self.groups
                .iter()
                .filter(|child| child.parent == Some(group.id))
                .filter(|child| {
                    let under = groups::and_inside(self.groups, child.id);
                    !self.narrowed
                        || self.shown.iter().any(|monitor| {
                            self.group(monitor).is_some_and(|id| under.contains(&id))
                        })
                })
                .collect();
        html! {
            li.monitor-panel data-group=(group.id) {
                div.monitor-panel-head {
                    (heading(ui, &group.name, &checks))
                    @if self.may_change {
                        (self.tools(ui, group))
                    }
                }
                ul.monitor-rows {
                    @for monitor in &shown {
                        ((self.row)(monitor))
                    }
                }
                @if shown.is_empty() && children.is_empty() {
                    p.monitor-panel-empty { (ui.t(Text::MonitorGroupEmpty)) }
                }
                @if !children.is_empty() {
                    ul.monitor-board-inner {
                        @for child in children {
                            (self.panel(ui, child))
                        }
                    }
                }
            }
        }
    }

    /// Rename, move (order and inside) and delete, each folded away.
    fn tools(&self, ui: &Ui, group: &Group) -> Markup {
        let inside = groups::and_inside(self.groups, group.id);
        let own = self.direct.get(&group.id).copied().unwrap_or(0);
        let children = self
            .groups
            .iter()
            .filter(|child| child.parent == Some(group.id))
            .count();
        let id = group.id.to_string();
        let parent = group.parent.map(|parent| groups::path(self.groups, parent));
        let change = |action: &str| {
            html! {
                (hidden_field("do", action))
                (hidden_field("group", &id))
            }
        };
        html! {
            div.monitor-group-tools {
                details.monitor-group-tool {
                    summary aria-label=(ui.t_with(Text::MonitorRenameGroupNamed, &group.name)) { (ui.t(Text::MonitorGroupRename)) }
                    form method="post" action=(ADMIN_MONITOR_GROUPS) {
                        (change("rename"))
                        label.label for=(["group-name-", &id].concat()) { (ui.t(Text::MonitorGroupName)) }
                        input.text-input id=(["group-name-", &id].concat()) type="text" name="name" value=(group.name) maxlength=(groups::MOST_NAME_CHARS) required;
                        (submit_button(ui, Text::MonitorGroupSaveName))
                    }
                }
                details.monitor-group-tool {
                    summary aria-label=(ui.t_with(Text::MonitorMoveGroupNamed, &group.name)) { (ui.t(Text::MonitorGroupMove)) }
                    div.monitor-group-steps {
                        form method="post" action=(ADMIN_MONITOR_GROUPS) {
                            (change("up"))
                            (secondary_button(ui, Text::MonitorGroupUp, None))
                        }
                        form method="post" action=(ADMIN_MONITOR_GROUPS) {
                            (change("down"))
                            (secondary_button(ui, Text::MonitorGroupDown, None))
                        }
                    }
                    form method="post" action=(ADMIN_MONITOR_GROUPS) {
                        (change("into"))
                        label.label for=(["group-inside-", &id].concat()) { (ui.t(Text::MonitorGroupInside)) }
                        select.text-input id=(["group-inside-", &id].concat()) name="inside" {
                            option value="" selected[group.parent.is_none()] { (ui.t(Text::MonitorGroupTop)) }
                            @for other in self.groups.iter().filter(|other| !inside.contains(&other.id)) {
                                option value=(other.id) selected[group.parent == Some(other.id)] { (groups::path(self.groups, other.id)) }
                            }
                        }
                        (submit_button(ui, Text::MonitorGroupMoveThere))
                    }
                }
                details.monitor-group-tool {
                    summary aria-label=(ui.t_with(Text::MonitorDeleteGroupNamed, &group.name)) { (ui.t(Text::MonitorDelete)) }
                    @let says = Text::MonitorGroupDeleteSays { checks: own, groups: children, into: parent.is_some() };
                    p { (ui.t_with(says, parent.as_deref().unwrap_or_default())) }
                    form method="post" action=(ADMIN_MONITOR_ORGANISE) {
                        (hidden_field("group", &id))
                        (secondary_button(ui, Text::MonitorGroupDeleteConfirm, None))
                    }
                }
            }
        }
    }
}

/// A panel's heading: the state of what is in it, its name and "7 of 8 up".
/// The count says the state in words; the mark is never the only sign.
fn heading(ui: &Ui, name: &str, checks: &[&Monitor]) -> Markup {
    let live: Vec<Option<bool>> = checks
        .iter()
        .filter(|monitor| !monitor.skip)
        .map(|monitor| monitor.up)
        .collect();
    let paused = checks.len() - live.len();
    let up = live.iter().filter(|state| **state == Some(true)).count();
    let down = uptime::groups::is_down(&live);
    let (class, word) = if down {
        ("status-down", Some(Text::UptimeDown))
    } else if up > 0 {
        ("status-up", Some(Text::UptimeUp))
    } else {
        ("status-unknown", None)
    };
    html! {
        p.monitor-group-head {
            span.monitor-state.(class) {
                @if let Some(word) = word { span.visually-hidden { (ui.t(word)) } }
            }
            strong { (name) }
            span.monitor-group-count {
                (ui.t(Text::MonitorGroupUpCount { up, of: live.len() }))
                @if paused > 0 {
                    (uptime::words::COUNT_JOIN) (ui.t_with(Text::MonitorGroupPausedCount, &paused.to_string()))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pages;

    /// Each page as its first panel and the one after its last.
    fn cut(panels: &[usize], size: usize) -> Vec<(usize, usize)> {
        pages(panels, size)
            .into_iter()
            .map(|page| (page.start, page.end))
            .collect()
    }

    #[test]
    fn a_page_holds_whole_panels_only() {
        assert_eq!(cut(&[8, 6, 20, 1, 4], 100), [(0, 5)]);
        assert_eq!(cut(&[8, 6, 20, 1, 4], 25), [(0, 2), (2, 5)]);
        assert_eq!(cut(&[60, 60], 100), [(0, 1), (1, 2)]);
        // One bigger than a page is alone on it, and empty ones ride along.
        assert_eq!(cut(&[300, 0, 5], 100), [(0, 2), (2, 3)]);
        assert_eq!(cut(&[0, 300], 100), [(0, 2)]);
        assert_eq!(cut(&[], 100), [(0, 0)]);
    }
}
