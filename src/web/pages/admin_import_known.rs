//! "Choose from a host" beside a file box on Import (2026-12-25): the files
//! an import knows by name, found below the one folder a host lets it look
//! in. Never a folder to browse. Without a script it is a page; with it
//! (`static/import-known.js`), a window over Import.

use axum::response::Response;
use ghostship_proto::import_files::{Done, FEATURE, Found, List, Why};
use jiff::tz::TimeZone;
use maud::{Markup, html};

use super::admin_import_host::{machines_for, small};
use crate::auth::TwoStepAdminSession;
use crate::imports::from_host::{Copied, Problem};
use crate::imports::from_known;
use crate::imports::known_words as words;
use crate::imports::words::SPACE;
use crate::machines::{self, Hub, Machine};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{ADMIN_IMPORT, ADMIN_IMPORT_KNOWN, answer, redirect, server_error};
use crate::web::pages::{
    admin_homepage, admin_import_beszel, admin_import_caddy, admin_imports, admin_kuma,
    machine_images,
};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, clock};

/// What a host answered.
pub(super) enum Looked {
    Files {
        files: Vec<Found>,
        /// A limit was reached, so there may be more.
        cut: bool,
        /// Ghostship may not look in some of the folders.
        shut: bool,
    },
    /// Its Ghostship can't do this yet. An older one doesn't start with a
    /// word it doesn't know, so it is never told which to add.
    Old,
    /// It doesn't allow it.
    NotAllowed,
    /// Only the word is there, or only the folder.
    NoFolder,
    NoWord,
    /// The folder there could be written to.
    Writable,
    /// It was allowed for a day, and that is over.
    RanOut,
    /// Why it couldn't be asked.
    Problem(String),
}

pub(super) struct OnHost {
    pub id: String,
    pub name: String,
    pub looked: Looked,
}

/// The link beside a file box. `what`: the import's word.
pub(super) fn button(what: &str) -> Markup {
    html! {
        p.known-open {
            span { (words::OR) }
            a.button.button-secondary href=([ADMIN_IMPORT_KNOWN, "?for=", what].concat()) data-known-files data-close=(words::CLOSE) data-busy=(words::BUSY) { (words::BUTTON) }
        }
    }
}

/// The hosts, and what the chosen one has. Which host is chosen is a radio
/// button, so it works without a script.
pub(super) fn window(ui: &Ui, what: &str, from: &str, hosts: &[OnHost], now: i64) -> Markup {
    html! {
        div.known-files {
            p.known-new { strong { (words::NEW) } (SPACE) (words::NEW_MORE) }
            @if hosts.is_empty() {
                p.known-none { (words::NO_HOSTS) }
            } @else {
                div.known-hosts role="group" aria-label=(words::HOSTS) {
                    @for (place, host) in hosts.iter().enumerate() {
                        @let id = ["known-host-", &place.to_string()].concat();
                        input.known-pick.visually-hidden type="radio" name="known-host" id=(id) checked[place == 0] autocomplete="off";
                        label.known-host for=(id) {
                            strong { (host.name) }
                            span { (short(&host.looked)) }
                        }
                        div.known-side { (side(ui, what, from, host, now)) }
                    }
                }
            }
        }
    }
}

/// Under a host's name in the list.
fn short(looked: &Looked) -> String {
    match looked {
        Looked::Files { files, .. } => words::count(files.len()),
        Looked::Old => words::SHORT_OLD.to_string(),
        Looked::NotAllowed | Looked::NoFolder | Looked::NoWord | Looked::Writable => {
            words::SHORT_NOT_ALLOWED.to_string()
        }
        Looked::RanOut => words::SHORT_RAN_OUT.to_string(),
        Looked::Problem(_) => words::SHORT_PROBLEM.to_string(),
    }
}

