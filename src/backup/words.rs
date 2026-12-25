//! The words of "backups on another disk" (#634).

pub const HEADING: &str = "Put the backups on another disk";
pub const INTRO: &str = "Pick a new, empty folder on the other disk. These are the finished lines for how Bottleship runs here, to copy to the computer it runs on.";
pub const INTRO_UNKNOWN: &str = "Pick a new, empty folder on the other disk. Bottleship can't tell how it runs here, so use the lines that fit.";
pub const FOLDER_LABEL: &str = "Folder on the other disk";
pub const FOLDER_HINT: &str = "The whole path, such as /mnt/usb/bottleship-backups. Nothing is saved: it only fills in the lines.";
pub const FOLDER_BUTTON: &str = "Fill in the lines";
pub const FOLDER_WRONG: &str = "That isn't a path these lines can use. Start with /, and use only letters without accents, digits, dots, dashes and underscores.";
pub const EXAMPLE_FOLDER: &str = "/mnt/usb/bottleship-backups";
pub const WITH_PODMAN: &str = "With Podman, as your own user";
pub const WITH_DOCKER: &str = "With Docker";
pub const COPY: &str = "Copy";
pub const COPIED: &str = "Copied";
pub const MAKE: &str = "Make the folder:";
pub const PODMAN_ADD: &str = "Add these under [Container] in this file:";
pub const DOCKER_ADD: &str = "Add these to the bottleship service in your compose.yaml:";
pub const DOCKER_MERGE: &str = "It already has a volumes: list. Add only the new line to that list, and the same for environment: if there is one.";
pub const ALREADY: &str = "If a line there already ends in :/backups, change its folder instead.";
pub const RESTART: &str = "Then start Bottleship again:";
pub const DOCKER_RESTART: &str = "Then, in the folder with compose.yaml:";
pub const AFTER: &str = "This note goes away once the backups are on another disk. Backups already made stay in the old folder.";
/// The folder's name inside the container.
pub const INSIDE: &str = "/backups";
pub const OWN_FILE: &str = "~/.config/containers/systemd/bottleship.container";
pub const ROOT_FILE: &str = "/etc/containers/systemd/bottleship.container";
pub const OWN_RESTART: &str =
    "systemctl --user daemon-reload && systemctl --user restart bottleship";
pub const ROOT_RESTART: &str = "sudo systemctl daemon-reload && sudo systemctl restart bottleship";
pub const DOCKER_UP: &str = "docker compose up -d";
