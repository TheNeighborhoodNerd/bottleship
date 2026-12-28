//! The words of the Import page's parts for stacks, container alerts and
//! device names. Many carry a name from the file, which `Text` can't. This
//! is the one page that names the other apps.

pub const OPEN: &str = "Read the file";
pub const NO_FILE: &str = "Choose a file first.";
pub const BACK: &str = "Back to Import";

pub const STACKS: &str = "Stacks from Portainer";
pub const STACKS_LEAD: &str = "Upload Portainer's backup, or one stack's compose file. Each stack opens in the stack editor, where you look it over before anything runs.";
pub const STACKS_HOW: &str = "The backup: in Portainer, Settings → General → Back up Portainer, without a password. It holds every stack made in Portainer itself, with its variables. One stack: open it in Portainer, Editor, and save the text as a .yml file. On a host with Podman the compose file is converted to quadlets. Portainer's users, registries, keys and database are never read, and the file isn't kept.";
pub const STACKS_FILE: &str = "Portainer's backup or a compose file";
pub const STACKS_FILE_HINT: &str = "A .tar.gz of up to 64 MB, or a .yml file.";
pub const STACKS_TITLE: &str = "Stacks found";
pub const STACKS_INTRO: &str = "Nothing is written or started yet. Give each stack you want a name and a host, then open it in the editor.";
pub const STACKS_NO_HOST: &str = "None of your hosts lets Bottleship write stacks. Turn that on for a host first (Hosts, the host's page), then upload the file again.";
pub const STACKS_STOP_OLD: &str =
    "Stop the stack in Portainer before you start it here: two copies can't use the same ports.";
pub const STACK_NAME: &str = "Stack name";
pub const STACK_HOST: &str = "Host";
pub const STACK_VARIABLES: &str = "Variables (.env)";
pub const STACK_VARIABLES_HINT: &str =
    "One NAME=value on each line. Passwords in here are shown as they are.";
pub const STACK_TEXT: &str = "The compose file";
pub const STACK_OPEN: &str = "Open in the editor";
pub const STACK_TOO_BIG: &str =
    "This file is longer than a stack's files may be, so it can't be brought over.";
pub const STACKS_NOT_READ: &str = "That isn't a Portainer backup or a compose file.";
pub const STACKS_LOCKED: &str = "That backup has a password, or isn't a Portainer backup. Make one without a password and upload that.";
pub const STACKS_NONE: &str =
    "That backup holds no compose files. Stacks made outside Portainer, or from Git, aren't in it.";
pub const STACK_REFUSED_HINT: &str =
    "Change the compose file or its variables below and try again.";
pub const STACK_NAME_TAKEN: &str =
    "That host already has a stack with this name. Choose another name.";

pub const ALERTS: &str = "Container alerts from Dozzle";
pub const ALERTS_LEAD: &str = "Upload Dozzle's notifications.yml to bring its alerts over.";
pub const ALERTS_HOW: &str = "The file is in Dozzle's data folder (/data/notifications.yml in its container). You see what each alert becomes and tick the ones to keep. Where Dozzle sent them isn't brought over: choose that in Settings, Alerts. Dozzle's users and passwords aren't in this file. The file isn't kept.";
pub const ALERTS_FILE: &str = "Dozzle's notifications.yml";
pub const ALERTS_TITLE: &str = "Alerts found";
pub const ALERTS_INTRO: &str = "Untick the ones you don't want. Nothing is saved yet.";
pub const ALERTS_PAUSED: &str = "Paused in Dozzle, so it starts paused here.";
pub const ALERTS_LEFT_OUT: &str = "Can't be brought over";
pub const ALERTS_LEFT_OUT_HINT: &str = "Make these by hand on the container alerts page.";
pub const ALERTS_ADD: &str = "Add these alerts";
pub const ALERTS_NOT_READ: &str = "That isn't Dozzle's notifications.yml.";
pub const ALERTS_NONE: &str = "That file has no alerts in it.";
pub const ALERTS_NONE_TICKED: &str = "No alert was ticked, so nothing was added.";
pub const WHICH_CONTAINERS: &str =
    "Bottleship has no choice of containers that matches this one's.";
pub const WHICH_LINES: &str = "Bottleship has no choice of log lines that matches this one's.";
pub const WHICH_USAGE: &str = "Bottleship has no usage limit that matches this one's.";
pub const WHICH_EVENTS: &str = "Bottleship has no choice of events that matches this one's.";

pub const DEVICES: &str = "Device names from Scanopy";
pub const DEVICES_LEAD: &str =
    "Upload Scanopy's list of hosts to give your devices on Network the names you gave them there.";
pub const DEVICES_HOW: &str = "While signed in to Scanopy, open its address followed by /api/v1/hosts?limit=0 and save the page. A device is matched by its hardware address, or else by its IP address. A name you gave a device in Bottleship always stays. The file isn't kept.";
pub const DEVICES_FILE: &str = "Scanopy's list of hosts";
pub const DEVICES_FILE_HINT: &str = "The saved page, a .json file.";
pub const DEVICES_TITLE: &str = "Device names found";
pub const DEVICES_INTRO: &str = "Untick the ones you don't want. Nothing is saved yet.";
pub const DEVICES_ADD: &str = "Use these names";
pub const DEVICES_NOT_READ: &str = "That isn't Scanopy's list of hosts.";
pub const DEVICES_NONE: &str = "Nothing to bring over: no named host in the file is a device on Network that still needs a name.";
pub const DEVICE_COLUMN: &str = "Device";
pub const DEVICE_NOW: &str = "Name now";
pub const DEVICE_NEW: &str = "New name";
pub const DEVICE_KEEP: &str = "Bring over";

