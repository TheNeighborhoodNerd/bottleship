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
    }
}

pub fn caddy_line(line: usize) -> String {
    format!("Line {line}: ")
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
/// (testbench, 2026-12-17 when all 3 were there).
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

pub const HOST: &str = "From your server";
pub const HOST_LEAD: &str = "Bottleship found these apps on your hosts. Import brings the app's own file over for you. You see what is in it before anything is added.";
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
}
