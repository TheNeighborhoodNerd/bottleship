//! "What is changing": every container with a newer image, grouped by
//! image, with what the image says about the new version, its release notes,
//! a data warning and a tick box for each container. Updating is the same
//! run as "With selected, Update".

use std::sync::Arc;
use std::time::Duration;

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AccountId, AuthError, TwoStepAdminSession};
use crate::machines::bulk::MAX_PICKS;
use crate::machines::notes::{self, Notes, Release};
use crate::machines::updates::{self, UpdateRow};
use crate::machines::{self, words};
use crate::web::Context;
use crate::web::assets::CHANGES_SCRIPT_PATH;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINES_BULK, CONTAINERS, CONTAINERS_CHANGES, next_page, server_error,
};
use crate::web::pages::containers_section::{self, Part};
use crate::web::ui::{NEW_TAB_REL, Ui, hidden_field, page_titled};

/// The longest the page waits for release notes.
const PAGE_WAIT: Duration = Duration::from_secs(8);

/// Where one project's release notes have got to.
enum Read {
    /// Still being read, or left for the next look.
    NotYet,
    Failed,
    Got(Arc<Vec<Release>>),
}

/// One container with a newer image.
struct Item {
    row: UpdateRow,
    /// Why it can't be updated from here, if it can't.
    why: Option<String>,
}

/// The containers that would move to the same new image.
struct Group {
    image: String,
    items: Vec<Item>,
}

impl Group {
    /// The container's name when they all share it, else the image's.
    fn title(&self) -> &str {
        match self.items.first() {
            Some(first)
                if self
                    .items
                    .iter()
                    .all(|item| item.row.container == first.row.container) =>
            {
                &first.row.container
            }
            _ => short_image(&self.image),
        }
    }