pub fn use_name(name: &str) -> String {
    format!("Bring over {name}")
}

pub fn stack_heading(from: &str) -> String {
    format!("Stack {from}")
}

pub fn services(names: &[String]) -> String {
    format!("Services: {}", names.join(", "))
}

pub fn alerts_added(count: usize) -> String {
    match count {
        1 => "1 alert added.".to_owned(),
        _ => format!("{count} alerts added."),
    }
}

pub fn alert_not_added(name: &str, why: &str) -> String {
    format!("{name}: {why}")
}

pub fn devices_kept(count: usize) -> String {
    match count {
        1 => "1 device already has a name here, which stays.".to_owned(),
        _ => format!("{count} devices already have a name here, which stays."),
    }
}

pub fn devices_missing(count: usize) -> String {
    match count {
        1 => "1 named host in the file isn't on Network.".to_owned(),
        _ => format!("{count} named hosts in the file aren't on Network."),
    }
}

pub fn devices_more(most: usize) -> String {
    format!("Only the first {most} are shown. Upload the file again afterwards for the rest.")
}

pub fn log_devices(count: usize) -> String {
    let names = if count == 1 { "name" } else { "names" };
    format!("{count} device {names} brought over from Scanopy")
}

pub const CADDY: &str = "Your Caddyfile";
pub const CADDY_LEAD: &str =
    "Bring in the apps your Caddyfile already sends visitors to, with their addresses and icons.";
pub const CADDY_HOW: &str = "You see every site first and choose which to add. Only addresses are read: passwords and keys in the file are never shown or kept, and your Caddyfile stays as it is. Afterwards you can switch apps from Organizr's sign-in to Bottleship's.";
pub const CADDY_HERE: &str = "Read the one on this server";
/// The same card on Settings → Proxy, and the button beside the Caddyfile
/// editor (2026-12-17: looked for it on the Proxy page first).
pub const CADDY_IMPORT: &str = "Import your Caddyfile";
/// Above the Caddy containers found on hosts, in the Caddyfile part.
pub const CADDY_ON_HOSTS: &str = "Or read it from Caddy on a host";
pub const CADDY_OTHER: &str = "Use another Caddyfile";
pub const CADDY_FILE: &str = "Choose a Caddyfile";
pub const CADDY_TEXT: &str = "Or paste it here";
pub const CADDY_TEXT_BUTTON: &str = "Read this text";
pub const CADDY_TITLE: &str = "Sites in your Caddyfile";
pub const CADDY_INTRO: &str = "Untick what you don't want. Nothing changes until you press Add ticked apps, and your Caddyfile stays as it is.";
pub const CADDY_TOO_BIG: &str = "That file is longer than 1 MB, which is too long for a Caddyfile.";
pub const CADDY_BROKEN: &str =
    "That file's brackets don't match, so Bottleship can't tell its sites apart.";
pub const CADDY_NOT_ONE: &str =
    "Bottleship found no sites in that. Choose the file called Caddyfile, usually in /etc/caddy.";
pub const CADDY_NOT_TEXT: &str = "That isn't a text file.";
pub const CADDY_NONE_HERE: &str = "Bottleship can't read a Caddyfile on this server. The Proxy page says where it looks. Or choose the file below.";
pub const CADDY_NOTHING_TICKED: &str = "Tick at least one app.";
pub const CADDY_NOTHING_USABLE: &str = "None of the sites in this file can be added.";
pub const CADDY_INTO: &str = "Add them to";
pub const CADDY_MENU: &str = "The menu";
pub const CADDY_NEW_DASHBOARD: &str = "A new dashboard";
pub const CADDY_NEW_DASHBOARD_NAME: &str = "My apps";
pub const CADDY_ADD: &str = "Add ticked apps";
pub const CADDY_TICK_ALL: &str = "Tick all";
pub const CADDY_UNTICK_ALL: &str = "Untick all";
pub const CADDY_COLUMNS: [&str; 6] = [
    "Add",
    "App",
    "Address",
    "Goes to",
    "Sign-in now",
    "Who may open it",
];
pub const CADDY_FILES: &str = "Files on the server";
pub const CADDY_LOOKS_MAIN: &str =
    "Looks like a main address. Add it as a site instead. You can still tick it.";
pub const CADDY_WHO_HINT: &str = "Who may open it counts for an app behind Bottleship's sign-in. Any other app just stays out of sight for everyone else: whoever knows its address can still open it. You can change that on the next page.";
pub const CADDY_ICONS_OFF: &str =
    "Downloading icons is switched off in Settings, General, so the apps go in without one.";
/// Under the list, when icons were matched, or when none were.
pub const CADDY_ICONS_MATCHED: &str = "Icons were matched by each app's name, the name it is reached by inside, or its usual port, and go in with their apps. You can change any icon later in the app's settings.";
pub const CADDY_ICONS_NONE: &str =
    "No icons matched these apps. You can add them later in each app's settings.";
