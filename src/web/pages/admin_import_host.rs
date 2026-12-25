//! "From your server" on the Import page and on an app's own import page
//! (2026-12-17): the apps Bottleship can import from that run on a
//! paired host, each with a button. [`crate::imports::from_host`] brings the
//! file; the pages that read an uploaded one take it from there.

use axum::response::Response;
use ghostship_proto::app_files::{App, FEATURE_APP_FILES, WORD};
use maud::{Markup, html};

use crate::auth::{AdminSession, Session, TwoStepAdminSession};
use crate::imports::from_host::{self, Problem};
use crate::imports::words;
use crate::machines::{self, Hub, Machine};
use crate::web::pages::common::{ADMIN_IMPORT, ADMIN_IMPORT_HOST, answer, server_error};
use crate::web::pages::{
    admin_homepage, admin_import_caddy, admin_imports, admin_kuma, admin_machines, machine_images,
};
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field, page_titled, section_titled};
use crate::web::{Context, Posted};

/// An app found on a host.
struct There {
    machine: Machine,
    container: String,
    app: App,
}

/// Why its button isn't there, if it isn't.
fn refusal(machine: &Machine) -> Option<&'static str> {
    if !machine
        .features
        .iter()
        .any(|word| word == FEATURE_APP_FILES)
    {
        Some(words::HOST_OLD)
    } else if !machine.allowed.iter().any(|word| word == WORD) {
        Some(words::HOST_NOT_ALLOWED)
    } else {
        None
    }
}

fn found(machines: Vec<Machine>, only: Option<App>) -> Vec<There> {
    let mut found = Vec::new();
    for machine in machines.into_iter().filter(|machine| machine.paired) {
        for container in &machine.containers {
            if let Some(app) = App::of_image(&container.image)
                && only.is_none_or(|only| only == app)
            {
                found.push(There {
                    machine: machine.clone(),
                    container: container.name.clone(),
                    app,
                });
            }
        }
    }
    found
}

/// The hosts a signed-in admin may read from: a Co-Admin not the owner's own.
async fn machines_for(context: &Context) -> Vec<Machine> {
    let Some(account) = context.session.as_ref().map(Session::account_id) else {
        return Vec::new();
    };
    let read = context
        .state
        .db
        .read(move |db| {
            let co_admin = crate::auth::co_admin_name(db, account)?.is_some();
            let mut machines = Vec::new();
            for machine in machines::list(db)? {
                // The owner's own hosts are not a Co-Admin's to read from.
                if !co_admin || machines::made_by_owner(db, &machine.id)? != Some(true) {
                    machines.push(machine);
                }
            }
            Ok(machines)
        })
        .await;
    match read {
        Ok(machines) => machines,
        Err(error) => {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
            Vec::new()
        }
    }
}

fn two_step(context: &Context) -> bool {
    matches!(context.session, Some(Session::TwoStepAdmin(_)))
}

/// The part with the apps found, or nothing when there are none. On the
/// Import page Caddy isn't in it: its rows are in the Caddyfile part
/// ([`caddy_rows`]), so it is offered once (design review, 2026-12-17).
pub(super) async fn part(context: &Context, _who: &AdminSession, only: Option<App>) -> Markup {
    let found: Vec<There> = found(machines_for(context).await, only)
        .into_iter()
        .filter(|there| only.is_some() || there.app != App::Caddy)
        .collect();
    if found.is_empty() {
        return html! {};
    }
    let two_step = two_step(context);
    let ui = Ui::current();
    section_titled(
        "import-host",
        words::HOST,
        None,
        html! {
            p { (words::HOST_LEAD) }
            (crate::web::ui::how(&ui, html! { (words::HOST_HOW) }))
            (list(&ui, "import-host", &found, two_step))
        },
    )
}

/// Caddy on the hosts, for the Caddyfile part: nothing when there is none.
pub(super) async fn caddy_rows(context: &Context) -> Markup {
    let found = found(machines_for(context).await, Some(App::Caddy));
    if found.is_empty() {
        return html! {};
    }
    let ui = Ui::current();
    html! {
        p.label { (words::CADDY_ON_HOSTS) }
        (list(&ui, "import-caddy-host", &found, two_step(context)))
    }
}