fn side(ui: &Ui, what: &str, from: &str, host: &OnHost, now: i64) -> Markup {
    html! {
        @match &host.looked {
            Looked::Files { files, cut, shut } => {
                h3 { (words::found_on(&host.name, from)) }
                @let notes = html! {
                    @if *cut { p.hint { (words::CUT) } }
                    @if *shut { p.hint { (words::SHUT) } }
                };
                @if files.is_empty() {
                    p.known-none { (words::NONE) }
                    (notes)
                } @else {
                    (list(ui, what, host, files, &notes, now))
                }
            }
            Looked::Old => { h3 { (words::OLD_TITLE) } p { (words::OLD) } }
            Looked::NotAllowed => {
                h3 { (words::not_allowed(&host.name)) }
                p.notice.notice-important { (words::OPENS) }
                p { (words::HOW) }
                (how(&host.id, true, true))
                p.hint { (words::ENDS) }
            }
            Looked::NoFolder => { h3 { (words::NO_FOLDER_TITLE) } p { (words::NO_FOLDER) } (how(&host.id, false, true)) }
            Looked::NoWord => { h3 { (words::NO_WORD_TITLE) } p.notice.notice-important { (words::OPENS) } p { (words::NO_WORD) } (how(&host.id, true, false)) }
            Looked::Writable => { h3 { (words::WRITABLE_TITLE) } p { (words::WRITABLE) } (how(&host.id, false, true)) }
            Looked::RanOut => { h3 { (words::RAN_OUT_TITLE) } p { (words::RAN_OUT) } }
            Looked::Problem(why) => { h3 { (words::PROBLEM_TITLE) } p { (why) } }
        }
    }
}

/// What to add on the host: the word alone, never a whole line of them, and
/// the folder.
fn how(host: &str, word: bool, folder: bool) -> Markup {
    let folder_id = ["known-folder-", host].concat();
    html! {
        ol.known-how {
            @if word { li { (words::ADD_WORD) (SPACE) code { (words::WORD) } } }
            @if folder {
                li {
                    (words::ADD_FOLDER)
                    pre.config-text #(folder_id) tabindex="0" { (words::FOLDER_LINE) }
                    p.hint { (words::PODMAN) (SPACE) (words::ONE_APP) }
                }
            }
            li { (words::START_AGAIN) }
        }
    }
}

fn list(ui: &Ui, what: &str, host: &OnHost, files: &[Found], notes: &Markup, now: i64) -> Markup {
    let zone: &TimeZone = &ui.time_zone;
    html! {
        form.known-list method="post" action=(ADMIN_IMPORT_KNOWN) {
            (hidden_field("for", what))
            (hidden_field("machine", &host.id))
            div.table-wrap {
                table {
                    thead { tr { th scope="col" { (words::FILE) } th scope="col" { (words::SIZE) } th scope="col" { (words::CHANGED) } } }
                    tbody {
                        @for (place, file) in files.iter().enumerate() {
                            tr {
                                th scope="row" {
                                    label {
                                        input type="radio" name="file" value=(file.number) required checked[place == 0 && files.len() == 1] autocomplete="off";
                                        span { (file.path) }
                                    }
                                }
                                td { (crate::web::pieces::words::bytes(file.size as f64)) }
                                td { (clock::short(file.changed, now, zone)) }
                            }
                        }
                    }
                }
            }
            (notes)
            div.known-foot {
                p.hint { (words::NEXT) }
                button.button type="submit" { (crate::imports::words::OPEN) }
            }
        }
    }
}

/// `GET /admin/import/known?for=stacks`: every host is asked, side by side.
pub async fn show(_who: TwoStepAdminSession, context: Context) -> Response {
    let Some(list) = context.query.get("for").and_then(List::from_word) else {
        return redirect(ADMIN_IMPORT);
    };
    let hub = Hub::new(context.state.db.clone());
    let mut hosts = futures_util::future::join_all(
        machines_for(&context)
            .await
            .into_iter()
            .filter(|machine| machine.paired)
            .map(|machine| look(&hub, machine, list)),
    )
    .await;
    // The ones with something to choose first.
    hosts.sort_by_key(
        |host| !matches!(&host.looked, Looked::Files { files, .. } if !files.is_empty()),
    );
    let ui = Ui::current();
    let now = crate::web::now();
    let main = html! {
        p { a href=(ADMIN_IMPORT) { (crate::imports::words::BACK) } }
        h1 { (words::TITLE) }
        section.card.part.import-from { (window(&ui, list.word(), words::from(list), &hosts, now)) }
    };
    page_titled(&ui, words::TITLE, true, main)
}