pub const CADDY_WHO_KEEP: &str = "As it is now";
pub const CADDY_WHO_SIGNED_IN: &str = "Signed-in users";
pub const CADDY_WHO_POWER: &str = "Power Users and up";
pub const CADDY_WHO_SUPER: &str = "Super Users and up";
pub const CADDY_WHO_ADMINS: &str = "Admins only";
pub const CADDY_LEFT: &str = "Not read";
pub const CADDY_LEFT_INTRO: &str =
    "These aren't in the list above. They stay in your Caddyfile and keep working.";
pub const CADDY_DONE_NONE: &str = "No apps were added";
pub const CADDY_NOT_ADDED: &str =
    "Not added, because a website or another site here already uses the address:";
pub const CADDY_ARRANGE: &str = "Arrange the menu";
pub const CADDY_OPEN_DASHBOARD: &str = "Open the dashboard";
pub const CADDY_DASHBOARD_FAILED: &str = "The apps were added to Bottleship, but not to the dashboard. Try again, or add them by hand on the dashboard.";
pub const CADDY_OFFLINE: &str =
    "Bottleship isn't online yet, so the menu doesn't show these apps. They appear once it is.";
pub const CADDY_SWITCH: &str = "Use Bottleship's sign-in";
pub const CADDY_SWITCH_INTRO: &str = "Ticked apps get Bottleship's sign-in in front of them. Apps that use Organizr's are ticked. Apps with no sign-in in Caddy are open to anyone with the address: fine if they have their own login, else tick them.";
/// No "After" column: every row would say the same, Bottleship's sign-in;
/// the heading above says it once (design review, 2026-12-17).
pub const CADDY_SWITCH_COLUMNS: [&str; 3] = ["Switch", "App", "Sign-in now"];
pub const CADDY_SWITCH_BUTTON: &str = "Show the changes";
pub const CADDY_SWITCH_HINT: &str = "You see every changed line before it is saved. Caddy checks the new file first, and the old one is kept, so you can go back.";
pub const CADDY_SWITCH_MANY: &str = "The first 50 are here. Import again for the rest.";
pub const CADDY_BY_HAND: &str = "Change these by hand";
pub const CADDY_BY_HAND_INTRO: &str = "Their sign-in is shared with other apps, or written in a way Bottleship won't change by itself. In each app's own block, put this line in place of the old sign-in:";
pub const CADDY_EDIT_OFF: &str = "Bottleship may not change your Caddyfile, so switch the sign-in by hand, or turn that on first (Settings, Proxy). In each app's block, put this line in place of Organizr's:";
pub const CADDY_OTHER_FILE: &str = "You read another Caddyfile than the one on this server, so Bottleship can't change it. In each app's block, put this line in place of Organizr's:";

pub fn caddy_sign_in(sign_in: crate::caddy::bring::SignIn) -> &'static str {
    use crate::caddy::bring::SignIn;
    match sign_in {
        SignIn::None => "None in Caddy",
        SignIn::Bottleship => "Bottleship",
        SignIn::Organizr(_) => "Organizr",
        SignIn::Authelia => "Authelia",
        SignIn::Authentik => "Authentik",
        SignIn::Password => "A password in Caddy",
        SignIn::Other => "Another service",
        SignIn::Unknown => "Can't tell: it's in another file",
    }
}

pub fn caddy_why(why: crate::caddy::bring::Why) -> &'static str {
    use crate::caddy::bring::Why;
    match why {
        Why::Wildcard => "a wildcard with no app of its own",
        Why::Variable => "its address is a variable",
        Why::NotAName => "not a web address Bottleship can use",
        Why::NoApp => "no app, only a redirect or an answer",
        Why::OtherFile => "in another file, which you can import too",
        Why::TooMany => "there are more sites than Bottleship reads at once",
        Why::Pattern => "a pattern of names, not one address",
        Why::Rule => "its rule is written in a way Bottleship can't read",
        Why::NoAddress => "its rule names no web address",
        Why::OnlyAPart => "only a part of that address leads there",
        Why::NotWorking => "Traefik has no working app behind it now",
        Why::NotWeb => "not a web page",
    }
}

/// Empty for what is known by its name alone.
pub fn caddy_line(line: usize) -> String {
    if line == 0 {
        String::new()
    } else {
        format!("Line {line}: ")
    }
}

pub const TRAEFIK: &str = "Traefik";
pub const TRAEFIK_LEAD: &str =
    "Bring in the apps your Traefik already sends visitors to, with their addresses and icons.";
pub const TRAEFIK_HOW: &str = "Bottleship asks your Traefik once what it serves, from container labels and settings files alike. You see every address first and choose which to add. Nothing in Traefik changes, and passwords in its settings are never shown or kept.";
pub const TRAEFIK_ADDRESS: &str = "Traefik's dashboard address";
pub const TRAEFIK_ADDRESS_HINT: &str =
    "As this server reaches it, such as http://traefik:8080. The dashboard must be on.";
