//! The words of "Several, through Portainer" on Settings → Host settings (0.0.6).

pub const ADD_HOSTS: &str = "Add hosts";
pub const WAYS: &str = "How to add hosts";
pub const WAY_ONE: &str = "One host";
pub const WAY_SEVERAL: &str = "Several, through Portainer";
pub const STEPS: [&str; 3] = ["Connect", "Choose hosts", "Done"];

pub const INTRO: &str = "If Portainer already reaches your hosts, it can start Ghostship on all of them. Nothing to type on any host.";
pub const ADDRESS: &str = "Portainer's address";
pub const ADDRESS_HINT: &str = "As Bottleship reaches it.";
pub const ADDRESS_BAD: &str = "Give Portainer's address, like https://192.168.1.20:9443";
pub const TOKEN: &str = "Access token";
pub const TOKEN_HINT: &str =
    "In Portainer: your name, My account, Access tokens. Use an administrator's.";
pub const TOKEN_MISSING: &str = "Paste the access token.";
pub const TOKEN_NOTE: &str = "The token can control every host in Portainer. Bottleship uses it for this and forgets it: it is never saved. Remove it in Portainer afterwards.";
pub const FIND: &str = "Find my hosts";

pub const CERTIFICATE_HEADING: &str = "Is this your Portainer?";
pub const CERTIFICATE: &str = "Its certificate is its own, which is usual for Portainer. The token hasn't been sent yet. The certificate's fingerprint:";
pub const CERTIFICATE_YES: &str = "Yes, find my hosts";

pub const COL_HOST: &str = "Host";
pub const COL_RUNS: &str = "Runs";
pub const COL_CONTAINERS: &str = "Containers";
pub const COL_STATE: &str = "State";
pub const COL_DISKS: &str = "Disks found";
pub const COL_DRIVES: &str = "Drive health";
pub const DOCKER: &str = "Docker";
pub const PODMAN: &str = "Podman, as root";
pub const PODMAN_OWN_USER: &str = "Podman, as an ordinary user";
pub const DOCKER_OWN_USER: &str = "Docker, as an ordinary user";

pub const READY: &str = "Ready";
pub const ALREADY: &str = "Already in Bottleship";
pub const HAS_GHOSTSHIP: &str = "Already runs Ghostship";
pub const NOT_REACHED: &str = "Portainer can't reach it";
pub const OWN_USER: &str = "Add this one by itself";
pub const NOT_LINUX: &str = "Not a Linux host";

pub const NONE_FOUND: &str = "Portainer has no Docker or Podman hosts this token may see.";
pub const NONE_READY: &str = "There is no host to add.";
pub const MAY: &str = "What Bottleship may do on them";
pub const MAY_LOOK: &str = "Only look";
pub const MAY_CARE: &str = "Look, start, stop and restart";
pub const MAY_EACH: &str = "Choose each one";
pub const MAY_HINT: &str = "You can change this for each host later.";
pub const MAY_EACH_HINT: &str =
    "What needs more set up on the host isn't in this list: each host's page shows how.";
pub const OUR_ADDRESS: &str = "Bottleship's address, as those hosts reach it";
pub const WHAT_HAPPENS: &str = "On each ticked host, Portainer downloads Ghostship, looks up the disks with a small helper (busybox, removed again), and starts it. Nothing else there is changed. Seeing containers gives Ghostship full control of the apps on that host.";
/// The rest of what each of these hosts gives from the start (#628).
pub const LOOKS_ALWAYS: &str = "Where a host has them, Ghostship also gets its system logs (they can hold passwords) and Suricata's to look at, and with Docker the system bus. They stay off until you turn them on with that host's code, but here they can't be left out. To leave them out, add the host under One host. With Docker, AppArmor's protection is also off for Ghostship, so that the bus works on Ubuntu.";
pub const BACK: &str = "Back";
pub const NONE_TICKED: &str = "Tick at least one host.";
pub const NOTHING_ALLOWED: &str = "Tick at least one thing Bottleship may do.";
/// True of every host added this way, Docker or Podman, whatever is ticked.
pub const SOCKET_ALWAYS: &str = "Ghostship gets the container socket on each of these hosts, whatever you choose above. Whoever holds it can do anything on that host. For a host that should only give readings, add it under One host instead: the page with its file says which lines to leave out.";