async fn look(hub: &Hub, machine: Machine, list: List) -> OnHost {
    let can = machine.features.iter().any(|word| word == FEATURE);
    let looked = if can {
        match hub.import_files_look(&machine.id, list).await {
            Ok(Done::Found { files, cut, shut }) => Looked::Files {
                files: from_known::keep(&machine.id, list, files),
                cut,
                shut,
            },
            Ok(Done::No { why }) => match why {
                Why::NotAllowed => Looked::NotAllowed,
                Why::NoWord => Looked::NoWord,
                Why::NoFolder => Looked::NoFolder,
                Why::Writable => Looked::Writable,
                Why::RanOut => Looked::RanOut,
                why => Looked::Problem(words::why(why).to_string()),
            },
            Ok(_) => Looked::Problem(words::why(Why::Other).to_string()),
            Err(answer) => Looked::Problem(machines::words::answer(&answer).1),
        }
    } else {
        Looked::Old
    };
    OnHost {
        id: machine.id,
        name: machine.name,
        looked,
    }
}

/// `POST /admin/import/known` (confirm it's you): brings the chosen file and
/// shows what is in it, as for an upload.
pub async fn bring(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "machine").to_string();
    let number = answer(&answers, "file").to_string();
    let Some(list) = List::from_word(answer(&answers, "for")) else {
        return redirect(ADMIN_IMPORT);
    };
    let back = [ADMIN_IMPORT_KNOWN, "?for=", list.word()].concat();
    let refused = |why: &str| refused(&back, why);
    if owners_machine_for_co_admin(&context, who.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return refused(crate::imports::words::HOST_NOT_YOURS);
    }
    let asked = id.clone();
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &asked))
        .await
    {
        Ok(Some(machine)) => machine,
        Ok(None) => return refused(words::why(Why::Gone)),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let Some((path, size)) = from_known::file_of(&machine.id, list, &number) else {
        return refused(words::why(Why::Gone));
    };
    // Written down before it is read, and how it went after.
    machine_images::log(&context, &who, &machine, words::log(list, &path)).await;
    let (state, from, admin, shown) = (
        context.state.clone(),
        context.from,
        who.as_admin(),
        path.clone(),
    );
    // In a task of its own: a browser that goes away takes `_waiting` with it,
    // and then the host's copy is still ended and it is written down.
    let (_waiting, left) = tokio::sync::oneshot::channel::<()>();
    let work = tokio::spawn(async move {
        let hub = Hub::new(state.db.clone());
        let fetched = from_known::fetch(
            &hub,
            state.db.data_dir(),
            &machine.id,
            list,
            &number,
            &shown,
            async {
                let _ = left.await;
            },
        )
        .await
        .map_err(|why| problem(why, list, &shown, size));
        let how = match &fetched {
            Ok(_) => words::log_done(&shown),
            Err(why) => words::log_failed(&shown, why),
        };
        machine_images::log_as(&state.db, admin, from, machine.name, how).await;
        fetched
    });
    let copied = match work.await {
        Ok(Ok(copied)) => copied,
        Ok(Err(why)) => return refused(&why),
        Err(_) => return server_error(crate::auth::AuthError::Interrupted),
    };
    // The copy is deleted when this returns.
    read(&who, &context, list, &path, &copied)
        .await
        .unwrap_or_else(|why| refused(&why))
}

/// Hands the file to the page that reads an uploaded one.
async fn read(
    who: &TwoStepAdminSession,
    context: &Context,
    list: List,
    path: &str,
    copied: &Copied,
) -> Result<Response, String> {
    let ui = Ui::current();
    let admin = who.as_admin();
    match list {
        List::Kuma => admin_kuma::read_copy(&admin, context, copied.path())
            .await
            .map_err(|why| ui.t(why).to_string()),
        List::Beszel => admin_import_beszel::found(who, context, copied.path())
            .await
            .map_err(str::to_string),
        List::Services | List::Caddy | List::Stacks | List::Alerts | List::Homelable => {
            let bytes = small(copied.path())
                .await
                .ok_or(crate::imports::words::HOST_ODD)?;
            Ok(match list {
                List::Alerts => admin_imports::alerts_found(bytes).await,
                List::Homelable => admin_imports::homelable_found(context, bytes).await,
                List::Stacks => admin_imports::stacks_file(who, context, path, bytes).await,
                List::Caddy => {
                    let text = String::from_utf8(bytes)
                        .map_err(|_| crate::imports::words::CADDY_NOT_TEXT)?;
                    admin_import_caddy::read(who, context, text, admin_import_caddy::From::File)
                        .await
                }
                _ => admin_homepage::read_copy(&admin, context, bytes)
                    .await
                    .map_err(|why| ui.t(why).to_string())?,
            })
        }
    }
}

