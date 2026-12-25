//! Ready-made steps for the Join pages editor, and the starter steps. Plain
//! words that fit any app or group: nothing here is about one kind of app.
//! English first; other languages come later.

use crate::welcome::Phase;

/// One ready-made step.
#[derive(Debug, Clone, Copy)]
pub struct Preset {
    pub key: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    pub phase: Phase,
    /// Made for one app: the editor asks which.
    pub for_app: bool,
}

pub const PRESETS: [Preset; 6] = [
    Preset {
        key: "house_rules",
        title: "House rules",
        body: "These are the rules for {site name}.\n\n- Be kind to the other people here.\n- Keep your password to yourself.\n- If you are not sure about something, ask the person who runs this site.",
        phase: Phase::Before,
        for_app: false,
    },
    Preset {
        key: "your_account",
        title: "Your account is ready",
        body: "Welcome to {site name}, {username}. The apps you can use are on the home page, and the menu on the left takes you to everything else.",
        phase: Phase::After,
        for_app: false,
    },
    Preset {
        key: "install_app",
        title: "Install the app",
        body: "Open {app name} at {app address}. Sign in with the username **{username}** and the password shown on your account page. It is shown only once, so save it somewhere safe.",
        phase: Phase::After,
        for_app: true,
    },
    Preset {
        key: "ask_help",
        title: "Ask for help",
        body: "If something does not work, or you are not sure how to do something, ask the person who runs {site name}. Nobody minds being asked.",
        phase: Phase::After,
        for_app: false,
    },
    Preset {
        key: "join_chat",
        title: "Join the chat",
        body: "People here talk in a chat. If you join it, your chat name is shared with the people who run this site, so they can tell who you are. You can leave whenever you like, and you do not have to join.",
        phase: Phase::After,
        for_app: false,
    },
    Preset {
        key: "make_request",
        title: "Make a request in {app name}",
        body: "Use {app name} at {app address} to ask for something to be added. Sign in with the username **{username}** and the password from your account page.",
        phase: Phase::After,
        for_app: true,
    },
];

/// The starter steps, in order: what a site with no steps starts from.
pub const STARTER: [&str; 3] = ["house_rules", "your_account", "ask_help"];

pub fn get(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.key == key)
}