pub const TRAEFIK_LOGIN: &str = "The dashboard asks for a password";
pub const TRAEFIK_NAME: &str = "User name";
pub const TRAEFIK_PASS: &str = "Password";
pub const TRAEFIK_PASS_HINT: &str = "Used for this one question and not kept.";
pub const TRAEFIK_READ: &str = "Show its addresses";
pub const TRAEFIK_ADDRESS_BAD: &str = "That isn't an address Bottleship can use. It looks like http://traefik:8080, without a name or password in it.";
pub const TRAEFIK_PASSWORD: &str =
    "Traefik's dashboard asks for a user name and password, or doesn't accept the ones you gave.";
pub const TRAEFIK_CERTIFICATE: &str = "This server doesn't trust the certificate at that address, so nothing was sent. Use the name the certificate is for, or an http:// address on your own network.";
pub const TRAEFIK_MOVED: &str = "That address sends visitors on to another one. Give the address you end up at in the browser when the dashboard is open.";
pub const TRAEFIK_NO_API: &str = "Something answers there, but not Traefik's dashboard. Is it turned on in Traefik, and is this its address?";
pub const TRAEFIK_NOT_ONE: &str =
    "What answers there isn't a Traefik that Bottleship can read. Traefik 2 and 3 work.";
pub const TRAEFIK_TITLE: &str = "Addresses in your Traefik";
pub const TRAEFIK_INTRO: &str = "Untick what you don't want. Nothing changes until you press Add ticked apps, and nothing in Traefik changes at all.";
pub const TRAEFIK_NOTHING_USABLE: &str = "None of the addresses in Traefik can be added.";
pub const TRAEFIK_NONE: &str = "This Traefik serves no web addresses yet.";
pub const TRAEFIK_ITSELF: &str = "Traefik's own dashboard";
pub const TRAEFIK_LEFT_INTRO: &str =
    "These aren't in the list above. They stay in Traefik and keep working as they do now.";
pub const TRAEFIK_SWITCH: &str = "To put Bottleship's sign-in in front of these apps, connect Traefik on the Proxy page. First take their old routers out of Traefik.";
pub const TRAEFIK_SWITCH_LINK: &str = "Connect Traefik";

pub fn traefik_no_answer(why: &str) -> String {
    format!("Bottleship couldn't ask Traefik: {why}.")
}

pub fn traefik_answered(status: u16) -> String {
    format!("Traefik answered with error {status}. Try again, or look in Traefik's log.")
}

/// [`caddy_sign_in`], for an address Traefik serves.
pub fn traefik_sign_in(sign_in: crate::caddy::bring::SignIn) -> &'static str {
    use crate::caddy::bring::SignIn;
    match sign_in {
        SignIn::None => "None in Traefik",
        SignIn::Password => "A password in Traefik",
        SignIn::Unknown => "Can't tell: a Traefik plugin",
        other => caddy_sign_in(other),
    }
}

pub fn caddy_skipped_main(site: &str) -> String {
    format!("Skipped: main address of {site}")
}

pub fn caddy_add_one(name: &str) -> String {
    format!("Add {name}")
}

pub fn caddy_who_one(name: &str) -> String {
    format!("Who may open {name}")
}

pub fn caddy_switch_one(name: &str) -> String {
    format!("Switch {name}")
}

/// The done page's title: the apps added, and those Bottleship had already
/// (testbench, 2026-12-17: "3 apps added" when all 3 were there).
pub fn caddy_done(new: usize, had: usize, place: &str) -> String {
    let apps = |count: usize| if count == 1 { "app" } else { "apps" };
    let were = if had == 1 { "was" } else { "were" };
    match (new, had) {
        (new, 0) => format!("{new} {} added to {place}", apps(new)),
        (0, 1) => "Nothing new: the app was in Bottleship already".to_string(),
        (0, had) => format!("Nothing new: all {had} apps were in Bottleship already"),
        (new, had) => format!(
            "{new} {} added to {place}; {had} {were} in Bottleship already",
            apps(new)
        ),
    }
}

/// Above the apps found on paired hosts.
pub const HOST: &str = "Found on your hosts";
pub const HOST_HOW: &str = "The app keeps running and isn't changed. Ghostship copies that one file, Bottleship reads it, and both copies are deleted straight after. A big status history can take a minute.";
pub const HOST_IMPORT: &str = "Import";
pub const HOST_NOT_ALLOWED: &str = "This host doesn't allow it yet. Such a file can hold the app's passwords, so only someone on the host can turn it on: put this line in Ghostship's settings there, then restart Ghostship.";
/// The start of the line in a host's Ghostship settings that names what it allows.
pub const HOST_ALLOW_LINE: &str = "GHOSTSHIP_ALLOW=";
pub const HOST_OLD: &str = "This host's Ghostship is too old for this. Update it first.";
pub const HOST_NEEDS_TWO_STEP: &str = "Turn on two-factor for your account to import from a host.";
pub const HOST_TITLE: &str = "Import from a host";
pub const HOST_GONE: &str = "That app isn't on that host any more.";
pub const HOST_NOT_YOURS: &str = "Only the owner can read files from this host.";
pub const HOST_MISSING: &str = "The app has no such file yet, or keeps it somewhere else in its container. If it has something to import, choose the file from your computer.";
pub const HOST_BUSY: &str =
    "The app kept writing to its file while it was being copied. Try again in a moment.";