/// The apps found, by host. Why a host can't be read from is said once, above
/// its apps, and each Import button is there but switched off, pointing at
/// that reason; the setting to add is in a box to copy.
fn list(ui: &Ui, prefix: &str, found: &[There], two_step: bool) -> Markup {
    let two_step_id = [prefix, "-two-step"].concat();
    let mut hosts: Vec<&Machine> = Vec::new();
    for there in found {
        if !hosts.iter().any(|host| host.id == there.machine.id) {
            hosts.push(&there.machine);
        }
    }
    html! {
        @if !two_step { p.notice.notice-important #(two_step_id) { (words::HOST_NEEDS_TWO_STEP) } }
        @for (index, host) in hosts.iter().enumerate() {
            @let why_id = [prefix, "-why-", &index.to_string()].concat();
            @let why = refusal(host);
            div.import-host {
                h3.import-host-name { (host.name) }
                @if let Some(why) = why {
                    div.import-host-why #(why_id) {
                        p.hint { (why) }
                        @if why == words::HOST_NOT_ALLOWED {
                            @let line_id = [prefix, "-line-", &index.to_string()].concat();
                            pre.config-text.allow-line #(line_id) tabindex="0" { (allow_markup(host)) }
                            button.button.button-secondary type="button" data-copy=(line_id)
                                data-copied=(ui.t(Text::CopiedNotice)) hidden { (ui.t(Text::CopyButton)) }
                        }
                    }
                }
                ul.import-hosts {
                    @for there in found.iter().filter(|there| there.machine.id == host.id) {
                        @let blocked = if why.is_some() { Some(why_id.as_str()) } else if two_step { None } else { Some(two_step_id.as_str()) };
                        (row(there, blocked))
                    }
                }
            }
        }
    }
}

/// The host's own permissions with the one this needs added, as its line.
fn allow_line(host: &Machine) -> String {
    let mut words: Vec<&str> = host
        .allowed
        .iter()
        .map(String::as_str)
        .filter(|word| *word != WORD)
        .collect();
    words.push(WORD);
    [words::HOST_ALLOW_LINE, &words.join(",")].concat()
}

/// The line, with a place to break after each comma and nowhere else
/// (testbench, 2026-12-17: it broke inside "app_files"). Copying it gives
/// the plain line: `<wbr>` adds no text.
fn allow_markup(host: &Machine) -> Markup {
    let line = allow_line(host);
    let parts: Vec<&str> = line.split_inclusive(',').collect();
    html! { @for part in parts { (part) wbr; } }
}

/// One app; `blocked`: the id of the reason its button is switched off.
fn row(there: &There, blocked: Option<&str>) -> Markup {
    let host = &there.machine.name;
    html! {
        li {
            div {
                strong { (words::host_app(there.app)) } (words::COLON) (words::host_app_brings(there.app))
                p.hint { code { (there.container) } }
            }
            form method="post" action=(ADMIN_IMPORT_HOST) {
                (hidden_field("machine", &there.machine.id))
                (hidden_field("container", &there.container))
                (hidden_field("app", there.app.word()))
                button.button type="submit" disabled[blocked.is_some()] aria-describedby=[blocked] {
                    (words::HOST_IMPORT)
                    span.visually-hidden { (words::host_import_one(there.app, host)) }
                }
            }
        }
    }
}

fn refused(why: &str) -> Response {
    let main = html! {
        p { a href=(ADMIN_IMPORT) { (words::BACK) } }
        h1 { (words::HOST_TITLE) }
        p.notice.notice-important role="alert" { (why) }
    };
    page_titled(&Ui::current(), words::HOST_TITLE, true, main)
}

/// `POST /admin/import/from-host`: brings the file and shows what is in it.
pub async fn bring(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "machine").to_string();
    let name = answer(&answers, "container").to_string();
    let Some(app) = App::from_word(answer(&answers, "app")) else {
        return refused(words::HOST_GONE);
    };
    if admin_machines::owners_machine_for_co_admin(&context, who.account_id(), &id)
        .await
        .unwrap_or(true)
    {
        return refused(words::HOST_NOT_YOURS);
    }
    let machine = match context
        .state
        .db
        .read(move |db| machines::get(db, &id))
        .await
    {
        Ok(Some(machine)) => machine,
        Ok(None) => return refused(words::HOST_GONE),
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
    };
    let there = machine
        .containers
        .iter()
        .any(|container| container.name == name && App::of_image(&container.image) == Some(app));
    if !there {
        return refused(words::HOST_GONE);
    }
    if let Some(why) = refusal(&machine) {
        if why == words::HOST_NOT_ALLOWED {
            let main = html! {
                p { a href=(ADMIN_IMPORT) { (words::BACK) } }
                h1 { (words::HOST_TITLE) }
                p.notice.notice-important role="alert" { (why) }
                pre.config-text.allow-line tabindex="0" { (allow_markup(&machine)) }
            };
            return page_titled(&Ui::current(), words::HOST_TITLE, true, main);
        }
        return refused(why);
    }
    // Written down before it is read, whatever comes of it.
    machine_images::log(&context, &who, &machine, words::log_host(app, &name)).await;
    let hub = Hub::new(context.state.db.clone());
    let data = context.state.db.data_dir();
    let copied = match from_host::fetch(&hub, data, &machine.id, &name, app).await {
        Ok(copied) => copied,
        Err(Problem::Host(answer)) => return refused(&machines::words::answer(&answer).1),
        Err(Problem::Missing) => return refused(words::HOST_MISSING),
        Err(Problem::Busy) => return refused(words::HOST_BUSY),
        Err(Problem::Odd) => return refused(words::HOST_ODD),
        Err(Problem::Io(error)) => {
            crate::web::log_problem(&error);
            return refused(words::HOST_ODD);
        }
    };
    let ui = Ui::current();
    let admin = who.as_admin();
    // The copy is deleted when this returns.
    match app {
        App::Portainer => admin_imports::stacks_copy(&who, &context, copied.archive()).await,
        App::UptimeKuma => admin_kuma::read_copy(&admin, &context, copied.path())
            .await
            .unwrap_or_else(|why| refused(&ui.t(why))),
        App::Homarr | App::Homepage | App::Dozzle | App::Caddy => {
            let Some(bytes) = small(copied.path()).await else {
                return refused(words::HOST_ODD);
            };
            match app {
                App::Dozzle => admin_imports::alerts_found(bytes).await,
                App::Caddy => match String::from_utf8(bytes) {
                    Ok(text) => admin_import_caddy::read(&who, &context, text, false).await,
                    Err(_) => refused(words::CADDY_NOT_TEXT),
                },
                _ => admin_homepage::read_copy(&admin, &context, bytes)
                    .await
                    .unwrap_or_else(|why| refused(&ui.t(why))),
            }
        }
    }
}

