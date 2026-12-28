//! The words of "Update Ghostship": the button, its page, why a host has no
//! button, each way an update can end, and the commands a person runs on the
//! host.

use ghostship_proto::self_update::{Blocked, Ended, RunsAs, Status};

use super::own_update::{End, Now, OwnUpdate, State};

pub const TITLE: &str = "Update Ghostship";
pub const BUTTON: &str = "Update Ghostship";
pub const LEAD: &str = "The host downloads the newest version and restarts Ghostship. If the new one can't reach Bottleship within 5 minutes, the old one is put back. Your containers keep running.";
pub const STEPS: [&str; 4] = ["Download", "Restart", "Come back", "Done"];
pub const GONE: &str = "Bottleship doesn't have this update any more.";
pub const ONE_BY_ONE: &str = "One host at a time. It stops at the first one that fails.";
pub const ON_THE_HOST: &str = "On the host, run:";
pub const OR: &str = "Or, if it runs in Docker or Podman without a service:";
pub const AGAIN_BY_ITSELF: &str = "This may happen again by itself.";
pub const AGAIN_WHY: &str =
    "This host also updates Ghostship automatically, and may fetch the same version again.";
pub const AGAIN_STOP_BEFORE: &str = "To stop that until a newer one is out, take the line ";
pub const AUTO_LINE: &str = "AutoUpdate=registry";
pub const AGAIN_STOP_AFTER: &str = " out of Ghostship's file:";
pub const ALLOW_FIRST: &str = "Allow it with this host's code.";
pub const ALLOW_WHY: &str = "Your passkey and the ordinary \"Confirm it's you\" can't turn this on. Only this host's code, or a line in Ghostship's file on the host.";
pub const ALLOW_BUTTON: &str = "Allow Update Ghostship";
pub const ALLOW_THEN: &str = "Hosts you paired before this feature stay as they are until you do.";
pub const ALLOW_CODE: &str = "This host's Ghostship code";
pub const ALLOW_NO_CODE: &str = "This host's code can't do that yet: set the code up first, or add update_ghostship to GHOSTSHIP_ALLOW in Ghostship's file on the host.";
pub const TOO_OLD: &str = "This Ghostship can't update itself yet. Update it once by hand:";
pub const STOP: &str = ".";
pub const RUNNING: &str = "Ghostship is being updated.";
pub const SEE_IT: &str = "See how it goes";
pub const SEE_LAST: &str = "See the last update";
pub const BACK_TO_HOST: &str = "Back to the host";

pub fn is_out(version: &str) -> String {
    format!("Ghostship {version} is out.")
}

pub fn has(version: &str) -> String {
    format!("This host has {version}.")
}