pub const HOST_ODD: &str = "The copy wasn't whole. Try again.";
/// After [`too_big`], for a file from a host.
pub const TOO_BIG_UPLOAD: &str = "Uploading it doesn't help: the limit is the same.";
pub const TOO_BIG_KUMA: &str = "To make it smaller, open Settings in Kuma, then Monitor History, choose Clear all statistics and then Shrink database. Then import it again.";
pub const TOO_BIG_PORTAINER: &str =
    "Upload Portainer's backup, or one stack's compose file, instead.";

pub const ALERTS_FROM: &str = "Dozzle";
pub const DEVICES_FROM: &str = "Scanopy";
pub const STACKS_FROM: &str = "Portainer";
pub const HOMELABLE_APP: &str = "Homelable";

/// [`too_big`] for an app's file on a host, and what helps.
pub fn app_too_big(app: ghostship_proto::app_files::App, size: Option<u64>) -> String {
    use ghostship_proto::app_files::App;
    let help = match app {
        App::UptimeKuma => TOO_BIG_KUMA,
        App::Portainer => TOO_BIG_PORTAINER,
        _ => TOO_BIG_UPLOAD,
    };
    let what = too_big(host_app(app), size, super::from_host::most(app));
    format!("{what} {help}")
}

/// A file over the limit of its import. `from`: whose import; `size`, if known.
pub fn too_big(from: &str, size: Option<u64>, most: u64) -> String {
    let shown = |size: u64| crate::web::pieces::words::bytes(size as f64).replace(".0 ", " ");
    let most = shown(most);
    // Only just over, both would read the same.
    let file = match size.map(shown).filter(|size| *size != most) {
        Some(size) => format!("This file is {size}, which is too big."),
        None => "This file is too big.".to_string(),
    };
    format!("{file} The import from {from} takes at most {most}, so this file can't be imported.")
}

pub const FROM_HERE: &str = "Or choose a file from your computer";

pub fn host_app(app: ghostship_proto::app_files::App) -> &'static str {
    use ghostship_proto::app_files::App;
    match app {
        App::UptimeKuma => "Uptime Kuma",
        App::Homarr => "Homarr",
        App::Homepage => "Homepage",
        App::Portainer => "Portainer",
        App::Dozzle => "Dozzle",
        App::Caddy => "Caddy",
        App::Homelable => "Homelable",
        App::Beszel => "Beszel",
    }
}

/// What comes over from it.
pub fn host_app_brings(app: ghostship_proto::app_files::App) -> &'static str {
    use ghostship_proto::app_files::App;
    match app {
        App::UptimeKuma => "its status checks",
        App::Homarr => "its boards and apps",
        App::Homepage => "its apps",
        App::Portainer => "the stacks made in it",
        App::Dozzle => "its container alerts",
        App::Caddy => "the sites in its Caddyfile",
        App::Homelable => "its network map",
        App::Beszel => "its hosts, alert limits, network monitors and alert addresses",
    }
}

pub fn host_where(container: &str, host: &str) -> String {
    format!("{container} on {host}")
}

pub fn host_import_one(app: ghostship_proto::app_files::App, host: &str) -> String {
    format!(" {} from {host}", host_app(app))
}

/// For the activity log.
pub fn log_host(app: ghostship_proto::app_files::App, container: &str) -> String {
    format!(
        "read {}'s file from {container} to import it",
        host_app(app)
    )
}

/// On the page an import fills, while that page is empty. No other app is
/// named outside the Import pages (2026-12-14); the Import page's cards
/// say where each comes from.
pub const LINK_STACKS: &str = "Import your stacks";
pub const LINK_ALERTS: &str = "Import your alerts";
pub const LINK_DEVICES: &str = "Import your device names";
pub const LINK_APPS: &str = "Import your apps";
pub const LINK_CHECKS: &str = "Import your status checks";

pub const COMMA: &str = ", ";
pub const SPACE: &str = " ";
pub const COLON: &str = ": ";
pub const CADDY_THE_MENU: &str = "the menu";
pub const CADDY_HERE_NAME: &str = "Bottleship";
pub const CADDY_GATE_LINE: &str = "import bottleship_gate";

pub const HOMELABLE: &str = "Network map from Homelable";
pub const HOMELABLE_LEAD: &str = "Bring the names, types and places from your Homelable map to your devices on Network and \"My diagram\".";
pub const HOMELABLE_HOW: &str = "Choose Homelable's database (homelab.db), or its YAML export. The database matches devices by hardware address and keeps your layout; the export matches by IP address and has no layout. Notes come over where a device has none here, and links you drew there become your own links on the Hardware Map. The file isn't kept.";
pub const HOMELABLE_FILE: &str = "Homelable's database or export";
pub const HOMELABLE_TITLE: &str = "Found in your Homelable map";
pub const HOMELABLE_ADD: &str = "Bring these over";
pub const HOMELABLE_NOT_READ: &str = "That isn't a Homelable database or export that can be read.";
pub const HOMELABLE_NONE: &str = "Nothing to bring over: no device in the file is on Network and still missing something the file has.";
pub const HOMELABLE_NAME: &str = "New name";
pub const HOMELABLE_TYPE: &str = "Type";
pub const HOMELABLE_PLACE: &str = "Place on My diagram";
pub const HOMELABLE_PLACED: &str = "As in Homelable";
pub const HOMELABLE_LABEL: &str = "Line label";
pub const HOMELABLE_NOTES: &str = "Notes";
pub const HOMELABLE_LINKS: &str = "Links you drew in Homelable";
pub const HOMELABLE_FROM: &str = "From";
pub const HOMELABLE_TO: &str = "To";
pub const HOMELABLE_LINK_LABEL: &str = "Label";
pub const HOMELABLE_BRING: &str = "Bring over";