    /// The first value any of them reported.
    fn told<'a>(&'a self, of: impl Fn(&'a UpdateRow) -> Option<&'a str>) -> Option<&'a str> {
        self.items.iter().find_map(|item| of(&item.row))
    }

    fn volumes(&self) -> Vec<&str> {
        let mut found: Vec<&str> = self
            .items
            .iter()
            .flat_map(|item| item.row.volumes.iter().map(String::as_str))
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// An image without its registry, tag and digest.
fn short_image(image: &str) -> &str {
    let name = image.rsplit('/').next().unwrap_or(image);
    name.split(['@', ':']).next().unwrap_or(name)
}

/// Rows with the same image going from and to the same versions, in title
/// order.
fn group(items: Vec<Item>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for item in items {
        match groups.iter_mut().find(|group| {
            group.image == item.row.image
                && group.items.first().is_some_and(|first| {
                    first.row.change.will == item.row.change.will
                        && first.row.change.have == item.row.change.have
                })
        }) {
            Some(group) => group.items.push(item),
            None => groups.push(Group {
                image: item.row.image.clone(),
                items: vec![item],
            }),
        }
    }
    groups.sort_by_cached_key(|group| group.title().to_lowercase());
    groups
}

/// Where a container's line is on this page.
pub fn anchor(machine: &str, container: &str) -> String {
    ["c-", machine, "-", container].concat()
}

/// Why a listed container gets no tick: it isn't this admin's to update, it
/// can't be updated from here, or its host isn't connected.
fn why_no_tick(row: &UpdateRow, locked: bool, connected: bool) -> Option<String> {
    if locked {
        Some(words::LOGS_OWNER_ONLY.to_string())
    } else if row.can_update && words::container_name_ok(&row.container) {
        updates::held_now(row, connected)
    } else {
        Some(
            row.why_not
                .clone()
                .unwrap_or_else(|| words::CHANGES_NOT_CHECKED.to_string()),
        )
    }
}

/// The containers with a newer image on machines that still allow updating,
/// or on the one host named.
async fn items(
    context: &Context,
    account: AccountId,
    host: Option<&str>,
) -> Result<Vec<Item>, AuthError> {
    let (rows, list) = context
        .state
        .db
        .read(|db| Ok((updates::all(db)?, machines::list(db)?)))
        .await
        .map_err(AuthError::Db)?;
    let mut owners: Vec<(String, bool)> = Vec::new();
    let mut found = Vec::new();
    let hub = machines::Hub::new(context.state.db.clone());
    for row in rows {
        let allowed = list.iter().any(|machine| {
            machine.id == row.machine_id
                && machine.paired
                && machine.allowed.iter().any(|word| word == "update")
        });
        if !allowed
            || row.state != ghostship_proto::updates::UpdateState::Newer
            || host.is_some_and(|id| id != row.machine_id)
        {
            continue;
        }
        let locked = match owners.iter().find(|(id, _)| *id == row.machine_id) {
            Some((_, locked)) => *locked,
            None => {
                let locked = owners_machine_for_co_admin(context, account, &row.machine_id)
                    .await
                    .unwrap_or(true);
                owners.push((row.machine_id.clone(), locked));
                locked
            }
        };
        let why = why_no_tick(&row, locked, hub.is_connected(&row.machine_id));
        found.push(Item { row, why });
    }
    Ok(found)
}

/// The host a project address leads to.
fn host_of(address: &str) -> &str {
    let rest = address.strip_prefix("https://").unwrap_or(address);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

fn release_notes(project: Option<&str>, read: Option<&Read>, group: &Group) -> Markup {
    let all = project.and_then(notes::all_releases);
    let releases = match read {
        Some(Read::Got(releases)) => Some(releases.as_slice()),
        _ => None,
    };
    let found: Option<Notes> = releases.and_then(|releases| {
        notes::pick(
            releases,
            group.told(|row| row.change.have.as_deref()),
            group.told(|row| row.change.will.as_deref()),
        )
    });
    html! {
        @match &found {
            Some(found) => {
                @if !found.matched { p.muted { (words::CHANGES_OTHER_VERSION) } }
                @for release in &found.releases {
                    h3 {
                        (release.tag)
                        @if let Some(day) = &release.day { (words::SPACE) span.muted { (day) } }
                    }
                    @if !release.lines.is_empty() {
                        ul { @for line in &release.lines { li { (line) } } }
                    }
                }
            }
            None => p.muted {
                @if matches!(read, Some(Read::Failed)) && all.is_some() { (words::CHANGES_NOTES_FAILED) }
                @else if all.is_some() && releases.is_none() { (words::CHANGES_NOTES_UNREAD) }
                @else if all.is_none() && project.is_some() { (words::CHANGES_NOTES_ELSEWHERE) }
                @else { (words::CHANGES_NO_NOTES) }
            },
        }
        @if let Some(all) = &all {
            p { a href=(all) rel=(NEW_TAB_REL) target="_blank" { (words::CHANGES_ALL_NOTES) } }
        } @else if let Some(project) = project {
            p { a href=(project) rel=(NEW_TAB_REL) target="_blank" { (words::changes_project(host_of(project))) } }
        }
    }
}

/// One image's card. `left` counts down the tick boxes that start ticked.
fn card(group: &Group, read: Option<&Read>, left: &mut usize) -> Markup {
    let have = group.told(|row| row.change.have.as_deref());
    let will = group.told(|row| row.change.will.as_deref());
    let built = group.told(|row| row.change.built.as_deref());
    let project = group.told(|row| row.change.project.as_deref());
    let volumes = group.volumes();
    let one_name = group
        .items
        .iter()
        .all(|item| item.row.container == group.title());
    let ticked: Vec<bool> = group
        .items
        .iter()
        .map(|item| {
            let tick = item.why.is_none() && *left > 0;
            if tick {
                *left -= 1;
            }
            tick
        })
        .collect();
    html! {
        section.ct-box.change-card {
            h2 {
                (group.title())
                (words::SPACE)
                span.change-version {
                    @match (have, will) {
                        (Some(have), Some(will)) if have != will => (words::changes_versions(have, will)),
                        (_, Some(will)) if have.is_none() => (will),
                        _ => (words::CHANGES_NEWER_IMAGE),
                    }
                }
            }
            p.muted {
                code { (group.image) }
                @if let Some(day) = built { (words::SPACE) (words::changes_built(day)) }
            }
            ul.change-picks {
                @for (item, ticked) in group.items.iter().zip(&ticked) {
                    @let row = &item.row;
                    @let name = if one_name {
                        row.machine_name.clone()
                    } else {
                        words::changes_item(&row.container, &row.machine_name)
                    };
                    li id=(anchor(&row.machine_id, &row.container)) {
                        @match &item.why {
                            None => label {
                                input type="checkbox" name="pick" data-change-pick
                                    value=([row.machine_id.as_str(), "/", &row.container].concat())
                                    checked[*ticked];
                                (words::SPACE) (name)
                            },
                            Some(why) => span.muted { (words::changes_cant(&name, why)) },
                        }
                    }
                }
            }
            (release_notes(project, read, group))
            @if !volumes.is_empty() {
                p.update-warning { (words::update_volumes_warning(&volumes.join(words::COMMA))) }
            }
        }
    }
}

/// The address of this page for one host or all, remembering the list it
/// was opened from.
pub fn address(host: Option<&str>, list: &str) -> String {
    use crate::web::form::percent_encode;
    let mut address = [CONTAINERS_CHANGES, "?list=", &percent_encode(list)].concat();
    if let Some(host) = host {
        address.push_str("&host=");
        address.push_str(&percent_encode(host));
    }
    address
}

/// `GET /containers/changes`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let admin = who.as_admin();
    let host = context.query.get("host");
    let found = match items(&context, admin.account_id(), host).await {
        Ok(found) => found,
        Err(error) => return server_error(error),
    };
    // #683: said before Update is pressed, for each host shown here.
    let listed: Vec<String> = found
        .iter()
        .map(|item| item.row.machine_id.clone())
        .collect();
    let blocked = match context
        .state
        .db
        .read(move |db| {
            let mut all = machines::list(db)?;
            all.retain(|machine| machine.bus_blocked() && listed.contains(&machine.id));
            Ok(all)
        })
        .await
    {
        Ok(all) => all,
        Err(error) => return server_error(AuthError::Db(error)),
    };
    let newer = found.len();
    let can = found.iter().filter(|item| item.why.is_none()).count();
    let groups = group(found);

    // Each project asked once, all at the same time.
    let mut projects: Vec<&str> = groups
        .iter()
        .filter_map(|group| group.told(|row| row.change.project.as_deref()))
        .filter(|project| notes::repository(project).is_some())
        .collect();
    projects.sort_unstable();
    projects.dedup();

    // Read apart from the page: a slow answer is kept for the next look.
    // Only so many are asked at once; those already kept don't count, so
    // opening the page again reads the rest.
    let now = crate::web::now();
    let mut fresh = 0;
    let asked: Vec<_> = projects
        .iter()
        .map(|project| {
            // While GitHub is left alone none waits for a later turn: each
            // one not kept couldn't be read.
            if !notes::kept(project, now) && !notes::paused(now) {
                fresh += 1;
                if fresh > notes::MAX_PROJECTS {
                    return None;
                }
            }
            let project = (*project).to_string();
            Some(tokio::spawn(
                async move { notes::releases(&project, now).await },
            ))
        })
        .collect();
    let until = tokio::time::Instant::now() + PAGE_WAIT;
    let mut answers: Vec<Read> = Vec::with_capacity(asked.len());
    for task in asked {
        let answer = match task {
            Some(task) => match tokio::time::timeout_at(until, task).await {
                Ok(Ok(Some(releases))) => Read::Got(releases),
                Ok(Ok(None)) => Read::Failed,
                _ => Read::NotYet,
            },
            None => Read::NotYet,
        };
        answers.push(answer);
    }

    // The list this was opened from, with its filters; else the host's.
    let list = context
        .query
        .get("list")
        .and_then(next_page)
        .filter(|list| list.split('?').next() == Some(CONTAINERS))
        .unwrap_or_else(|| containers_section::address(Part::Containers, host));
    let said = context.query.get("answer").and_then(machines::take_answer);
    let ui = Ui::current();
    let mut left = MAX_PICKS;
    let cards: Vec<Markup> = groups
        .iter()
        .map(|group| {
            let read = group
                .told(|row| row.change.project.as_deref())
                .and_then(|project| projects.iter().position(|one| *one == project))
                .and_then(|at| answers.get(at));
            card(group, read, &mut left)
        })
        .collect();
    let first = can.min(MAX_PICKS);
    let main = html! {
        div.changes-page {
            h1 { (words::CHANGES_TITLE) }
            @if let Some((ok, said)) = &said {
                @if *ok { p.notice role="status" { (said) } } @else { p.notice.notice-important role="status" { (said) } }
            }
            @if newer == 0 {
                p { (words::CHANGES_NONE) }
                p { a href=(list) { (words::CHANGES_BACK) } }
            } @else {
                p.lead { (words::changes_intro(newer, can)) }
                @for machine in &blocked { (crate::web::pages::machines_cards::apparmor_before_update(machine)) }
                @if can > MAX_PICKS { p.notice role="status" { (words::CHANGES_AT_MOST) } }
                form method="post" action=(ADMIN_MACHINES_BULK) {
                    (hidden_field("back", &address(host, &list)))
                    (hidden_field("list", &list))
                    (hidden_field("action", "update"))
                    @for card in &cards { (card) }
                    div.changes-foot {
                        @if can > 0 {
                            button.button.button-secondary type="submit" data-change-go
                                data-one=(words::changes_update(1))
                                data-many=(words::CHANGES_UPDATE_MANY) {
                                (words::changes_update(first))
                            }
                        }
                        a href=(list) { (words::CHANGES_BACK) }
                        @if can > 0 { span.muted { (words::CHANGES_PUT_BACK) } }
                    }
                }
                script src=(CHANGES_SCRIPT_PATH) defer {}
            }
        }
    };
    page_titled(&ui, words::CHANGES_TITLE, false, main)
}

#[cfg(test)]
#[path = "../machines_changes_tests.rs"]
mod tests;