/// The commands for a Ghostship from before the button, which can't say how
/// it is run.
pub fn by_hand() -> [(&'static str, String); 2] {
    let image = super::words::image();
    [
        (
            "Podman, with a file in /etc/containers/systemd:",
            format!("sudo podman pull {image}\nsudo systemctl restart ghostship"),
        ),
        (
            "Podman, with a file of your own user:",
            format!("podman pull {image}\nsystemctl --user restart ghostship"),
        ),
    ]
}
pub const BY_HAND_DOCKER: &str = "Docker: download the image, remove the container ghostship and run its start command again. Its data stays in the volume, so it is still paired.";

/// The run's heading.
pub fn heading(hosts: &[&str]) -> String {
    match hosts {
        [] => TITLE.to_owned(),
        [one] => format!("Update Ghostship on {one}"),
        more => button_for(more.len()),
    }
}

/// What "Confirm it's you" says it is for.
pub fn question(hosts: &[String]) -> [String; 2] {
    match hosts {
        [one] => [
            format!("Update Ghostship on {one}?"),
            "The host downloads the newest version and restarts Ghostship. If it can't reach Bottleship within 5 minutes, the old one is put back.".to_owned(),
        ],
        more => [
            format!("Update Ghostship on {} hosts? {}", more.len(), more.join(", ")),
            "Each host downloads the newest version and restarts Ghostship. If it can't reach Bottleship within 5 minutes, the old one is put back. They go one at a time, and it stops at the first one that fails.".to_owned(),
        ],
    }
}

pub fn button_for(hosts: usize) -> String {
    match hosts {
        1 => "Update Ghostship on 1 host".to_owned(),
        _ => format!("Update Ghostship on {hosts} hosts"),
    }
}

/// Over the list of several hosts. The ones a stopped run never got to aren't
/// finished (2026-12-26).
pub fn count(list: &[OwnUpdate]) -> String {
    let ran = list
        .iter()
        .filter(|one| matches!(one.state, State::Ended(_)))
        .count();
    let not_started = list
        .iter()
        .filter(|one| one.state == State::NotStarted)
        .count();
    let count = super::words::run_count(ran, list.len());
    match not_started {
        0 => count,
        _ => format!("{count}, {not_started} not started"),
    }
}

/// The short word beside a host's name.
pub fn state_word(one: &OwnUpdate) -> &'static str {
    match one.state {
        State::Waiting => "Waiting",
        State::Going => "Updating",
        State::NotStarted => "Not started",
        State::Ended(End::Host(Ended::Updated)) => "Updated",
        State::Ended(End::Host(Ended::AlreadyNewest)) => "Already newest",
        State::Ended(End::Lost) => "Didn't come back",
        State::Ended(End::Host(Ended::Stuck | Ended::ByHand)) => "Needs you",
        State::Ended(end) if end.put_back() => "Put back",
        State::Ended(_) => "Not updated",
    }
}

/// `text` with the version, or `without` when it isn't known.
fn versioned(version: Option<&str>, text: impl Fn(&str) -> String, without: &str) -> String {
    match version {
        Some(version) if !version.is_empty() => text(version),
        _ => without.to_owned(),
    }
}

/// What is going on, or how it ended, in a sentence or two.
pub fn said(one: &OwnUpdate, now: Now) -> String {
    let before = one.version_before.as_deref();
    let after = one.version_after.as_deref();
    let end = match one.state {
        State::Waiting => return "Waiting for its turn.".to_owned(),
        State::NotStarted => return "Not started. Nothing was changed.".to_owned(),
        State::Going => {
            return match now {
                Now::Checking => "Looking for the newest version…",
                Now::Downloading => "Downloading the newest version…",
                Now::Restarting => "Restarting Ghostship…",
                Now::Returning => "Waiting for it to reach Bottleship…",
            }
            .to_owned();
        }
        State::Ended(end) => end,
    };
    let ended = match end {
        End::Lost => return "Bottleship hasn't heard from this host.".to_owned(),
        End::NotAsked => {
            return "This host wasn't connected when its turn came. Nothing was changed."
                .to_owned();
        }
        End::Refused(why) => return [blocked(why), "Nothing was changed."].join(" "),
        End::Host(ended) => ended,
    };
    let put_back = |why: &str| {
        versioned(
            before,
            |version| format!("{why}, so the host is running {version} again. It is still paired."),
            &format!("{why}, so the host is running the old one again. It is still paired."),
        )
    };
    match ended {
        Ended::Updated => versioned(
            after,
            |version| format!("Ghostship {version} is running and has reached Bottleship."),
            "The new Ghostship is running and has reached Bottleship.",
        ),
        Ended::AlreadyNewest => versioned(
            before,
            |version| format!("Ghostship {version} is the newest there is. Nothing was changed."),
            "This is the newest Ghostship there is. Nothing was changed.",
        ),
        Ended::BottleshipOlder => "The newest Ghostship is newer than this Bottleship. Update Bottleship first. Nothing was changed.".to_owned(),
        Ended::DownloadFailed => "The download failed. Nothing was changed.".to_owned(),
        Ended::ImageOlder => "The version it found is older than the one running. Nothing was changed.".to_owned(),
        Ended::NoVersion => "The host couldn't tell which version it downloaded. Nothing was changed.".to_owned(),
        Ended::PutBackBefore => "The newest version is the one that was put back last time, so it wasn't tried again. Nothing was changed.".to_owned(),
        Ended::DidntStart => put_back("The new version didn't start"),
        Ended::DidntReach => put_back("The new version didn't reach Bottleship"),
        Ended::Stuck => "The new version didn't work, and the old one couldn't be put back by itself.".to_owned(),
        Ended::ByHand => "The host tried a few times and gave up. Look at Ghostship on the host.".to_owned(),
        // Also how a swap ends that failed and was put back, so it says only
        // what holds for both.
        Ended::Failed => versioned(
            before,
            |version| format!("Something went wrong. The host is running {version}, as before."),
            "Something went wrong. The host is running the old version, as before.",
        ),
        Ended::Other => "The host said it ended in a way this Bottleship doesn't know. Look at the version it runs now.".to_owned(),
    }
}