/// The first line of a note, and how much more there is.
pub fn homelable_note(notes: &str) -> String {
    let mut lines = notes.lines();
    let first = lines.next().unwrap_or_default();
    let mut said: String = first.chars().take(60).collect();
    if said.len() < first.len() {
        said.push('\u{2026}');
    }
    let all = notes.lines().count();
    if all > 1 {
        said.push_str(&format!(" ({all} lines)"));
    }
    said
}

pub fn homelable_link(from: &str, to: &str) -> String {
    format!("Bring over the link from {from} to {to}")
}

/// What the file holds that stays behind, and what is kept as it is here.
pub fn homelable_left(found: &super::homelable::Matched) -> Vec<String> {
    let mut said = Vec::new();
    let mut say = |count: usize, one: &str, many: &str| match count {
        0 => {}
        1 => said.push(format!("1 {one}")),
        _ => said.push(format!("{count} {many}")),
    };
    say(
        found.links_left,
        "link ends at something that isn't on Network and isn't brought in.",
        "links end at something that isn't on Network and aren't brought in.",
    );
    say(
        found.notes_kept,
        "device keeps the notes it has here.",
        "devices keep the notes they have here.",
    );
    say(
        found.long_labels,
        "link label is too long for a line.",
        "link labels are too long for a line.",
    );
    say(
        found.other_canvases,
        "other canvas isn't read, only the first.",
        "other canvases aren't read, only the first.",
    );
    say(
        found.missing,
        "device in the file isn't on Network.",
        "devices in the file aren't on Network.",
    );
    say(
        found.names_kept,
        "name given here stays.",
        "names given here stay.",
    );
    say(
        found.types_kept,
        "type chosen here stays.",
        "types chosen here stay.",
    );
    say(
        found.places_kept,
        "device keeps its place on My diagram.",
        "devices keep their place on My diagram.",
    );
    said
}

pub fn homelable_more(most: usize) -> String {
    format!(
        "Only the first {most} devices are shown. Choose the file again afterwards for the rest."
    )
}

pub fn log_homelable(count: usize, links: usize) -> String {
    let devices = if count == 1 { "device" } else { "devices" };
    let drawn = if links == 1 { "link" } else { "links" };
    format!("{count} {devices} updated and {links} {drawn} added from Homelable's map")
}

/// The list at the top of the Import page, and what each app in it is called.
pub const FROM: &str = "Import from";
/// The choices that share a part of the page.
pub const FROM_APPS: &str = "homarr homepage organizr";
pub const FROM_USERS: &str = "jellyfin plex";
/// The choices of "Import from" that need two-factor to bring anything in.
pub const FROM_TWO_STEP: &str =
    "beszel caddy dozzle homarr jellyfin plex portainer traefik uptime-kuma";
pub const FROM_BESZEL: &str = "Beszel";
pub const FROM_CADDY: &str = "Caddy";
pub const FROM_DOZZLE: &str = "Dozzle";
pub const FROM_HOMARR: &str = "Homarr";
pub const FROM_HOMELABLE: &str = "Homelable";
pub const FROM_HOMEPAGE: &str = "Homepage";
pub const FROM_JELLYFIN: &str = "Jellyfin";
pub const FROM_ORGANIZR: &str = "Organizr";
pub const FROM_PLEX: &str = "Plex";
pub const FROM_PORTAINER: &str = "Portainer";
pub const FROM_SCANOPY: &str = "Scanopy";
pub const FROM_KUMA: &str = "Uptime Kuma";

pub const BESZEL: &str = "Import from Beszel";
pub const BESZEL_FILE: &str = "Beszel's data.db";
pub const BESZEL_FILE_HINT: &str = "Stop Beszel before you copy it, or take the file from one of Beszel's own backups. While it runs, its newest settings are in another file.";
pub const BESZEL_NOT_READ: &str = "That isn't Beszel's data.db, or it was copied while Beszel was running, when most of it is in another file. Stop Beszel, copy data.db again, then choose it here.";
pub const BESZEL_NO_HOSTS: &str = "There are no hosts in that file. If Beszel was running when it was copied, stop Beszel, copy data.db again, then choose it here.";
pub const BESZEL_TOO_BIG: &str = "That file is too big to read.";
pub const BESZEL_EXPIRED: &str =
    "That list waited too long, or was used already. Read the file again.";
pub const BESZEL_LEAD: &str = "Nothing is saved yet. Untick what you don't want.";
pub const BESZEL_HOSTS: &str = "Hosts and alert limits";
pub const BESZEL_HOSTS_HINT: &str = "Beszel has one limit; here there are two: a warning, then critical. Beszel's becomes the warning, and the critical one is suggested.";
pub const BESZEL_REPLACES: &str =
    "Where a host here already has limits of its own, these replace them.";