fn problem(problem: Problem, list: List, path: &str, size: u64) -> String {
    match problem {
        Problem::Refused(Why::TooBig) | Problem::TooBig(_) => words::too_big(list, path, size),
        Problem::Refused(why) => words::why(why).to_string(),
        Problem::Host(answer) => machines::words::answer(&answer).1,
        Problem::Missing => words::why(Why::Gone).to_string(),
        Problem::Busy => words::why(Why::Changing).to_string(),
        Problem::Left => words::LEFT.to_string(),
        Problem::Odd => crate::imports::words::HOST_ODD.to_string(),
        Problem::Io(error) => {
            crate::web::log_problem(&error);
            words::why(Why::Other).to_string()
        }
    }
}

fn refused(back: &str, why: &str) -> Response {
    let main = html! {
        p { a href=(back) { (words::BACK) } }
        h1 { (words::TITLE) }
        p.notice.notice-important role="alert" { (why) }
    };
    page_titled(&Ui::current(), words::TITLE, true, main)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An invented household.
    fn made_up(now: i64) -> Vec<OnHost> {
        let file = |number: &str, path: &str, size, ago| Found {
            number: number.into(),
            path: path.into(),
            size,
            changed: now - ago,
        };
        let host = |id: &str, looked| OnHost {
            id: id.into(),
            name: id.into(),
            looked,
        };
        vec![
            host(
                "media-box",
                Looked::Files {
                    files: vec![
                        file("n1", "stacks/media/compose.yaml", 2_770, 700_000),
                        file("n2", "stacks/photos/compose.yaml", 3_580, 3_000),
                        file(
                            "n3",
                            "a-very-long-folder-name-for-one-app/and-another-one/docker-compose.yml",
                            1_900,
                            9_000_000,
                        ),
                    ],
                    cut: true,
                    shut: false,
                },
            ),
            host(
                "storage-box",
                Looked::Files {
                    files: Vec::new(),
                    cut: false,
                    shut: true,
                },
            ),
            host("attic", Looked::NotAllowed),
            host("garage", Looked::Old),
            host("shed", Looked::RanOut),
            host("cellar", Looked::NoFolder),
        ]
    }

    #[test]
    fn a_host_shows_its_files_or_says_what_is_missing() {
        let ui = Ui::current();
        let all = window(
            &ui,
            "stacks",
            words::from(List::Stacks),
            &made_up(1_000_000_000),
            1_000_000_000,
        )
        .0;
        // Asked for by its number; the path is only shown (the kind of file,
        // "stacks", is a value of its own).
        assert!(all.contains("value=\"n1\"") && !all.contains("value=\"stacks/"));
        // One host is chosen: the first.
        assert_eq!(all.matches("name=\"known-host\"").count(), 6);
        assert_eq!(all.matches(words::CUT).count(), 1);
        assert_eq!(all.matches(words::NONE).count(), 1);
        assert_eq!(all.matches(words::SHUT).count(), 1);
        // What it opens is said before the word to add.
        assert!(all.find(words::OPENS) < all.find(words::ADD_WORD));
        // The word alone, never a line with others.
        assert!(!all.contains(crate::imports::words::HOST_ALLOW_LINE));
        let old = [OnHost {
            id: "garage".into(),
            name: "garage".into(),
            looked: Looked::Old,
        }];
        let old = window(&ui, "stacks", words::from(List::Stacks), &old, 0).0;
        assert!(old.contains(words::OLD) && !old.contains(words::WORD));
    }
}