pub const WORKING: &str =
    "Adding your hosts. This page follows along; you can leave it, and it goes on.";
pub const STAGE_WAITING: &str = "Waiting its turn";
pub const STAGE_DOWNLOAD: &str = "Downloading Ghostship";
pub const STAGE_DISKS: &str = "Looking up the disks";
pub const STAGE_START: &str = "Starting Ghostship";
pub const STAGE_PAIR: &str = "Waiting for it to connect";
pub const CONNECTED: &str = "Connected";
pub const NOT_ADDED: &str = "Not added";
pub const FORGOTTEN: &str = "The token is forgotten. You can remove it in Portainer now.";
pub const DRIVES_NOT_SET_UP: &str = "Not set up";
pub const DRIVES_NOTE: &str =
    "Drive health needs one small timer on each host. Each host's page shows how.";
pub const RESTART_COMMAND: &str = "sudo systemctl enable podman-restart.service";
pub const SEE_HOSTS: &str = "See my hosts";
pub const GONE: &str = "Bottleship has forgotten that token. Connect again to go on.";

pub const TOKEN_REFUSED: &str = "Portainer didn't take that token.";
pub const NOT_PORTAINER: &str = "Something answers there, but it isn't Portainer.";
pub const OLD_CODE: &str = "Bottleship couldn't add it.";
pub const LOOK_FAILED: &str = "Portainer couldn't look up the host's disks";
pub const DOWNLOAD_FAILED: &str = "Portainer couldn't download Ghostship";
pub const START_FAILED: &str = "Portainer couldn't start Ghostship";
pub const NO_SOCKET: &str = "The container socket isn't where Docker or Podman usually has it";
pub const STOPPED: &str = "It stopped before it was done. Try again.";
pub const LEFT_BEHIND: &str = "Its Ghostship container couldn't be removed again; remove it in Portainer before trying again.";

pub fn runs(podman: bool, own_user: bool) -> &'static str {
    match (podman, own_user) {
        (true, false) => PODMAN,
        (false, false) => DOCKER,
        (true, true) => PODMAN_OWN_USER,
        (false, true) => DOCKER_OWN_USER,
    }
}

pub fn running(count: u64) -> String {
    format!("{count} running")
}

/// "Add 3 hosts": before and after the number, which the page's script keeps
/// right.
pub fn add_button(count: usize) -> (&'static str, &'static str) {
    ("Add", if count == 1 { "host" } else { "hosts" })
}

pub fn unreachable(why: &str) -> String {
    format!("Portainer couldn't be asked: {why}.")
}

pub fn answered(status: u16) -> String {
    format!("it answered with error {status}")
}

pub fn because(what: &str, why: &str) -> String {
    format!("{what}: {why}")
}

pub fn connected(done: usize, all: usize) -> String {
    if all == 1 {
        return if done == 1 {
            "Your host is connected.".to_string()
        } else {
            "Your host isn't connected.".to_string()
        };
    }
    format!("{done} of {all} hosts are connected.")
}

pub fn disks(names: &[String]) -> String {
    format!("{}: {}", names.len(), names.join(", "))
}

pub fn not_connected(address: &str, said: &str) -> String {
    let start = format!(
        "Ghostship started there but didn't connect to {address}, so it was removed again."
    );
    if said.is_empty() {
        start
    } else {
        format!("{start} It said: {said}")
    }
}

pub fn try_again(failed: &[&str]) -> String {
    match failed {
        [one] => format!("Try {one} again"),
        _ => format!("Try {} hosts again", failed.len()),
    }
}

/// Podman starts containers again after a restart of the host only with its
/// own service on, which these hosts don't have.
pub fn restart_note(hosts: &[&str]) -> String {
    format!(
        "Podman doesn't start containers again after a host restarts until its own service for that is on. Run this once on {}:",
        hosts.join(", ")
    )
}
