//! Ready-made settings for popular mail services (E7, 2026-11-15). A
//! preset fills in only the server, port and kind of encryption; the owner
//! still types their own username and password.

use super::Security;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    /// Stored in the settings and used in forms.
    pub key: &'static str,
    /// Empty for "your own server" and "other": the owner types it.
    pub host: &'static str,
    pub port: u16,
    pub security: Security,
}

/// Privacy-friendly services first (2026-12-03, #465): your own server,
/// Proton (end-to-end encrypted, through its Bridge), then Fastmail and Zoho,
/// then the big ones. Gmail is offered last of those (2026-12-04: taking
/// it away went too far): sending mail through it is the owner's own choice,
/// and only the server talks to Google, never a visitor's browser.
pub const PRESETS: [Preset; 8] = [
    // Stalwart, or any mail server of your own.
    Preset {
        key: "own",
        host: "",
        port: 587,
        security: Security::StartTls,
    },
    // Proton Mail is reached through Proton Mail Bridge on the same
    // network; its address is typed in, like your own server.
    Preset {
        key: "proton",
        host: "",
        port: 1025,
        security: Security::StartTls,
    },
    Preset {
        key: "fastmail",
        host: "smtp.fastmail.com",
        port: 465,
        security: Security::Tls,
    },
    Preset {
        key: "zoho",
        host: "smtp.zoho.com",
        port: 465,
        security: Security::Tls,
    },
    Preset {
        key: "icloud",
        host: "smtp.mail.me.com",
        port: 587,
        security: Security::StartTls,
    },
    Preset {
        key: "outlook",
        host: "smtp-mail.outlook.com",
        port: 587,
        security: Security::StartTls,
    },
    Preset {
        key: "gmail",
        host: "smtp.gmail.com",
        port: 587,
        security: Security::StartTls,
    },
    Preset {
        key: "other",
        host: "",
        port: 587,
        security: Security::StartTls,
    },
];

/// The preset stored as `key`, if there is one.
pub fn preset(key: &str) -> Option<Preset> {
    PRESETS.into_iter().find(|preset| preset.key == key)
}
