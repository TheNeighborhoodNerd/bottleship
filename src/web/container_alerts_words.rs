//! The words of Settings → Container settings → Alert rules (kept out of the pages folder, as the
//! screens test asks).

pub const TITLE: &str = "Container alerts";
pub const LEAD: &str = "Get an alert when a container's log has certain lines, when it uses too much processor or memory, or when it stops.";
pub const HOW: &str = "Each host's Ghostship checks the rules itself: logs and usage stay on the host, and only a matching line (with secrets in web addresses hidden) comes back. Alerts go to the places on Settings, Notifications that have “Container alert” ticked. All rules together send at most 20 alerts an hour.";
pub const NOTIFICATIONS: &str = "Choose where alerts go";
pub const BACK: &str = "Back to Containers";
pub const NONE: &str = "No container alert rules yet. Add one below.";
pub const NONE_HERE: &str = "No rules in this view.";
pub const SHOW: &str = "Show";
pub const ALL: &str = "All";
pub const ON: &str = "On";
pub const PAUSED: &str = "Paused";
pub const PAUSED_TAG: &str = "(paused)";
pub const NEVER: &str = "Hasn't sent an alert yet.";
pub const PAUSE: &str = "Pause";
pub const RESUME: &str = "Resume";
pub const DELETE: &str = "Delete";
pub const ADD_LOG: &str = "Add a rule on log lines";
pub const ADD_METRIC: &str = "Add a rule on processor or memory use";
pub const ADD_EVENT: &str = "Add a rule on containers stopping, restarting or turning unhealthy";
pub const NAME: &str = "Name of the rule";
pub const PICK: &str = "Which containers";
pub const PICK_VALUE: &str = "Name, image, label, stack or host";
pub const PICK_HINT: &str = "Not needed for every container. A label is name=value. A host is chosen by its name as on the Hosts page.";
pub const LEVELS: &str = "Lines at these levels (none ticked: any level)";
pub const TEXT: &str = "Lines containing (optional)";
pub const TEXT_HINT: &str = "Small letters match either case; a capital letter matches exactly.";
pub const REGEX: &str = "Read it as a regular expression";
pub const STREAM: &str = "Stream";
pub const STREAM_ANY: &str = "Either";
pub const STREAM_ERR: &str = "Errors only (stderr)";
pub const STREAM_OUT: &str = "Normal only (stdout)";
pub const WAIT: &str = "Then wait before alerting again for that container";
pub const CPU: &str = "Processor over (percent of one core; 200 is two cores)";
pub const MEMORY: &str = "Memory over (percent of its limit, or of the host's memory)";
pub const WINDOW: &str = "For most of";
pub const EVENTS: &str = "When a container";
pub const ADD: &str = "Add rule";
pub const LOG_SUBJECT: &str = "Container alert rules";
pub const COL_RULE: &str = "Rule";
pub const COL_WATCHING: &str = "Watching now";
pub const COL_SENT: &str = "Alerts sent";
pub const COL_ACTIONS: &str = "Pause or delete";
pub const TRY: &str = "Try it on the last 2 hours";
pub const TRY_ONLY_LOGS: &str = "Only rules on log lines can be tried on past lines.";
pub const TRY_ON_MACHINE: &str =
    "Rules that choose by label or stack can't be tried from here: they are matched on each host.";
pub const WATCHING_NONE: &str =
    "Watches no running container now (it starts on any that match later).";
pub const WATCHING_ON_MACHINE: &str =
    "Labels and stacks are matched on each host, as containers start.";

pub const SPACE: &str = " ";
pub const COLON: &str = ": ";
pub const DOT: &str = " · ";
pub const REMOVED_MACHINE: &str = "a removed host";
pub const NO_SUCH_MACHINE: &str = "There is no host of that name.";

pub fn notice(key: &str) -> Option<(bool, String)> {
    Some(match key {
        "added" => (true, "Rule added. Connected hosts use it now.".to_owned()),
        "saved" => (true, "Saved.".to_owned()),
        "deleted" => (true, "Rule deleted.".to_owned()),
        _ => return None,
    })
}

/// "Watches 2 running containers now: chatter (Media server), …", as Dozzle's form says.
pub fn watching_words(watching: Option<Vec<String>>) -> String {
    match watching {
        None => WATCHING_ON_MACHINE.to_owned(),
        Some(found) if found.is_empty() => WATCHING_NONE.to_owned(),
        Some(found) => {
            let shown: Vec<&str> = found.iter().take(3).map(String::as_str).collect();
            let more = found.len().saturating_sub(shown.len());
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            let count = if found.len() == 1 {
                "1 running container".to_owned()
            } else {
                format!("{} running containers", found.len())
            };
            format!("Watches {count} now: {}{more}.", shown.join(", "))
        }
    }
}

/// " in 3 containers · ".
pub fn in_containers(count: i64) -> String {
    format!(
        " in {count} {} · ",
        if count == 1 {
            "container"
        } else {
            "containers"
        }
    )
}

/// "Sent its 10 alerts for this hour: more matches are dropped until ".
pub fn held(per_hour: i64) -> String {
    format!("Sent its {per_hour} alerts for this hour: more matches are dropped until ")
}

/// The page's address showing one rule's preview.
pub fn preview_address(page: &str, id: i64) -> String {
    format!("{page}?preview={id}#tried-{id}")
}

/// The page's address showing one view (all, on, paused).
pub fn show_address(page: &str, key: &str) -> String {
    format!("{page}?show={key}")
}

/// "chatter (Media server)".
pub fn container_on(container: &str, machine: &str) -> String {
    format!("{container} ({machine})")
}

/// What "Try it" found.
pub fn tried(matched: usize, read: usize) -> String {
    format!(
        "{matched} matching {} in the newest lines (up to 500, last 2 hours) of {read} {}.",
        if matched == 1 { "entry" } else { "entries" },
        if read == 1 { "container" } else { "containers" },
    )
}

/// " Couldn't read: a, b (not connected, or logs not allowed there)."
pub fn not_read(refused: &[String]) -> String {
    format!(
        " Couldn't read: {} (not connected, or logs not allowed there).",
        refused.join(", ")
    )
}

/// " Only the first 10 containers were read."
pub fn only_first(count: usize) -> String {
    format!(" Only the first {count} containers were read.")
}

/// For the activity log.
pub fn log_added(sentence: &str) -> String {
    format!("added: {sentence}")
}

pub fn log_paused(resumed: bool, name: &str) -> String {
    format!("{} {name}", if resumed { "resumed" } else { "paused" })
}

pub fn log_deleted(name: &str) -> String {
    format!("deleted {name}")
}

/// What the Admin is told when a Co-Admin changes a rule the Admin made.
pub fn told_admin(co_admin: &str, what: &str) -> String {
    format!("{co_admin} {what} (a container alert rule you made).")
}