pub const BESZEL_THERE: &str = "In Beszel";
pub const BESZEL_HERE: &str = "In Bottleship";
pub const BESZEL_LATER: &str = "Not in Bottleship yet";
pub const BESZEL_LEAVE: &str = "Leave out";
pub const BESZEL_CHECKS: &str = "Network monitors, as status checks";
pub const BESZEL_USE: &str = "Bring over";
pub const BESZEL_WHAT: &str = "What";
pub const BESZEL_KIND: &str = "Kind";
pub const BESZEL_OFTEN: &str = "How often";
pub const BESZEL_STATE: &str = "State";
pub const BESZEL_NEW: &str = "New";
pub const BESZEL_HAVE: &str = "You have this one";
pub const BESZEL_PLACES: &str = "Where alerts are sent";
pub const BESZEL_SERVICE: &str = "Service";
pub const BESZEL_ADDRESS: &str = "Address";
pub const BESZEL_PLACES_HINT: &str =
    "Each gets the alerts a new place starts with. Change them later in Settings, Alerts.";
pub const BESZEL_CANT_SEND: &str = "Bottleship can't send there yet";
pub const BESZEL_NO_MAIL: &str = "Set up Email in Settings first, or nothing is sent.";
pub const BESZEL_STAYS: &str = "Stays behind";
pub const BESZEL_STAYS_HINT: &str =
    "Past readings, accounts and passwords, and quiet hours (set those in Settings, Alerts).";
pub const BESZEL_CANCEL: &str = "Cancel";
pub const BESZEL_NOTHING: &str = "Nothing was chosen, so nothing was saved.";
pub const BESZEL_IMPORTED: &str = "Imported.";
pub const BESZEL_WAITS: &str = "Its limits are waiting for it";
pub const BESZEL_BY_THEMSELVES: &str =
    "Disks and containers show up by themselves once Ghostship runs there.";
pub const BESZEL_LOG_SUBJECT: &str = "import";
pub const BESZEL_TO_CHECKS: &str = "Status checks";
pub const BESZEL_TO_ALERTS: &str = "Alerts";

pub fn beszel_host(name: &str) -> String {
    format!("{name} in Bottleship")
}

/// The heading of a kind of limit.
pub fn beszel_limit(kind: crate::machines::limits::Kind) -> &'static str {
    use crate::machines::limits::Kind;
    match kind {
        Kind::Disk => "Disk",
        Kind::Hot => "Temperature",
        Kind::Cpu => "Processor",
        Kind::Memory => "Memory",
        Kind::Load => "Load",
        Kind::Network => "Network",
    }
}

/// A warning and a critical level: "80 % / 95 %".
pub fn beszel_pair(limit: &super::beszel::Limit) -> String {
    use crate::machines::limits::Kind;
    let unit = match limit.kind {
        Kind::Hot => "\u{b0}C",
        Kind::Network => "MB/s",
        Kind::Disk | Kind::Cpu | Kind::Memory | Kind::Load => "%",
    };
    format!(
        "{}\u{a0}{unit} / {}\u{a0}{unit}",
        limit.pair.warning, limit.pair.critical
    )
}

pub fn beszel_after(minutes: u32) -> String {
    format!("after {minutes} min")
}

/// Hosts with no match here. Their limits wait for their name.
pub fn beszel_later(names: &[&str]) -> String {
    match names {
        [one] => format!(
            "{one} needs Ghostship first. Its limits are kept and used when a host with that name is added."
        ),
        _ => format!(
            "{} need Ghostship first. Their limits are kept and used when hosts with those names are added.",
            names.join(", ")
        ),
    }
}

pub fn beszel_every(minutes: i64) -> String {
    match minutes {
        1 => "every minute".to_owned(),
        _ => format!("every {minutes} minutes"),
    }
}

/// What differs from the monitor in Beszel, if it is worth saying.
pub fn beszel_note(note: &crate::uptime::kuma::Note) -> Option<String> {
    use crate::uptime::kuma::Note;
    Some(match note {
        Note::Every { seconds, .. } => format!("Every {seconds} seconds in Beszel"),
        Note::Paused => "Switched off in Beszel, so it comes in paused".to_owned(),
        Note::AnyCertificate => {
            "Beszel accepted any certificate here, so only the front page is checked".to_owned()
        }
        Note::Renamed(name) => format!("The name was taken, so it is called {name}"),
        Note::SharedWith(name) => format!("Shares its address's check with {name}"),
        Note::PublicResolver => {
            "Asks a public DNS server, so it checks the internet rather than your network"
                .to_owned()
        }
        Note::Shortened
        | Note::RetriesCapped
        | Note::RetryPace
        | Note::WordRules
        | Note::CodesDropped => return None,
    })
}

/// What a monitor looks at.
pub fn beszel_what(check: &crate::uptime::kuma::KumaCheck) -> String {
    match check.kind.as_str() {
        "http" if !check.url.is_empty() => check.url.clone(),
        "port" => match check.port {
            Some(port) => format!("{}, port {port}", check.name),
            None => check.name.clone(),
        },
        "dns" if !check.dns_server.is_empty() => {
            format!("{}, asked of {}", check.name, check.dns_server)
        }
        _ => check.name.clone(),
    }
}

pub fn beszel_kind(check: &crate::uptime::kuma::KumaCheck) -> &str {
    match check.kind.as_str() {
        "http" => "Web address",
        "port" => "Port",
        "ping" => "Ping",
        "dns" => "DNS",
        other => other,
    }
}