/// A copy small enough for memory: no bigger than an upload may be.
async fn small(path: std::path::PathBuf) -> Option<Vec<u8>> {
    let most = crate::homepage::homarr_db::MAX_BYTES as u64;
    let size = tokio::fs::metadata(&path).await.ok()?.len();
    if size > most {
        return None;
    }
    tokio::fs::read(path).await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(features: &[&str], allowed: &[&str], images: &[&str]) -> Machine {
        let words = |words: &[&str]| words.iter().map(|word| (*word).to_string()).collect();
        Machine {
            id: "m".into(),
            name: "attic".into(),
            paired: true,
            hostname: String::new(),
            version: String::new(),
            os: String::new(),
            arch: String::new(),
            allowed: words(allowed),
            made_at: 0,
            paired_at: None,
            last_seen: None,
            containers: images
                .iter()
                .map(|image| ghostship_proto::Container {
                    oom_killed: false,
                    name: "it".into(),
                    image: (*image).into(),
                    state: "running".into(),
                    status: String::new(),
                    health: None,
                    ports: Vec::new(),
                    protected: false,
                    labels: Vec::new(),
                })
                .collect(),
            containers_at: None,
            containers_problem: None,
            containers_problem_facts: None,
            unlocked_until: None,
            watcher: false,
            reach: String::new(),
            features: words(features),
        }
    }

    #[test]
    fn apps_are_offered_where_they_run_and_say_what_is_missing() {
        let ready = machine(
            &[FEATURE_APP_FILES],
            &["containers", WORD],
            &["louislam/uptime-kuma:2", "nginx", "amir20/dozzle"],
        );
        let shown = |machine: &Machine, only| found(vec![machine.clone()], only);
        assert_eq!(shown(&ready, None).len(), 2);
        let kuma = shown(&ready, Some(App::UptimeKuma));
        assert_eq!(kuma.len(), 1);
        let ui = Ui::current();
        let ready_list = list(&ui, "t", &kuma, true).0;
        assert!(ready_list.contains("value=\"uptime_kuma\"") && !ready_list.contains("disabled"));
        // Without two-factor, or when the host doesn't allow it, the button is
        // there but switched off, and says why once for the host.
        let no_two_step = list(&ui, "t", &kuma, false).0;
        assert!(
            no_two_step.contains("disabled")
                && no_two_step.contains("aria-describedby=\"t-two-step\"")
        );
        let shut = machine(
            &[FEATURE_APP_FILES],
            &["containers"],
            &["louislam/uptime-kuma", "ghcr.io/gethomepage/homepage"],
        );
        let shut = list(&ui, "t", &shown(&shut, None), true).0;
        assert!(
            shut.contains("disabled")
                && shut.contains(&[words::HOST_ALLOW_LINE, "containers,<wbr>app_files"].concat())
        );
        assert_eq!(shut.matches(words::HOST_NOT_ALLOWED).count(), 1);
        let old = machine(&[], &["containers"], &["louislam/uptime-kuma"]);
        assert!(
            list(&ui, "t", &shown(&old, None), true)
                .0
                .contains(words::HOST_OLD)
        );
        let mut unpaired = ready;
        unpaired.paired = false;
        assert!(shown(&unpaired, None).is_empty());
    }
}