/// Someone has to do something on the host.
pub fn needs_hands(end: End) -> bool {
    matches!(end, End::Lost | End::Host(Ended::Stuck | Ended::ByHand))
}

/// Why a host can't be updated with the button, in a sentence.
pub fn blocked(why: Blocked) -> &'static str {
    match why {
        Blocked::NotAllowed => "This host doesn't allow it yet.",
        Blocked::Pinned => {
            "This host is pinned to one version. To update it, change that line on the host."
        }
        Blocked::BuiltHere => {
            "This Ghostship was built or loaded on the host itself, so there is nothing to download."
        }
        Blocked::UpdateOff => "Ghostship's own label on this host says not to update it.",
        Blocked::PullAlways => {
            "This host fetches the newest Ghostship at every start. Restart it there to update it."
        }
        Blocked::LocalRegistry => {
            "This Ghostship comes from a registry on the host itself. Update it there."
        }
        Blocked::NoSocket => {
            "This Ghostship only reads: it can't reach the container engine to update itself."
        }
        Blocked::NoRestartService => {
            "After a restart of this host, Podman wouldn't start its containers again. Turn on podman-restart.service there first."
        }
        Blocked::NoBus => {
            "Ghostship can't reach systemd on this host. The Ghostship guide says what its file or start command needs for that."
        }
        Blocked::RunOpen => "Ghostship is already being updated there.",
        Blocked::Busy => "This host is busy with something else. Try again in a moment.",
        Blocked::TooSoon => "An update was tried a moment ago. Try again in a few minutes.",
        Blocked::OldPodman => {
            "Its Podman is older than 5.1, which can't update a Ghostship started with podman run. Update it on the host."
        }
        Blocked::InTheWay => {
            "Another container on this host has a name ending in -ghostship-old, which the update needs. Remove or rename it there, then try again."
        }
        Blocked::Other => "This host says it can't be updated from here.",
    }
}

/// The same with the version it is pinned to.
pub fn blocked_now(status: &Status) -> Option<String> {
    let why = status.blocked?;
    Some(match (&status.pinned, why) {
        (Some(pin), Blocked::Pinned) => {
            format!("This host is pinned to {pin}. To update it, change that line on the host.")
        }
        _ => blocked(why).to_owned(),
    })
}

/// For Activity.
pub fn asked_log(version: Option<&str>) -> String {
    versioned(
        version,
        |version| format!("Update Ghostship asked for (it has {version})"),
        "Update Ghostship asked for",
    )
}

pub fn ended_log(one: &OwnUpdate) -> String {
    let versions = match (&one.version_before, &one.version_after, one.state) {
        (Some(before), Some(after), State::Ended(End::Host(Ended::Updated))) => {
            format!(" ({before} to {after})")
        }
        _ => String::new(),
    };
    format!("Update Ghostship: {}{versions}", state_word(one))
}

/// The unit's name without its ending, or the usual one.
fn plain_name(unit: Option<&str>) -> &str {
    unit.map_or("ghostship", |unit| {
        unit.strip_suffix(".service").unwrap_or(unit)
    })
}