/// A service of an alert address, by the word it starts with.
pub fn beszel_service(word: &str) -> String {
    match word {
        "ntfy" => "ntfy".to_owned(),
        _ if word.starts_with("generic") => "Webhook".to_owned(),
        _ => {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        }
    }
}

/// Beszel's alerts that have no limit here, each with its host. "Status" (a
/// host going offline) isn't one: Bottleship tells that by itself.
pub fn beszel_other_alerts(hosts: &[super::beszel::Host]) -> Option<String> {
    let mut names: Vec<&str> = hosts
        .iter()
        .flat_map(|host| host.other_alerts.iter().map(String::as_str))
        .filter(|name| *name != "Status")
        .collect();
    names.sort_unstable();
    names.dedup();
    (!names.is_empty()).then(|| {
        let load = if names.iter().any(|name| name.starts_with("LoadAvg")) {
            " A load limit needs the number of cores, which the file doesn't have for every host."
        } else {
            ""
        };
        format!(
            "Alerts that can't be set the same way here: {}.{load}",
            names.join(", ")
        )
    })
}

fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {many}"),
    }
}

/// "Limits for 2 hosts, 2 status checks and 2 alert addresses."
fn beszel_sum(done: &super::beszel_save::Done) -> Option<String> {
    let mut parts = Vec::new();
    if done.limits > 0 {
        parts.push(format!(
            "limits for {}",
            counted(done.limits, "host", "hosts")
        ));
    }
    if done.checks() > 0 {
        parts.push(counted(done.checks(), "status check", "status checks"));
    }
    if done.places > 0 {
        parts.push(counted(done.places, "alert address", "alert addresses"));
    }
    let last = parts.pop()?;
    Some(if parts.is_empty() {
        last
    } else {
        format!("{} and {last}", parts.join(", "))
    })
}

pub fn beszel_done(done: &super::beszel_save::Done) -> String {
    let said = beszel_sum(done).unwrap_or_else(|| "limits for hosts still to be added".to_owned());
    let mut letters = said.chars();
    let first: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .collect();
    format!("{first}{}.", letters.as_str())
}

pub fn beszel_log(done: &super::beszel_save::Done) -> String {
    let waiting = done.missing.iter().filter(|(_, _, waits)| *waits).count();
    let mut said = beszel_sum(done).unwrap_or_default();
    if waiting > 0 {
        if !said.is_empty() {
            said.push_str("; ");
        }
        said.push_str(&format!(
            "limits kept for {} to be added",
            counted(waiting, "host", "hosts")
        ));
    }
    format!("from Beszel: {said}")
}

pub fn co_admin_beszel(co_admin: &str, words: &str) -> String {
    format!("{co_admin} imported {words}")
}

pub fn beszel_missing(count: usize) -> String {
    match count {
        1 => "One host is still missing".to_owned(),
        _ => format!("{count} hosts are still missing"),
    }
}

pub fn beszel_by_hand(count: usize) -> &'static str {
    if count == 1 {
        "Add it by hand"
    } else {
        "Add them by hand"
    }
}

pub fn beszel_through_portainer(count: usize) -> &'static str {
    if count == 1 {
        "Add it through Portainer"
    } else {
        "Add them through Portainer"
    }
}

pub fn beszel_refused(names: &[String]) -> String {
    format!(
        "Limits not set, because the chosen host is gone, isn't yours to change, or was chosen twice: {}.",
        names.join(", ")
    )
}

pub fn beszel_checks_refused(names: &[String]) -> String {
    format!("Status checks not added: {}.", names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::caddy_done;

    #[test]
    fn the_done_title_counts_new_apps_and_those_already_there() {
        assert_eq!(caddy_done(3, 0, "the menu"), "3 apps added to the menu");
        assert_eq!(
            caddy_done(2, 1, "the menu"),
            "2 apps added to the menu; 1 was in Bottleship already"
        );
        assert_eq!(
            caddy_done(0, 3, "the menu"),
            "Nothing new: all 3 apps were in Bottleship already"
        );
        assert_eq!(
            caddy_done(0, 1, "the menu"),
            "Nothing new: the app was in Bottleship already"
        );
    }

    #[test]
    fn a_file_over_the_limit_says_so_with_both_sizes() {
        use super::{TOO_BIG_KUMA, TOO_BIG_UPLOAD, app_too_big};
        use ghostship_proto::app_files::App;
        let mb = 1024 * 1024;
        assert_eq!(
            app_too_big(App::Homelable, Some(300 * mb)),
            format!(
                "This file is 300 MB, which is too big. The import from Homelable takes at most 16 MB, so this file can't be imported. {TOO_BIG_UPLOAD}"
            )
        );
        // Only just over, or not known.
        for size in [Some(16 * mb + 1), None] {
            assert!(app_too_big(App::Homelable, size).starts_with("This file is too big. "));
        }
        for app in App::ALL {
            let said = app_too_big(app, Some(9_000 * mb));
            assert!(
                !said.contains("Try again") && said.contains("8.8 GB"),
                "{said}"
            );
        }
        assert!(app_too_big(App::UptimeKuma, None).ends_with(TOO_BIG_KUMA));
    }
}
