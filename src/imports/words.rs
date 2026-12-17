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