/// Starts Ghostship again and shows how it is. Where it isn't known how it
/// runs, each usual way.
pub fn start_again(runs_as: RunsAs, unit: Option<&str>) -> Vec<String> {
    let name = plain_name(unit);
    let service =
        |systemctl: &str| format!("{systemctl} restart {name}\n{systemctl} status {name}");
    let engine = |engine: &str| format!("{engine} restart {name}\n{engine} logs --tail 50 {name}");
    match runs_as {
        RunsAs::RootQuadlet => vec![service("sudo systemctl")],
        RunsAs::UserQuadlet => vec![service("systemctl --user")],
        RunsAs::Docker => vec![engine("docker")],
        RunsAs::Podman => vec![engine("podman")],
        RunsAs::Compose => vec![engine("docker"), engine("podman")],
        RunsAs::Other => vec![
            service("sudo systemctl"),
            engine("docker"),
            engine("podman"),
        ],
    }
}

/// Docker and `podman run` set the old container aside while the new one is
/// tried. Where a person is needed and it is still there, these put it back:
/// why, and each engine's commands.
pub fn set_aside(runs_as: RunsAs, unit: Option<&str>) -> Option<(String, Vec<String>)> {
    let name = plain_name(unit);
    // As Ghostship names it (`OLD_SUFFIX` in its engine).
    let old = format!("{name}-ghostship-old");
    // Started before its policy is set: Podman before 5 can't set one.
    let back = |engine: &str, policy: &str| {
        format!(
            "{engine} rm -f {name}\n{engine} rename {old} {name}\n{engine} start {name}\n{engine} update --restart={policy} {name}"
        )
    };
    let docker = || back("docker", "unless-stopped");
    let podman = || back("podman", "always");
    let commands = match runs_as {
        RunsAs::RootQuadlet | RunsAs::UserQuadlet => return None,
        RunsAs::Docker => vec![docker()],
        RunsAs::Podman => vec![podman()],
        RunsAs::Compose | RunsAs::Other => vec![docker(), podman()],
    };
    let why = format!(
        "If the list of all containers (ps -a) has {old}, the old Ghostship is still set aside. This removes the new one and puts the old one back. Its data stays:"
    );
    Some((why, commands))
}

/// Opens Ghostship's file to take the automatic updates out.
pub fn stop_automatic(runs_as: RunsAs, unit: Option<&str>) -> Option<String> {
    let name = plain_name(unit);
    match runs_as {
        RunsAs::RootQuadlet => Some(format!(
            "sudo nvim /etc/containers/systemd/{name}.container\nsudo systemctl daemon-reload"
        )),
        RunsAs::UserQuadlet => Some(format!(
            "nvim ~/.config/containers/systemd/{name}.container\nsystemctl --user daemon-reload"
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_name_the_hosts_own_unit() {
        assert_eq!(
            start_again(RunsAs::UserQuadlet, Some("my-ghostship.service")),
            ["systemctl --user restart my-ghostship\nsystemctl --user status my-ghostship"]
        );
        assert_eq!(
            start_again(RunsAs::RootQuadlet, None),
            ["sudo systemctl restart ghostship\nsudo systemctl status ghostship"]
        );
        assert_eq!(start_again(RunsAs::Other, None).len(), 3);
        let (why, put_back) = set_aside(RunsAs::Docker, Some("agent")).unwrap_or_default();
        assert!(why.contains("agent-ghostship-old"));
        assert!(
            put_back
                .iter()
                .all(|text| text.contains("docker start agent"))
        );
        assert_eq!(put_back.len(), 1);
        assert_eq!(set_aside(RunsAs::RootQuadlet, None), None);
        assert_eq!(stop_automatic(RunsAs::Docker, None), None);
    }

    #[test]
    fn a_pin_is_named_where_the_host_told_it() {
        let status = Status {
            blocked: Some(Blocked::Pinned),
            pinned: Some("ghostship:0.0.7".to_owned()),
            ..Status::default()
        };
        assert!(blocked_now(&status).is_some_and(|said| said.contains("ghostship:0.0.7")));
        assert_eq!(blocked_now(&Status::default()), None);
    }
}
