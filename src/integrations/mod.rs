//! The integration engine (step 30, `s51`, `f109`): app integrations as data.
//!
//! An integration is a JSON file (`integrations/<key>.json`) that picks from
//! what this engine offers: a sign-in style, the requests to make on the app
//! connection's own address, a reader for the answer, and how to turn rows
//! into a tile's lines. Nothing in a file runs as code: unknown fields are
//! refused, templates use a fixed menu ([`template`]), and every request is
//! built from the app connection (step 29: keys only to their own address,
//! pinned certificates).
//!
//! The four first apps (Jellyfin, Pi-hole, Sonarr, Radarr) are files here
//! and give exactly the answers their Rust used to.

pub mod cameras;
pub mod custom;
pub mod devices;
pub mod queries;
pub mod readers;
pub mod registry;
pub mod requests;
pub mod template;
pub mod warrior;

use serde::Deserialize;
use serde_json::Value;

use crate::fetch::{self, FetchError, Request};
use crate::widgets::apps::Target;
use crate::widgets::{Line, Problem};
use template::Context;

pub mod act;
mod check;
#[cfg(test)]
use check::path_ok;
pub(crate) use check::plain_path_ok;
use check::{accounts_built_in_only, check};

/// The format this Bottleship reads.
pub const FORMAT: u32 = 1;
/// The largest integration file.
pub const MAX_FILE_BYTES: usize = 64 * 1024;
const MAX_READS: usize = 8;
const MAX_LINES_PER_READ: usize = 8;
const MAX_WORDS: usize = 160;
const MAX_ACTIONS: usize = 16;
/// The most entries in a line's `require`, `main`, `detail` or `soonest`
/// (review, 2026-11-18: one file must not be able to make a line cost
/// millions of lookups).
const MAX_PER_LIST: usize = 8;
/// The most rows read from one answer, and lines made from one read.
const MAX_ROWS: usize = 500;
/// The most sums one read makes, and the most rows a summary counts and
/// adds up (answers are at most 1 MB anyway).
const MAX_SUMS: usize = 8;
/// The longest value a read's `match` looks for.
const MAX_MATCH_BYTES: usize = 256;
const MAX_SUMMARY_ROWS: usize = 20_000;
const MAX_LINES_MADE: usize = 200;
/// `not_before` may reach at most a year either way.
const MAX_NOT_BEFORE: i64 = 366 * 24 * 3600;

/// The views an integration may have, and the most reads of one.
pub const VIEWS: [&str; 18] = [
    // The numbers a graph item keeps over time (#585).
    "graph",
    "downloads",
    // A media server's library counts (widget faces, part 2).
    "library",
    // A list of what is playing (widget faces, part 3). No built-in app has
    // one now; the name stays so an integration someone saved with it loads.
    "playing",
    "missing",
    "queue",
    "latest",
    "blocking",
    // The air quality's (s65).
    "aqi",
    "eu",
    "us",
    "uv",
    "pollutants",
    "pollen",
    // GeoMetrikks' numbers and countries over a day, a week, a month.
    "visitors_24h",
    "visitors_7d",
    "visitors_30d",
    // Proxmox guests on the Network Workloads tab (Scanopy L2).
    "workloads",
];
const MAX_VIEW_READS: usize = 2;

/// What makes a container this app (#522).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Find {
    /// Exact image names, as [`image_name`] writes them.
    #[serde(default)]
    pub images: Vec<String>,
    /// The port it answers on inside its container.
    #[serde(default)]
    pub port: Option<u16>,
    /// Where in the app to find its key, for the Add form.
    #[serde(default)]
    pub key_hint: String,
}

/// What the forms ask for when an app is connected: as many boxes as the
/// app takes, called what the app calls them (`docs/SIGN-IN.md`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// None, one, or two. Two are saved as one key, with `join` between.
    pub boxes: Vec<String>,
    /// Where in the app to find or make it.
    #[serde(default)]
    pub hint: String,
    /// `:` (the default) or `=`.
    #[serde(default)]
    pub join: Option<String>,
    /// The app asks for nothing as it comes: the boxes stay folded away.
    #[serde(default)]
    pub optional: bool,
    /// Not a secret (a place, a stock symbol): typed where it can be read.
    #[serde(default)]
    pub plain: bool,
    /// A second way that also works, offered under a link.
    #[serde(default)]
    pub other: Option<OtherWay>,
}

/// A name and a password, for an app whose one box is the better way. Built-in
/// files only.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OtherWay {
    pub boxes: Vec<String>,
    #[serde(default)]
    pub hint: String,
    pub sign_in: SignIn,
}

/// The longest name of a box, and the longest hint.
pub const MAX_BOX_LABEL_CHARS: usize = 40;
pub const MAX_BOX_HINT_CHARS: usize = 250;

/// The most image names one app may list, and the longest.
pub const MAX_FIND_IMAGES: usize = 10;
pub const MAX_FIND_IMAGE_CHARS: usize = 200;

/// An image as one name: lower case, without a `docker.io/` or `library/`
/// start, tag or digest. A registry with a port (`reg:5000/a/b:1`) keeps it.
pub fn image_name(image: &str) -> String {
    let lower = image.trim().to_lowercase();
    let no_digest = lower.split('@').next().unwrap_or("");
    // A tag is a colon after the last slash.
    let name = match (no_digest.rfind(':'), no_digest.rfind('/')) {
        (Some(colon), Some(slash)) if colon > slash => &no_digest[..colon],
        (Some(colon), None) => &no_digest[..colon],
        _ => no_digest,
    };
    let name = name.strip_prefix("docker.io/").unwrap_or(name);
    let name = name.strip_prefix("library/").unwrap_or(name);
    name.to_string()
}

/// The two boxes as the first 0.0.7 builds wrote them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct NamePassword {
    #[serde(default)]
    name_label: Option<String>,
    #[serde(default)]
    password_label: Option<String>,
    #[serde(default)]
    hint: String,
}

impl From<NamePassword> for Ask {
    fn from(old: NamePassword) -> Self {
        Ask {
            boxes: vec![
                old.name_label.unwrap_or_else(|| "User name".into()),
                old.password_label.unwrap_or_else(|| "Password".into()),
            ],
            hint: old.hint,
            ..Ask::default()
        }
    }
}

/// The library apps' own files, by key.
const LIBRARY_FILES: [(&str, &str); 4] = [
    (
        "adguardhome",
        include_str!("../../library/adguardhome/integrations/adguardhome.json"),
    ),
    (
        "bazarr",
        include_str!("../../library/bazarr/integrations/bazarr.json"),
    ),
    (
        "evershop",
        include_str!("../../library/evershop/integrations/evershop.json"),
    ),
    (
        "transmission",
        include_str!("../../library/transmission/integrations/transmission.json"),
    ),
];

/// What an app signs in with, where it asks for something and none is saved:
/// the words for "it still needs one".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Login {
    /// A file that doesn't say what it asks for.
    Key,
    NameAndPassword,
    /// One thing, by the app's name for it.
    One(String),
    /// Two that aren't a name and a password.
    Two(String, String),
}

/// An integration, read and checked.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Integration {
    pub format: u32,
    pub key: String,
    pub name: String,
    pub version: String,
    /// The app needs a key or password to answer.
    #[serde(default)]
    pub needs_key: bool,
    /// What the forms ask for. Left out: one "Key or password" box.
    #[serde(default)]
    pub ask: Option<Ask>,
    /// What the first 0.0.7 builds said in place of `ask`: every custom app
    /// with a name and a password kept this, and a plugin's file written
    /// from their documentation may. Read into `ask` ([`read_any`]).
    #[serde(default)]
    name_and_password: Option<NamePassword>,
    #[serde(default)]
    pub sign_in: SignIn,
    /// Empty only for a recognise-only file (see [`Integration::recognise_only`]).
    #[serde(default)]
    pub reads: Vec<Read>,
    /// More that board items can ask the app for, by name ([`VIEWS`]): what
    /// it is downloading, what is missing, what is new (64f). Read only for
    /// an item that shows it, and held to the same rules as `reads`.
    #[serde(default)]
    pub views: std::collections::BTreeMap<String, Vec<Read>>,
    /// Translatable sentences, by key (English here; f08 adds others).
    #[serde(default)]
    pub words: std::collections::BTreeMap<String, String>,
    /// What the app can be asked to do (format only in this step; running
    /// them needs the `act_on_app` capability, a later step).
    #[serde(default)]
    pub actions: Vec<Action>,
    /// How to make and remove a member's account in the app (step 37):
    /// onboarding invites and app requests use it.
    #[serde(default)]
    pub accounts: Option<Accounts>,
    /// Shows what people watch, listen to or owe: a new tile for it that
    /// would show to the whole dashboard is made admins-only instead
    /// (plan, step 45). The admin can widen it on the tile afterwards.
    #[serde(default)]
    pub private: bool,
    /// Seconds between reads, when the app limits how often it may be
    /// asked (Vaultwarden's admin sign-in: 3 at once, then one more each 5
    /// minutes). 30 to 86,400;
    /// absent: every 30 seconds, like any widget.
    #[serde(default)]
    pub every: Option<u64>,
    /// How to recognize the app among a machine's containers (#522): exact
    /// image names, and the port it usually answers on. Finding only ever
    /// suggests; adding is the admin's click.
    #[serde(default)]
    pub find: Option<Find>,
    /// Headers sent as they are with every request (Nextcloud's
    /// `OCS-APIRequest: true`). Built-in files only (plan review,
    /// 2026-11-19: an uploaded file could send a proxy's sign-in header).
    #[serde(default)]
    pub headers: Vec<FixedHeader>,
    /// The app's own health page (issue #60): a new uptime check on a
    /// connection of this kind asks it instead of the front page. Only a
    /// plain `GET`, never with the key; an admin can change it on Settings,
    /// Uptime.
    #[serde(default)]
    pub health: Option<Health>,
    /// Asked before every read: what the key must be like (GeoMetrikks: a
    /// key that can only read). If it isn't, nothing is read and the item
    /// says the key can do too much.
    #[serde(default)]
    pub key_check: Option<KeyCheck>,
    /// What the app keeps about people, for the privacy notice (privacy
    /// round 2). Built-in files only; every sentence has evidence.
    #[serde(default)]
    pub privacy: Option<PrivacySheet>,
}

impl Integration {
    /// What to ask for when a connection to this app has nothing saved.
    pub fn login(&self) -> Option<Login> {
        match self.ask.as_ref().map(|ask| ask.boxes.as_slice()) {
            Some([]) => None,
            Some([one]) => Some(Login::One(one.clone())),
            Some([_, second]) if second.ends_with("assword") => Some(Login::NameAndPassword),
            Some([first, second, ..]) => Some(Login::Two(first.clone(), second.clone())),
            None => (self.needs_key || !matches!(self.sign_in, SignIn::None)).then_some(Login::Key),
        }
    }

    /// A library app installed before 0.0.7 keeps the file it came with,
    /// which says nothing about its boxes. Bottleship's own file does, where
    /// both sign in the same way: an admin's file in its place stays as it is.
    pub(crate) fn borrow_ask(&mut self) {
        if self.ask.is_some() {
            return;
        }
        self.ask = LIBRARY_FILES
            .iter()
            .find(|(key, _)| *key == self.key)
            .and_then(|(_, text)| read_any(text.as_bytes()).ok())
            .filter(|own| own.sign_in_shown() == self.sign_in_shown())
            .and_then(|own| own.ask);
    }

    /// The app as it is signed in to with `key`. Where two ways work, the
    /// saved key's shape says which: a name and a password are saved
    /// `name:password`, and no key or token holds a colon.
    pub fn signing_in_with(&self, key: &str) -> std::borrow::Cow<'_, Self> {
        match self.ask.as_ref().and_then(|ask| ask.other.as_ref()) {
            Some(other) if key.contains(':') => {
                let mut acting = self.clone();
                acting.sign_in = other.sign_in.clone();
                std::borrow::Cow::Owned(acting)
            }
            _ => std::borrow::Cow::Borrowed(self),
        }
    }
}

/// What an app records about each person, in short sentences the privacy
/// notice shows when the app runs on this server.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PrivacySheet {
    /// What it records, one sentence each (1 to 6).
    pub records: Vec<String>,
    /// Why it records it.
    pub why: String,
    /// For how long, as its documentation says.
    pub how_long: String,
    /// Where Bottleship may read the app's own limit, in days.
    #[serde(default)]
    pub limit_read: Option<LimitRead>,
    /// Members have their own account in the app.
    pub member_accounts: bool,
    /// Where each sentence comes from: `<note file id>#<evidence id>`.
    pub evidence: Vec<String>,
}

/// Where the app's own limit for keeping records can be read.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LimitRead {
    /// A plain path on the app.
    pub path: String,
    /// The field in the answer holding the number of days.
    pub field: String,
}

impl Integration {
    /// An app Bottleship only recognises (it has no way to connect to it
    /// yet): no reads, an image to find and a privacy sheet. It is listed on
    /// the privacy notice and never offered for adding.
    pub fn recognise_only(&self) -> bool {
        self.reads.is_empty()
    }
}

/// A check of the key itself, asked with it before every read
/// (2026-11-30; review: a key that can write must never be used).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyCheck {
    /// A plain path on the app (an action's path rules).
    pub path: String,
    /// Templates that must all fill in from the answer.
    pub expect: Vec<String>,
}

/// An app's own health page, for uptime checks (issue #60).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    /// A plain path on the connection's address (the rules of an action's
    /// path: no placeholders, no host, no `..`).
    pub path: String,
    /// A word the answer must hold (`ok`), on its own, not inside another
    /// word ([`crate::uptime::health::holds_word`]).
    #[serde(default)]
    pub expect: Option<String>,
    /// Asked instead when `path` answers 404, like a read's `or_path`.
    /// Built-in files only.
    #[serde(default)]
    pub or_path: Option<String>,
}

/// A header with fixed words: no placeholders, never the key.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixedHeader {
    pub name: String,
    pub value: String,
}

/// The most fixed headers, and the longest value.
const MAX_FIXED_HEADERS: usize = 4;
const MAX_FIXED_HEADER_VALUE: usize = 100;

/// Making and removing accounts (step 37; step 45d adds the parts marked
/// built-in only).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accounts {
    /// `POST` to a plain path (or, built-in only, a checked `PUT`); `body`
    /// is JSON with `{username}`, `{password}`, `{email}` and (built-in
    /// only) `{domain}`, filled in as escaped JSON text; `id` is where the
    /// new account's id is in the answer, or (built-in only) `{username}`
    /// to keep the name itself.
    pub create: AccountCall,
    /// `DELETE`/`POST` to a path with `{id}`; or, with `style: lock`
    /// (built-in only), `POST`/`PUT`/`PATCH` that switches it off and keeps
    /// what it holds (a body may use `{password}`: a new random one that
    /// Bottleship never keeps).
    pub remove: AccountCall,
    /// The app signs people in with their email (Immich, Komga): the
    /// member's app page says which address to use.
    #[serde(default)]
    pub needs_email: bool,
    /// Offered only to members with a confirmed email (Vaultwarden's
    /// invite is a message to that address).
    #[serde(default)]
    pub confirmed_email_only: bool,
    /// Names, besides Bottleship's own list, never made in this app.
    #[serde(default)]
    pub reserved: Vec<String>,
    /// A sign-in for making and removing accounts when the app's reads need
    /// none (PeerTube's public statistics). Built-in only.
    #[serde(default)]
    pub sign_in: Option<SignIn>,
    /// What the member's Apps page shows as their sign-in, with `{username}`
    /// and `{domain}` (Stalwart: `robin@example.org`). Built-in only.
    #[serde(default)]
    pub login: Option<String>,
    /// The app takes a username with spaces ("john smith"), so a member
    /// named "John Smith" keeps the space there (Jellyfin). Other apps get
    /// "john_smith". Set only after checking against the real app.
    #[serde(default)]
    pub spaces_in_login: bool,
    /// What an invite may choose for the account it makes (downloads, live
    /// TV, devices at once, libraries): applied right after the account is
    /// made. Built-in only.
    #[serde(default)]
    pub options: Option<AccountOptions>,
    /// Sets an account's password to a new one an admin is shown once:
    /// `POST`/`PUT`/`PATCH` to a path with `{id}`, a JSON `body` with
    /// `{password}`. Only apps that can do it have one. Built-in only.
    #[serde(default)]
    pub password: Option<AccountCall>,
    /// An app that can hand sign-in to another service, and then makes no
    /// accounts itself (Synapse with MAS). Built-in only.
    #[serde(default)]
    pub elsewhere: Option<Elsewhere>,
}

/// How an app says its sign-in is with another service.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Elsewhere {
    /// A `GET` that needs no key and answers only when it is so.
    pub path: String,
    /// The answer's text field that must hold something.
    pub field: String,
    /// What the `error` of a refused account (403) then contains; any other
    /// 403 stays a refused key.
    pub refusal: String,
}

/// Choices an invite can make for an app account (Stage 5, 2026-12-18),
/// changed in the account as the app holds it, right after it is made. The
/// app's own account answer is read, one part of it (`object`, Jellyfin's
/// `Policy`) is changed and sent back.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountOptions {
    /// `GET` with `{id}`: the account as the app holds it.
    pub read: String,
    /// The part of that answer to change and send back.
    pub object: String,
    /// `POST` with `{id}`: the changed part.
    pub write: String,
    pub choices: Vec<AccountChoice>,
    /// Which libraries the account may open, read from the app.
    #[serde(default)]
    pub libraries: Option<LibraryChoice>,
}

/// One yes/no or number the admin can set on an invite.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountChoice {
    pub key: String,
    /// In the words the admin reads, in English.
    pub label: String,
    pub kind: ChoiceKind,
    /// What the app does when nothing is chosen: 1 or 0 for a yes/no.
    #[serde(default)]
    pub default: i64,
    /// The field in `object` that holds it.
    pub set: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoiceKind {
    Toggle,
    Number,
}

/// Where the app lists its libraries and which fields of `object` say what
/// the account may open.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryChoice {
    /// `GET`: the list, as an array.
    pub path: String,
    /// The field of each row with its name, and the one with its id.
    pub name: String,
    pub id: String,
    /// The yes/no field in `object` that means "every library"; set to no
    /// when some are chosen.
    pub all: String,
    /// The field in `object` that lists the chosen libraries' ids.
    pub list: String,
}

/// The most a number choice (devices at once) may be.
pub const CHOICE_NUMBER_MAX: i64 = 1000;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountCall {
    /// Not needed for `style: by_hand`, which sends nothing.
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub body: Option<String>,
    /// Instead of `body`: form fields (Nextcloud's OCS). Built-in only.
    #[serde(default)]
    pub body_form: Option<std::collections::BTreeMap<String, String>>,
    #[serde(default)]
    pub id: Option<String>,
    /// For a `PUT` create (Synapse's admin API, which also *changes* an
    /// existing user): the same path is asked with `GET` first and the
    /// create goes on only if the answer is a 404 whose `field` is `is`;
    /// the `PUT` must then answer 201. Built-in only.
    #[serde(default)]
    pub absent: Option<Absent>,
    /// For `remove`: delete (default) or lock.
    #[serde(default)]
    pub style: RemoveStyle,
    /// For a create: the app's list of accounts, asked first; if any row's
    /// `field` equals the new name, ignoring case, nothing is made
    /// ([`Problem::Taken`]). For apps that would make `PROBE` beside
    /// `probe` (Audiobookshelf, live check 2026-11-20). Built-in only.
    #[serde(default)]
    pub unique: Option<Unique>,
    /// The call is a JMAP request (Stalwart 1.x): the app answers 200 for
    /// every method-level result, so the answer's own errors are read, and
    /// exactly the one answer asked for is accepted. Built-in only.
    #[serde(default)]
    pub jmap: bool,
    /// For a JMAP create: the mail domain's id is asked first and fills
    /// `{domain_id}` in the create body. Built-in only.
    #[serde(default)]
    pub domain_id: Option<DomainId>,
    /// For a create: a code good for one new account is made first, with the
    /// connection's key, and fills `{once}` in the body (Tuwunel's
    /// registration tokens). One left over is deleted. Built-in only.
    #[serde(default)]
    pub once: Option<Once>,
    /// How the id the app gives back must start, ignoring case, with
    /// `{username}` and `{domain}`: an answer naming somebody else's account
    /// is never kept, or removing this member would lock that one. Built-in
    /// only.
    #[serde(default)]
    pub id_starts: Option<String>,
    /// How the app says a name is taken: an error answer whose `field` is
    /// `is` is [`Problem::Taken`]. Built-in only.
    #[serde(default)]
    pub taken: Option<Absent>,
}

impl Accounts {
    /// Whether making an account needs the connection's account domain
    /// (a Matrix server name, a mail domain).
    pub fn uses_domain(&self) -> bool {
        let named = |text: &String| text.contains("{domain}");
        self.create.path.contains("{domain}")
            || self.login.as_ref().is_some_and(named)
            || self
                .create
                .domain_id
                .as_ref()
                .is_some_and(|domain| named(&domain.body))
            || self.create.body.as_ref().is_some_and(named)
            || self
                .create
                .body_form
                .as_ref()
                .is_some_and(|form| form.values().any(named))
    }
}

/// Making a code that lets one new account be made.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Once {
    pub path: String,
    /// JSON, sent as it is.
    pub body: String,
    /// Where in the answer the code is.
    pub at: String,
    /// Deleted (with `{once}` filled in) when no account was made.
    pub undo: String,
}

/// Asking an app for a domain's id before making an account in it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainId {
    /// JSON with only `{domain}`, posted to the create path.
    pub body: String,
    /// Where in the answer the ids are: exactly one must be there.
    pub at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unique {
    pub path: String,
    /// Where the rows are (`""`: the answer is the list).
    pub rows: String,
    pub field: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Absent {
    pub field: String,
    pub is: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoveStyle {
    #[default]
    Delete,
    Lock,
    /// Nothing is sent: the admin is given a to-do to lock the account in
    /// the app (a key that can only make accounts, Stalwart). Built-in only.
    ByHand,
}

/// How Bottleship proves itself to the app. The key always comes from the
/// app connection, never from the file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, tag = "style", rename_all = "snake_case")]
pub enum SignIn {
    #[default]
    None,
    /// The key in a header; `value` is a template where `{key}` is the key
    /// (default: the key alone).
    Header {
        name: String,
        #[serde(default)]
        value: Option<String>,
    },
    /// The key in a query parameter.
    Query { name: String },
    /// The key is a place, `latitude,longitude` (and `,F` for Fahrenheit),
    /// kept rounded to 1 decimal (about 10 km): sent as `?latitude=…&longitude=…`
    /// (Open-Meteo's weather, step 45e). Built-in files only.
    Place,
    /// The key is one short plain value (a stock symbol, a game server's
    /// name, `owner/repo`) and goes into each read's path where `{key}`
    /// stands ([`path_key_ok`] says what it may hold). Built-in files only.
    Path,
    /// `Authorization: Bearer <key>`.
    Bearer,
    /// `Authorization: Basic`, the key being `user:password`.
    Basic,
    /// The key as one posted form field (Matomo's `token_auth`): every read
    /// is sent as a `POST` with the body `name=key`, so the key never lands
    /// in the app's access log. Built-in files only.
    PostField { name: String },
    /// Sign in first: send JSON with the key, keep a token from the answer,
    /// send it as a header, sign out afterwards. With no key saved, the
    /// sign-in is skipped (some apps are open).
    Login {
        path: String,
        /// JSON with `{key}` where the key goes, or `{username}` and
        /// `{password}` for a `username:password` key (sent escaped).
        body: String,
        /// Where in the answer it says the sign-in worked (must be `true`).
        #[serde(default)]
        valid: Option<String>,
        /// Where in the answer the token is (none with `into: cookie`).
        #[serde(default)]
        token: String,
        /// The header the token goes in (with `into: header`).
        #[serde(default)]
        header: Option<String>,
        /// What the header says, with `{token}` where the token goes
        /// (EverShop: `Bearer {token}`). Absent: the token as it is.
        #[serde(default)]
        value: Option<String>,
        /// Where the token goes: a header, or (OpenWrt's `ubus`) inside what
        /// each read posts, as `{token}` (built-in files only); or, with
        /// `cookie` (UniFi), there is no token: the cookies the answer sets
        /// go back on every read.
        #[serde(default)]
        into: TokenInto,
        /// Where to sign out (`DELETE`), if anywhere.
        #[serde(default)]
        sign_out: Option<String>,
        /// The sign-in is a `POST` with no body and the key, a
        /// `username:password`, as `Authorization: Basic` (Wazuh). Needs
        /// `into: header`; the body is empty. Built-in files only.
        #[serde(default)]
        basic: bool,
    },
    /// Sign in with a form (qBittorrent): the key is `username:password`;
    /// the cookies the answer sets go back on every read. Refused when the
    /// answer sets none.
    Form {
        path: String,
        #[serde(default = "SignIn::username_field")]
        username_field: String,
        #[serde(default = "SignIn::password_field")]
        password_field: String,
        /// Post the whole key as this one field instead of a username and
        /// password (Vaultwarden's admin page: `token`).
        #[serde(default)]
        token_field: Option<String>,
        /// The answer is plain text lines (`Auth=abc`, FreshRSS's
        /// `ClientLogin`): keep one line's value and send it in a header,
        /// instead of cookies. Not with `token_field` or `sign_out`.
        /// Built-in files only.
        #[serde(default)]
        text_token: Option<TextToken>,
        /// Where to sign out (`POST`): only the sign-in path with its last
        /// part `logout`.
        #[serde(default)]
        sign_out: Option<String>,
    },
    /// Two-step OAuth with a password (PeerTube): `GET client` hands out the
    /// app's own client id and secret; `POST token` (a form) trades them and
    /// the key's `username:password` for an access token, sent as Bearer.
    /// `revoke` (`POST`) ends it afterwards. Built-in files only.
    OauthPassword {
        client: String,
        #[serde(default = "SignIn::client_id_field")]
        client_id: String,
        #[serde(default = "SignIn::client_secret_field")]
        client_secret: String,
        token: String,
        #[serde(default = "SignIn::access_token_field")]
        access_token: String,
        #[serde(default)]
        revoke: Option<String>,
    },
    /// TP-Link's Omada controller, its own Open API: the key is
    /// `client id:client secret`. Asks the controller its id
    /// (`GET /api/info`), trades the client for a token, sent as
    /// `AccessToken=`, and takes the first site. `{omada}` and `{site}` in a
    /// read's path are those two ids. Built-in files only.
    Omada,
}

/// A sign-in answer that is plain text lines: the value of one line, sent in
/// a header (see [`SignIn::Form`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextToken {
    /// The line's name: `Auth` for `Auth=abc`.
    pub line: String,
    /// The header the value goes in.
    pub header: String,
    /// What the header says, with `{token}` once (`GoogleLogin auth={token}`).
    /// Absent: the value as it is.
    #[serde(default)]
    pub value: Option<String>,
}

/// Where a [`SignIn::Login`] token goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenInto {
    #[default]
    Header,
    Body,
    Cookie,
}

/// The longest token a sign-in may hand out for a posted body.
const MAX_BODY_TOKEN: usize = 256;

impl SignIn {
    fn username_field() -> String {
        "username".to_string()
    }
    fn password_field() -> String {
        "password".to_string()
    }
    fn client_id_field() -> String {
        "client_id".to_string()
    }
    fn client_secret_field() -> String {
        "client_secret".to_string()
    }
    fn access_token_field() -> String {
        "access_token".to_string()
    }
}

/// The most cookies a form sign-in keeps, and their size in all.
const MAX_COOKIES: usize = 4;
const MAX_COOKIE_BYTES: usize = 4096;
/// The largest JSON a read may post.
const MAX_POST_BYTES: usize = 4096;

/// One request and what to make of its answer.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    /// A path and query on the connection's address, with `{time:±N}`
    /// placeholders (seconds from now, as `2026-11-18T07:00:00Z`).
    pub path: String,
    #[serde(default = "Reader::json")]
    pub reader: Reader,
    /// Where the rows are (`""`: the answer is the list). Absent: the
    /// answer is one row.
    #[serde(default)]
    pub rows: Option<String>,
    /// The rows are an object's entries (OpenWrt's host hints, keyed by
    /// hardware address): each entry is a row, with its name in this field.
    #[serde(default)]
    pub keyed: Option<String>,
    /// Only the rows whose fields say this (step 49: `{"labels.code": "5*"}`,
    /// a Prometheus series of 5xx answers). A value is matched exactly, or
    /// as a start when it ends in `*`. Every pair must match. At most
    /// [`MAX_PER_LIST`], and only with `rows`.
    #[serde(default, rename = "match")]
    pub matching: std::collections::BTreeMap<String, String>,
    /// Instead of a line per row, one row `{"count": <how many rows>}`
    /// (step 31: "12 indexers").
    #[serde(default)]
    pub summary: bool,
    /// With `summary`: totals over every row of the answer, each under its
    /// name in the summary row (`{"down": "dlspeed"}` → `{down|speed}`).
    /// Only what is a number is added. With rows but no number in any of
    /// them, the total is missing, not 0; with no rows it is 0. At most
    /// [`MAX_SUMS`].
    #[serde(default)]
    pub sums: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub lines: Vec<LineShape>,
    /// Device records from the rows (step 44, network map). Built-in files
    /// only.
    #[serde(default)]
    pub devices: Option<devices::DeviceShape>,
    /// A device read the app may refuse or not have (Pi-hole's DHCP leases,
    /// behind a proxy that filters them, or with narrower rights): if it
    /// fails, it's skipped and the other reads still show (step 52d
    /// review). Only for device reads that make no lines. Built-in files
    /// only.
    #[serde(default)]
    pub optional: bool,
    /// A word key: the heading over this read's lines (#588: "Last 24 hours
    /// · 6 results"), filled from the answer. Built-in files only.
    #[serde(default)]
    pub heading: Option<String>,
    /// A word key: if this read fails, this is said as a heading and the
    /// other reads still show (#588). Built-in files only.
    #[serde(default)]
    pub or_say: Option<String>,
    /// A field of each row, the rows newest first: its numbers are drawn as
    /// a small graph under the first line made so far, with `heading` as the
    /// graph's name (#588). Makes no lines. Built-in files only.
    #[serde(default)]
    pub graph_under_first: Option<String>,
    /// What one of the graph's units is in the answer's numbers (1000000:
    /// bits drawn as megabits). Built-in files only.
    #[serde(default)]
    pub graph_unit: Option<u32>,
    /// Sort the lines by their moment, soonest first.
    #[serde(default)]
    pub sort_by_moment: bool,
    /// Sort the lines by their moment, newest first (a news feed).
    #[serde(default)]
    pub newest_first: bool,
    #[serde(default)]
    pub limit: Option<usize>,
    /// Templates the answer must fill, or the read fails as "not what this
    /// app sends" (Whisparr: `{version|starts:2.}` on its status, so the v2
    /// file refuses a v3 app instead of showing nothing). Makes no lines.
    #[serde(default)]
    pub expect: Vec<String>,
    /// Templates each row must fill, or the row is left out before anything
    /// is made or counted (Logchef: `{last_state|is:firing}`, so a summary
    /// counts only the alerts firing now). Needs `rows`.
    #[serde(default)]
    pub only: Vec<String>,
    /// JSON sent with `POST` instead of a `GET` (Transmission's RPC). Shown
    /// on the plugin's "wants to" page like every other request.
    #[serde(default)]
    pub post: Option<String>,
    /// A header the app hands out on a `409` and wants back (Transmission's
    /// `X-Transmission-Session-Id`): the read is sent once more with it.
    #[serde(default)]
    pub session_header: Option<String>,
    /// Asked instead when `path` answers 404: the same read on another API
    /// version (Glances 4 serves `/api/4`, Glances 5 only `/api/5`).
    /// Built-in files only.
    #[serde(default)]
    pub or_path: Option<String>,
    /// Where the rows are in `or_path`'s answer, when that differs from
    /// `rows`.
    #[serde(default)]
    pub or_rows: Option<String>,
    /// More about each row, from a second answer. Built-in files only.
    #[serde(default)]
    pub join: Option<Join>,
    /// The read is asked once for each thing a first answer lists, with the
    /// thing's name where `{each}` stands in `path` and `post`; the rows of
    /// every answer together are the read's rows. An answer that doesn't
    /// fill `expect` is left out instead of failing the read. Built-in
    /// files only.
    #[serde(default)]
    pub each: Option<Each>,
}

/// More about each row of a read, from a second answer (#590. OpenWrt names
/// the interface that leads to the internet in one answer and counts every
/// interface's bytes in another).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Join {
    /// Asked at this path (the read's own when left out)...
    #[serde(default)]
    pub path: Option<String>,
    /// ...with this JSON posted (`{token}` as in a read).
    #[serde(default)]
    pub post: Option<String>,
    /// Where that answer's entries are: an object, with each entry under...
    /// (With `by`, a list will do, and `""` is the answer itself.)
    pub rows: String,
    /// ...what a row of the read says in this field.
    pub on: String,
    /// The entry is instead the one that says the same in this field of its
    /// own (OPNsense: an ARP row names the port, `vtnet0`; the interfaces
    /// are listed under `lan`, `wan`, each with its port).
    #[serde(default)]
    pub by: Option<String>,
    /// With `by`: the name the entry was listed under goes into it as this
    /// field.
    #[serde(default)]
    pub keyed: Option<String>,
    /// The row gets its entry under this name.
    #[serde(rename = "as")]
    pub under: String,
}

/// What a read is asked once for each of (#590. OpenWrt lists its Wi-Fi
/// interfaces in one answer and each one's devices in an answer of its own).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Each {
    /// The list is asked at this path (the read's own when left out)...
    #[serde(default)]
    pub path: Option<String>,
    /// ...with this JSON posted (`{token}` as in a read).
    #[serde(default)]
    pub post: Option<String>,
    /// Where the list is: names, each at most [`MAX_EACH_NAME`] letters,
    /// digits, `.`, `_` and `-` (anything else is left out). At most
    /// [`MAX_EACH`] are asked.
    pub rows: String,
    /// What each answer says once, put into every row of that answer: the
    /// name it gets, and where it is in the answer (the Wi-Fi network's
    /// name beside each of its devices).
    #[serde(default)]
    pub carry: std::collections::BTreeMap<String, String>,
}

/// The most things one `each` read asks about.
pub const MAX_EACH: usize = 16;
/// The longest name of one.
pub const MAX_EACH_NAME: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reader {
    Json,
    Xml,
    Rss,
    Calendar,
    /// Prometheus's text format, as on an app's `/metrics` (step 49).
    Metrics,
    /// Archive Team Warrior's websocket: one listen, one small answer
    /// (step 66). Built-in files only.
    Warrior,
}

impl Reader {
    fn json() -> Self {
        Self::Json
    }
}

/// How one line is made from a row.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineShape {
    /// Templates that must all fill in, or the row makes no line.
    #[serde(default)]
    pub require: Vec<String>,
    /// If this line can't be made from a single-row answer, the read fails
    /// ("the answer wasn't what this app sends").
    #[serde(default)]
    pub needed: bool,
    /// Word keys: the first that fills in is the line's main text.
    pub main: Vec<String>,
    /// Word keys whose filled-in text is joined with ` · ` (the ones that
    /// don't fill in are left out).
    #[serde(default)]
    pub detail: Vec<String>,
    #[serde(default)]
    pub moment: Option<Moment>,
    /// How it looks on the tile: `plain` (default), `number`, `day`, or a
    /// bar (`bar` given).
    #[serde(default)]
    pub look: LookName,
    /// For a bar: templates for its value and its most (whole numbers).
    #[serde(default)]
    pub bar: Option<BarShape>,
    /// Named values for the table face: each a header word key and a value
    /// word key (widget faces, part 1).
    #[serde(default)]
    pub cells: Vec<CellShape>,
    /// This line is a total for the others (drawn last, as a footer).
    #[serde(default)]
    pub total: bool,
    /// A template for the path of the line's picture on the app (widget
    /// faces, part 4). Only in Bottleship's own files, and only for an app
    /// whose key goes in one request (see `pictures_allowed`).
    #[serde(default)]
    pub picture: Option<String>,
    /// A template for the path of the line's own page on the app (the
    /// movie's page, say), opened by admins from the line. Only a path, only
    /// `|encode`d values (as a picture's).
    #[serde(default)]
    pub link: Option<String>,
    /// A template for a two-letter code the line is about (a country, for
    /// the Visitor map's map).
    #[serde(default)]
    pub code: Option<String>,
    /// The place of a list of numbers in the answer (`hourly.us_aqi`), drawn
    /// as a small graph under the line.
    #[serde(default)]
    pub graph: Option<String>,
    /// The word key naming that graph, in place of "The last 24 hours". The
    /// word is plain text ([`crate::widgets::graph_name_ok`]).
    #[serde(default)]
    pub graph_name: Option<String>,
    /// The least the top of the graph's scale may be, 1 to
    /// [`crate::widgets::MAX_GRAPH_TOP`]; 50 without it.
    #[serde(default)]
    pub graph_least_top: Option<u64>,
    /// A template for where the line is from, in the answer's own words (a
    /// news feed's title).
    #[serde(default)]
    pub from: Option<String>,
    /// Word keys, from `detail` and the cells' values, that only admins
    /// see: who is watching or connected, and on what (#396). Everyone
    /// else gets the line without them, from the server.
    #[serde(default)]
    pub admins_only: Vec<String>,
}

/// One cell of a line: word keys for its header and its value.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellShape {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookName {
    #[default]
    Plain,
    Number,
    Day,
    Bar,
    /// Something that happened (a news item): its moment shown, kept once
    /// passed.
    Past,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarShape {
    pub value: String,
    pub max: String,
}

/// Where a line's moment comes from.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, untagged)]
pub enum Moment {
    /// One field.
    Field(String),
    /// The soonest of several fields, each with words (`@soonest` in
    /// templates), counting only moments after `now + not_before` seconds.
    Soonest {
        soonest: Vec<(String, String)>,
        #[serde(default)]
        not_before: i64,
    },
}

/// Something the app can be asked to do.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    /// A word key for the button.
    pub words: String,
    pub method: String,
    pub path: String,
    /// A word key for "are you sure", if it changes something big.
    #[serde(default)]
    pub confirm: Option<String>,
    /// What is sent, exactly as written here ([`act`]). These and those below
    /// are for built-in files only, the only ones whose actions run.
    #[serde(default)]
    pub body: Option<String>,
    /// The body is a form, not JSON.
    #[serde(default)]
    pub form: bool,
    /// Tried once, only when `path` answers 404 (an app's older name for it).
    #[serde(default)]
    pub or_path: Option<String>,
    /// Templates the JSON answer must fill for it to have worked.
    #[serde(default)]
    pub expect: Vec<String>,
    /// The board item that offers it. Without one it never runs.
    #[serde(default)]
    pub on: Option<String>,
}

impl Action {
    fn runs(&self) -> bool {
        self.on.is_some()
            || self.body.is_some()
            || self.form
            || self.or_path.is_some()
            || !self.expect.is_empty()
    }
}

/// Why a file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

fn key_ok(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 32
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A place as typed for the weather (`52.52,13.41`, `40.7,-74.0,F`):
/// latitude and longitude rounded to 1 decimal (about 10 km), and whether
/// it wants Fahrenheit. `None` unless both are numbers on the globe.
pub fn place(text: &str) -> Option<(String, String, bool)> {
    let mut parts = text.split(',').map(str::trim);
    let latitude: f64 = parts.next()?.parse().ok()?;
    let longitude: f64 = parts.next()?.parse().ok()?;
    let fahrenheit = match parts.next() {
        None => false,
        Some(unit) if unit.eq_ignore_ascii_case("f") => true,
        Some(unit) if unit.eq_ignore_ascii_case("c") => false,
        Some(_) => return None,
    };
    if parts.next().is_some()
        || !(-90.0..=90.0).contains(&latitude)
        || !(-180.0..=180.0).contains(&longitude)
    {
        return None;
    }
    // Rounded to tenths; `-0.0` shown as `0.0`.
    let tenths = |number: f64| {
        let rounded = (number * 10.0).round() / 10.0;
        format!("{:.1}", if rounded == 0.0 { 0.0 } else { rounded })
    };
    Some((tenths(latitude), tenths(longitude), fahrenheit))
}

/// Whether a connection or widget of this kind keeps its "key" as a place:
/// the built-in weather's, whichever file reads it, or any file with the
/// `place` sign-in. A plugin that replaces `weather` can't take the place
/// out of the rounding (review, 2026-11-20).
pub fn key_is_place_for(kind: &str, integration: Option<&Integration>) -> bool {
    built_in(kind).is_some_and(|built_in| built_in.key_is_place())
        || integration.is_some_and(Integration::key_is_place)
}

/// Whether a connection or widget of this kind keeps a short plain value as
/// its "key" that goes into the address: the built-in file's own say, never a
/// plugin's (a plugin may not use the `path` sign-in).
pub fn key_is_path_for(kind: &str, integration: Option<&Integration>) -> bool {
    built_in(kind).is_some_and(|built_in| built_in.key_is_path())
        || integration.is_some_and(Integration::key_is_path)
}

/// What a key that goes into the address may be: 1 to 100 of letters,
/// digits and `. _ - / :` (a symbol, `host:port`, `owner/repo`), with no
/// `..`, no empty part and no slash at either end, so it can only ever name
/// one more thing on the app's own address.
pub fn path_key_ok(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 100
        && !text.contains("..")
        && !text.contains("//")
        && !text.starts_with('/')
        && !text.ends_with('/')
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/' | b':')
        })
}

/// A place as it is kept: rounded, `52.5,13.4` or `40.7,-74.0,F`.
pub fn place_kept(text: &str) -> Option<String> {
    let (latitude, longitude, fahrenheit) = place(text)?;
    Some(if fahrenheit {
        format!("{latitude},{longitude},F")
    } else {
        format!("{latitude},{longitude}")
    })
}

impl Integration {
    /// How it sends the key, for the "wants to" page: a header's name, an
    /// address parameter, Bearer, Basic, or the sign-in path.
    pub fn sign_in_shown(&self) -> String {
        match &self.sign_in {
            SignIn::None => String::new(),
            SignIn::Header { name, .. } => ["header ", name].concat(),
            SignIn::Query { name } => ["?", name, "=…"].concat(),
            SignIn::Place => "?latitude=…&longitude=… (rounded to 1 decimal)".to_string(),
            SignIn::Path => "the key as part of the address (a symbol or a name)".to_string(),
            SignIn::Bearer => "Authorization: Bearer".to_string(),
            SignIn::Basic => "Authorization: Basic".to_string(),
            SignIn::PostField { name } => ["the key as a posted field ", name].concat(),
            SignIn::Login {
                path,
                header: Some(header),
                ..
            } => ["POST ", path, ", then header ", header].concat(),
            SignIn::Login {
                path,
                into: TokenInto::Cookie,
                ..
            } => ["POST ", path, ", then its cookie"].concat(),
            SignIn::Login { path, .. } => {
                ["POST ", path, ", then its token in each request"].concat()
            }
            SignIn::Form {
                path,
                text_token: Some(text),
                ..
            } => ["POST ", path, " (a form), then header ", &text.header].concat(),
            SignIn::Form { path, .. } => ["POST ", path, " (a form), then its cookie"].concat(),
            SignIn::OauthPassword { client, token, .. } => [
                "GET ",
                client,
                ", POST ",
                token,
                ", then Authorization: Bearer",
            ]
            .concat(),
            SignIn::Omada => "POST /openapi/authorize/token, then header Authorization".to_string(),
        }
    }

    /// Whether a line from [`Integration::paths`] changes something (a
    /// sign-in's POST or a sign-out's DELETE), rather than reading.
    pub fn path_changes(line: &str) -> bool {
        !line.starts_with("GET ")
    }

    /// The lines of [`Self::paths`] that are posted reads (#59): sent on
    /// every refresh to read the app, not to change it.
    pub fn posted_read_lines(&self) -> Vec<String> {
        self.all_reads()
            .filter_map(|read| {
                read.post
                    .as_ref()
                    .map(|post| ["POST ", &read.path, " ", post].concat())
            })
            .collect()
    }

    /// Its reads and its views': everything it can ask the app to show.
    pub fn all_reads(&self) -> impl Iterator<Item = &Read> {
        self.reads.iter().chain(self.views.values().flatten())
    }

    /// Every path it asks the app for, sign-in and sign-out included.
    pub fn paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        match &self.sign_in {
            SignIn::Login {
                path,
                sign_out,
                into,
                ..
            } => {
                paths.push(["POST ", path].concat());
                if let Some(out) = sign_out {
                    let method = if *into == TokenInto::Cookie {
                        "POST "
                    } else {
                        "DELETE "
                    };
                    paths.push([method, out].concat());
                }
            }
            SignIn::Form { path, sign_out, .. } => {
                paths.push(["POST ", path].concat());
                if let Some(out) = sign_out {
                    paths.push(["POST ", out].concat());
                }
            }
            SignIn::OauthPassword {
                client,
                token,
                revoke,
                ..
            } => {
                paths.push(["GET ", client].concat());
                paths.push(["POST ", token].concat());
                if let Some(out) = revoke {
                    paths.push(["POST ", out].concat());
                }
            }
            SignIn::Omada => paths.extend(
                [
                    "GET /api/info",
                    "POST /openapi/authorize/token",
                    "GET /openapi/v1/{omada}/sites",
                ]
                .map(String::from),
            ),
            _ => {}
        }
        for read in self.all_reads() {
            match &read.post {
                Some(post) => paths.push(["POST ", &read.path, " ", post].concat()),
                None if matches!(self.sign_in, SignIn::PostField { .. }) => {
                    paths.push(["POST ", &read.path, " (the key as a form field)"].concat())
                }
                None if read.path.is_empty() => paths.push("GET (the address itself)".into()),
                None => paths.push(["GET ", &read.path].concat()),
            }
            if let Some(other) = &read.or_path {
                paths.push(["GET ", other].concat());
            }
        }
        // Making and removing accounts (step 37), with what is sent.
        if let Some(accounts) = &self.accounts {
            let create = &accounts.create;
            paths.push(
                [
                    create.method.as_str(),
                    " ",
                    &create.path,
                    " ",
                    create.body.as_deref().unwrap_or(""),
                ]
                .concat(),
            );
            paths.push([accounts.remove.method.as_str(), " ", &accounts.remove.path].concat());
        }
        // The key check, before every read.
        if let Some(check) = &self.key_check {
            paths.push(["GET ", &check.path, " (to check the key can only read)"].concat());
        }
        // The uptime check's health page (issue #60), asked without the key.
        if let Some(health) = &self.health {
            for path in std::iter::once(&health.path).chain(&health.or_path) {
                paths.push(["GET ", path, " (uptime check, no key)"].concat());
            }
        }
        paths
    }

    /// It sends the app requests to read it (a posted read, or Transmission's
    /// session-id exchange): a plugin's needs `post_to_app` (#59).
    pub fn posts(&self) -> bool {
        self.all_reads()
            .any(|read| read.post.is_some() || read.session_header.is_some())
    }

    /// Its "key" is a place (the weather), kept rounded ([`place_kept`]).
    pub fn key_is_place(&self) -> bool {
        matches!(self.sign_in, SignIn::Place)
    }

    /// Its "key" is a short plain value that goes into the address.
    pub fn key_is_path(&self) -> bool {
        matches!(self.sign_in, SignIn::Path)
    }

    /// Its key is a password (sent inside escaped JSON or Basic), so spaces
    /// and quotes are allowed; other keys go into headers and must be plain.
    pub fn key_is_password(&self) -> bool {
        matches!(
            self.sign_in,
            SignIn::Login { .. }
                | SignIn::Basic
                | SignIn::Form { .. }
                | SignIn::OauthPassword { .. }
                | SignIn::Omada
        )
    }
}

/// Reads and checks an integration file.
pub fn read(bytes: &[u8]) -> Result<Integration, Refused> {
    let found = read_any(bytes)?;
    // A read that POSTs (Transmission, NZBGet) is allowed with a capability
    // of its own (#59): `post_to_app`, shown at install with every request
    // exactly as sent, and checked whenever the integration is used. What it
    // posts is fixed in the file (`read_any` writes it out plainly).
    if !found.headers.is_empty() {
        return Err(Refused(
            "fixed headers (only built-in integrations may)".into(),
        ));
    }
    // It sends what was typed another way, which no "wants to" page lists.
    if found.ask.as_ref().is_some_and(|ask| ask.other.is_some()) {
        return Err(Refused(
            "a second way to sign in (only built-in integrations may)".into(),
        ));
    }
    // The forms join a plugin's two boxes with a colon, whatever it says.
    if found.ask.as_ref().is_some_and(|ask| ask.join.is_some()) {
        return Err(Refused(
            "another way to join two boxes (only built-in integrations may)".into(),
        ));
    }
    // The privacy notice speaks for what an app keeps, so only Bottleship's
    // own, researched sheets may be on it.
    if found.privacy.is_some() || found.recognise_only() {
        return Err(Refused(
            "a privacy sheet or no reads (only built-in integrations may)".into(),
        ));
    }
    // Pictures make Bottleship fetch from the app for visitors (widget
    // faces, part 4): only its own files may ask for them.
    if found
        .all_reads()
        .any(|read| read.lines.iter().any(|line| line.picture.is_some()))
    {
        return Err(Refused("pictures (only built-in integrations may)".into()));
    }
    // Headings and history graphs (#588) are for Bottleship's own files.
    if found.all_reads().any(|read| {
        read.heading.is_some()
            || read.or_say.is_some()
            || read.graph_under_first.is_some()
            || read.graph_unit.is_some()
    }) {
        return Err(Refused(
            "headings and history graphs (only built-in integrations may)".into(),
        ));
    }
    // A second address to try is for Bottleship's own files, whose two
    // API versions were checked.
    if found.all_reads().any(|read| read.or_path.is_some())
        || found
            .health
            .as_ref()
            .is_some_and(|health| health.or_path.is_some())
    {
        return Err(Refused(
            "a second address for a read or health page (only built-in integrations may)".into(),
        ));
    }
    if found.all_reads().any(|read| read.reader == Reader::Warrior) {
        return Err(Refused(
            "a websocket reader (only built-in integrations may)".into(),
        ));
    }
    if found.accounts.as_ref().is_some_and(accounts_built_in_only) {
        return Err(Refused(
            "these ways of making accounts (only built-in integrations may)".into(),
        ));
    }
    // It posts the password to a second path (plan, 2026-11-19). A place
    // isn't a key, and only Bottleship's own weather file asks for one.
    if matches!(
        found.sign_in,
        SignIn::OauthPassword { .. }
            | SignIn::Place
            | SignIn::Path
            | SignIn::Omada
            | SignIn::Login { basic: true, .. }
    ) {
        return Err(Refused(
            "an OAuth, Omada, place or address-key sign-in (only built-in integrations may)".into(),
        ));
    }
    // A plugin's actions are not run (plan, 2026-11-25), so it may not
    // carry what running one needs.
    if found.actions.iter().any(Action::runs) {
        return Err(Refused(
            "an action's body, answer or item (only built-in integrations may)".into(),
        ));
    }
    // It reads a header's value out of a text answer (FreshRSS): built-in only.
    if matches!(
        found.sign_in,
        SignIn::Form {
            text_token: Some(_),
            ..
        }
    ) {
        return Err(Refused(
            "a sign-in that reads its token from a text answer (only built-in integrations may)"
                .into(),
        ));
    }
    // It turns every read into a POST (Matomo): built-in files only.
    if matches!(found.sign_in, SignIn::PostField { .. }) {
        return Err(Refused(
            "a sign-in that posts the key (only built-in integrations may)".into(),
        ));
    }
    if found.all_reads().any(|read| {
        read.devices.is_some() || read.optional || read.join.is_some() || read.each.is_some()
    }) || matches!(
        found.sign_in,
        SignIn::Login {
            into: TokenInto::Body,
            ..
        }
    ) {
        return Err(Refused(
            "device lists and tokens in posts (only built-in integrations may)".into(),
        ));
    }
    Ok(found)
}

/// [`read`], allowing what only built-in files may do.
pub(crate) fn read_any(bytes: &[u8]) -> Result<Integration, Refused> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Refused("the file is too big".into()));
    }
    let mut found: Integration =
        serde_json::from_slice(bytes).map_err(|error| Refused(error.to_string()))?;
    if let Some(old) = found.name_and_password.take()
        && found.ask.is_none()
    {
        found.ask = Some(old.into());
    }
    check(&found)?;
    // What is posted is sent exactly as shown: written out again plainly
    // (no escapes, repeated keys or padding to hide behind).
    for read in found
        .reads
        .iter_mut()
        .chain(found.views.values_mut().flatten())
    {
        // The same for what a `join` or an `each` posts: also so that a
        // join asking what an earlier read asked is seen to be the same
        // question, and the app is asked once.
        let posts = [
            Some(&mut read.post),
            read.join.as_mut().map(|join| &mut join.post),
            read.each.as_mut().map(|each| &mut each.post),
        ];
        for post in posts.into_iter().flatten() {
            if let Some(text) = post {
                let value: Value =
                    serde_json::from_str(text).map_err(|_| Refused("what a read posts".into()))?;
                *post = Some(
                    serde_json::to_string(&value)
                        .map_err(|_| Refused("what a read posts".into()))?,
                );
            }
        }
    }
    Ok(found)
}

/// `{time:+3600}` in a path: now plus or minus seconds, as the *arr apps
/// want it (`2026-11-18T07:00:00Z`); `{seconds:+3600}` the same moment as
/// seconds since 1970 (Nextcloud's calendar export: `start=1795000000`).
fn fill_path(path: &str, now: i64) -> Option<String> {
    let mut out = String::new();
    let mut rest = path;
    loop {
        // How each is written: a moment, seconds, or a day (`2026-11-18`,
        // in UTC, for apps that ask by day: Thingport's featured model).
        let found = [("{time:", 'm'), ("{seconds:", 's'), ("{day:", 'd')]
            .into_iter()
            .filter_map(|(open, dated)| rest.find(open).map(|at| (at, open.len(), dated)))
            .min_by_key(|(at, _, _)| *at);
        let Some((open, length, dated)) = found else {
            break;
        };
        out.push_str(&rest[..open]);
        let after = &rest[open + length..];
        let close = after.find('}')?;
        let offset: i64 = after[..close].trim_start_matches('+').parse().ok()?;
        let at = jiff::Timestamp::from_second(now.checked_add(offset)?).ok()?;
        match dated {
            'm' => out.push_str(&jiff::fmt::strtime::format("%Y-%m-%dT%H:%M:%SZ", at).ok()?),
            'd' => out.push_str(&jiff::fmt::strtime::format("%Y-%m-%d", at).ok()?),
            _ => out.push_str(&at.as_second().to_string()),
        }
        rest = &after[close + 1..];
    }
    if rest.contains('{') {
        return None;
    }
    out.push_str(rest);
    Some(out)
}

fn problem(error: FetchError) -> Problem {
    match error {
        FetchError::Unreachable(detail) => Problem::Unreachable(detail),
        FetchError::TimedOut => Problem::Unreachable(error.to_string()),
        FetchError::BadAnswer => Problem::Unreadable,
        // Only a key or password can hold such characters.
        FetchError::BadHeader => Problem::NoKey,
        FetchError::NotAllowed | FetchError::CertificateChanged => {
            Problem::Unreachable(error.to_string())
        }
    }
}

/// A request's body: JSON, or a form already encoded.
#[derive(Debug, Clone, Copy)]
enum Body<'a> {
    Nothing,
    Json(&'a str),
    Form(&'a str),
}

async fn ask(
    target: &Target,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Body<'_>,
) -> Result<fetch::Answer, Problem> {
    let (json, form) = match body {
        Body::Nothing => (None, None),
        Body::Json(json) => (Some(json), None),
        Body::Form(form) => (None, Some(form)),
    };
    fetch::send_trusting(
        &target.address,
        &Request {
            method,
            path,
            headers,
            json,
            form,
        },
        target.trusted.as_deref(),
    )
    .await
    .map_err(problem)
}

/// What signing in to an app gives: headers to send, a query parameter,
/// and the path to sign out at afterwards.
#[derive(Clone)]
struct Session {
    headers: Vec<(String, String)>,
    query: Vec<(String, String)>,
    /// How and where to sign out afterwards.
    sign_out: Option<(&'static str, String)>,
    /// More that must never show on a tile: cookie values, the password
    /// part of a `username:password` key.
    secrets: Vec<String>,
    /// A token for each read's posted body (`{token}`).
    body_token: Option<String>,
    /// A form body sent with every read, as a `POST` (`post_field`).
    form: Option<String>,
    /// What stands for each placeholder in the reads' paths.
    places: Vec<(&'static str, String)>,
}

/// An id from an app's answer that goes into a path: letters and digits only.
fn plain_id(json: &Value, path: &str) -> Result<String, Problem> {
    template::lookup(json, path)
        .and_then(Value::as_str)
        .filter(|id| (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_string)
        .ok_or(Problem::Unreadable)
}

/// What one of Omada's answers says in `errorCode`: 0 is success. Forbidden
/// and an ended or bad token are a refusal; anything else can't be read.
fn omada_worked(json: &Value) -> Result<(), Problem> {
    match json.get("errorCode").and_then(Value::as_i64) {
        Some(0) => Ok(()),
        Some(-1005 | -44112 | -44113) => Err(Problem::Refused),
        _ => Err(Problem::Unreadable),
    }
}

/// One of Omada's answers: it says how it went in `errorCode`, often with a
/// 200. `refused` is what any other code means.
fn omada_answer(status: u16, body: &str, refused: Problem) -> Result<Value, Problem> {
    match status {
        200..=299 => {}
        401 | 403 => return Err(Problem::Refused),
        code => return Err(Problem::Status(code)),
    }
    let json: Value = serde_json::from_str(body).map_err(|_| Problem::Unreadable)?;
    match json.get("errorCode").and_then(Value::as_i64) {
        Some(0) => Ok(json),
        Some(_) => Err(refused),
        None => Err(Problem::Unreadable),
    }
}

/// Text as it goes inside a JSON string: escaped, without the quotes.
fn json_inner(text: &str) -> Option<String> {
    let quoted = serde_json::to_string(text).ok()?;
    // Exactly the outer quotes (a key ending in `"` keeps its escaped one;
    // review, 2026-11-18).
    quoted
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .map(str::to_string)
}

/// Signs in as the integration's style says, with the connection's key.
async fn sign_in(
    integration: &Integration,
    target: &Target,
    key: &str,
) -> Result<Session, Problem> {
    let integration = &*integration.signing_in_with(key);
    let mut headers: Vec<(String, String)> = integration
        .headers
        .iter()
        .map(|fixed| (fixed.name.clone(), fixed.value.clone()))
        .collect();
    // The sign-in's own requests carry the fixed headers too.
    let fixed: Vec<(&str, &str)> = integration
        .headers
        .iter()
        .map(|fixed| (fixed.name.as_str(), fixed.value.as_str()))
        .collect();
    let mut query: Vec<(String, String)> = Vec::new();
    let mut sign_out: Option<(&'static str, String)> = None;
    let mut secrets: Vec<String> = Vec::new();
    let mut body_token: Option<String> = None;
    let mut form: Option<String> = None;
    let mut places: Vec<(&'static str, String)> = Vec::new();
    let pair_login = matches!(&integration.sign_in, SignIn::Login { body, basic, .. } if *basic || body.contains("{password}"));
    if (matches!(
        integration.sign_in,
        SignIn::Basic | SignIn::Form { .. } | SignIn::OauthPassword { .. }
    ) || pair_login)
        && let Some((_, password)) = key.split_once(':')
    {
        secrets.push(password.to_string());
    }
    // A key posted whole as one field is all secret.
    if matches!(
        &integration.sign_in,
        SignIn::Form {
            token_field: Some(_),
            ..
        }
    ) {
        secrets.push(key.to_string());
    }
    match &integration.sign_in {
        SignIn::None => {}
        // The key is put into the read paths before they are asked
        // ([`run_all`]); it sends nothing of its own.
        SignIn::Path => {}
        // Without a key nothing is sent: a value like `admin{key}` would
        // otherwise go out as a fixed `admin`, which is how a file could
        // speak for someone through a proxy's header (review, 2026-11-20).
        SignIn::Header { .. }
        | SignIn::Query { .. }
        | SignIn::Bearer
        | SignIn::Place
        | SignIn::PostField { .. }
            if key.is_empty() => {}
        SignIn::Header { name, value } => {
            let value = match value {
                Some(value) => value.replace("{key}", key),
                None => key.to_string(),
            };
            headers.push((name.clone(), value));
        }
        SignIn::Query { name } => query.push((name.clone(), key.to_string())),
        SignIn::PostField { name } => {
            let encode = crate::web::form::percent_encode;
            form = Some([encode(name).as_str(), "=", &encode(key)].concat());
        }
        SignIn::Place => {
            // Only ever the rounded place, whatever was stored.
            let (latitude, longitude, fahrenheit) = place(key).ok_or(Problem::NoKey)?;
            query.push(("latitude".into(), latitude));
            query.push(("longitude".into(), longitude));
            if fahrenheit {
                query.push(("temperature_unit".into(), "fahrenheit".into()));
            }
        }
        SignIn::Bearer => headers.push(("Authorization".into(), format!("Bearer {key}"))),
        SignIn::OauthPassword {
            client,
            client_id,
            client_secret,
            token,
            access_token,
            revoke,
        } => {
            let (username, password) = key.split_once(':').ok_or(Problem::NoKey)?;
            // Step 1: the app's own client.
            let answer = ask(target, "GET", client, &fixed, Body::Nothing).await?;
            if !(200..=299).contains(&answer.status) {
                return Err(Problem::Status(answer.status));
            }
            let json: Value =
                serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?;
            let plain = |path: &str| {
                template::lookup(&json, path)
                    .and_then(Value::as_str)
                    .filter(|text| {
                        !text.is_empty()
                            && text.len() <= MAX_BODY_TOKEN
                            && text.bytes().all(|byte| byte.is_ascii_graphic())
                    })
                    .map(str::to_string)
            };
            let (Some(id), Some(secret)) = (plain(client_id), plain(client_secret)) else {
                return Err(Problem::Unreadable);
            };
            secrets.push(secret.clone());
            // Step 2: the password for a token.
            let encode = crate::web::form::percent_encode;
            let body = [
                "client_id=",
                &encode(&id),
                "&client_secret=",
                &encode(&secret),
                "&grant_type=password&response_type=code&username=",
                &encode(username),
                "&password=",
                &encode(password),
            ]
            .concat();
            let answer = ask(target, "POST", token, &fixed, Body::Form(&body)).await?;
            match answer.status {
                200..=299 => {}
                // OAuth says a wrong password with 400 (invalid_grant).
                400 | 401 | 403 => return Err(Problem::Refused),
                code => return Err(Problem::Status(code)),
            }
            let json: Value =
                serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?;
            let Some(bearer) = template::lookup(&json, access_token)
                .and_then(Value::as_str)
                .filter(|text| {
                    !text.is_empty()
                        && text.len() <= MAX_BODY_TOKEN
                        && text.bytes().all(|byte| byte.is_ascii_graphic())
                })
                .map(str::to_string)
            else {
                return Err(Problem::Unreadable);
            };
            secrets.push(bearer.clone());
            headers.push((
                "Authorization".into(),
                ["Bearer ", bearer.as_str()].concat(),
            ));
            sign_out = revoke.clone().map(|out| ("POST", out));
        }
        SignIn::Omada => {
            let (id, secret) = key.split_once(':').ok_or(Problem::NoKey)?;
            secrets.push(secret.to_string());
            let answer = ask(target, "GET", "/api/info", &fixed, Body::Nothing).await?;
            let info = omada_answer(answer.status, &answer.body, Problem::Unreadable)?;
            let omada = plain_id(&info, "result.omadacId")?;
            let body = serde_json::json!({
                "omadacId": omada, "client_id": id, "client_secret": secret,
            })
            .to_string();
            let answer = ask(
                target,
                "POST",
                "/openapi/authorize/token?grant_type=client_credentials",
                &fixed,
                Body::Json(&body),
            )
            .await?;
            let json = omada_answer(answer.status, &answer.body, Problem::Refused)?;
            let token = template::lookup(&json, "result.accessToken")
                .and_then(Value::as_str)
                .filter(|text| {
                    !text.is_empty()
                        && text.len() <= MAX_BODY_TOKEN
                        && text.bytes().all(|byte| byte.is_ascii_graphic())
                })
                .ok_or(Problem::Unreadable)?
                .to_string();
            headers.push((
                "Authorization".into(),
                ["AccessToken=", token.as_str()].concat(),
            ));
            secrets.push(token);
            let sites = ["/openapi/v1/", &omada, "/sites?page=1&pageSize=1"].concat();
            let so_far: Vec<(&str, &str)> = headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let answer = ask(target, "GET", &sites, &so_far, Body::Nothing).await?;
            let json = omada_answer(answer.status, &answer.body, Problem::Refused)?;
            let site = plain_id(&json, "result.data.0.siteId")?;
            places = vec![("{omada}", omada), ("{site}", site)];
        }
        SignIn::Basic if key.is_empty() => {}
        SignIn::Basic => {
            use base64::Engine;
            let encoded = base64::engine::general_purpose::STANDARD.encode(key);
            headers.push(("Authorization".into(), format!("Basic {encoded}")));
        }
        SignIn::Login {
            path,
            body,
            valid,
            token,
            header,
            value,
            sign_out: out,
            into,
            basic,
        } if !key.is_empty() => {
            // The key goes in as escaped JSON text, never pasted raw (or, with
            // `basic`, as the Basic header of a bodiless request).
            let body = if *basic {
                String::new()
            } else if body.contains("{key}") {
                body.replace("{key}", &json_inner(key).ok_or(Problem::NoKey)?)
            } else {
                let (username, password) = key.split_once(':').ok_or(Problem::NoKey)?;
                let username = json_inner(username).ok_or(Problem::NoKey)?;
                let password = json_inner(password).ok_or(Problem::NoKey)?;
                // The password goes in between the username's places, so a
                // username can't smuggle in `{password}`.
                body.split("{username}")
                    .map(|part| part.replace("{password}", &password))
                    .collect::<Vec<_>>()
                    .join(&username)
            };
            let basic_header = if *basic {
                use base64::Engine;
                format!(
                    "Basic {}",
                    base64::engine::general_purpose::STANDARD.encode(key)
                )
            } else {
                String::new()
            };
            let mut login_headers = fixed.clone();
            if *basic {
                login_headers.push(("Authorization", basic_header.as_str()));
            }
            let sent = if *basic {
                Body::Nothing
            } else {
                Body::Json(&body)
            };
            let answer = ask(target, "POST", path, &login_headers, sent).await?;
            let json: Value = match answer.status {
                // Frigate gives its cookie with an empty answer.
                200..=299
                    if *into == TokenInto::Cookie
                        && valid.is_none()
                        && answer.body.trim().is_empty() =>
                {
                    Value::Null
                }
                200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?,
                // UniFi answers a wrong password with 400.
                400 | 401 | 403 => return Err(Problem::Refused),
                code => return Err(Problem::Status(code)),
            };
            if *into == TokenInto::Cookie {
                let cookies = answer.cookies();
                let cookie = form_cookie(&cookies).ok_or(Problem::Refused)?;
                secrets.extend(cookies.into_iter().map(|(_, value)| value));
                headers.push(("Cookie".into(), cookie));
                sign_out = out.clone().map(|out| ("POST", out));
            }
            if let Some(valid) = valid
                && template::lookup(&json, valid).and_then(Value::as_bool) != Some(true)
            {
                return Err(Problem::Refused);
            }
            let token = template::lookup(&json, token)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            match (into, header) {
                (TokenInto::Header, Some(header)) if !token.is_empty() => {
                    // A token is header text only: no line break can end the
                    // header early and add another.
                    if !token.bytes().all(|b| b.is_ascii_graphic()) {
                        return Err(Problem::Unreadable);
                    }
                    let sent = match value {
                        Some(value) => value.replace("{token}", &token),
                        None => token,
                    };
                    headers.push((header.clone(), sent));
                    sign_out = out.clone().map(|out| ("DELETE", out));
                }
                // OpenWrt says a wrong password with a 200 and no token.
                (TokenInto::Body, _) if token.is_empty() => return Err(Problem::Refused),
                (TokenInto::Body, _) => {
                    if token.len() > MAX_BODY_TOKEN || !token.bytes().all(|b| b.is_ascii_graphic())
                    {
                        return Err(Problem::Unreadable);
                    }
                    secrets.push(token.clone());
                    body_token = Some(token);
                }
                _ => {}
            }
        }
        SignIn::Login { .. } => {}
        SignIn::Form {
            path,
            username_field,
            password_field,
            token_field,
            text_token,
            sign_out: out,
        } => {
            let encode = crate::web::form::percent_encode;
            let body = match token_field {
                Some(field) if !key.is_empty() => {
                    [encode(field).as_str(), "=", &encode(key)].concat()
                }
                Some(_) => return Err(Problem::NoKey),
                None => {
                    let (username, password) = key.split_once(':').ok_or(Problem::NoKey)?;
                    [
                        encode(username_field).as_str(),
                        "=",
                        &encode(username),
                        "&",
                        &encode(password_field),
                        "=",
                        &encode(password),
                    ]
                    .concat()
                }
            };
            let answer = ask(target, "POST", path, &fixed, Body::Form(&body)).await?;
            match answer.status {
                200..=299 => {}
                // Vaultwarden's admin page signs in with a redirect that
                // sets its cookie (never followed; no cookie is refused,
                // below). Other forms keep saying a redirect plainly.
                302 | 303 if token_field.is_some() => {}
                401 | 403 => return Err(Problem::Refused),
                code => return Err(Problem::Status(code)),
            }
            if let Some(text) = text_token {
                // A 200 with no such line is a refused sign-in too.
                let token = text_line(&answer.body, &text.line).ok_or(Problem::Refused)?;
                secrets.push(token.clone());
                let sent = match &text.value {
                    Some(value) => value.replace("{token}", &token),
                    None => token,
                };
                headers.push((text.header.clone(), sent));
            } else {
                let cookies = answer.cookies();
                let cookie = form_cookie(&cookies).ok_or(Problem::Refused)?;
                secrets.extend(cookies.into_iter().map(|(_, value)| value));
                headers.push(("Cookie".into(), cookie));
                sign_out = out.clone().map(|out| ("POST", out));
            }
        }
    }
    Ok(Session {
        headers,
        query,
        sign_out,
        secrets,
        body_token,
        form,
        places,
    })
}

/// The value of the line `name=value` in a text answer: header text only
/// (no spaces or line breaks), at most [`MAX_BODY_TOKEN`] long.
fn text_line(body: &str, name: &str) -> Option<String> {
    body.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value.trim())
        .filter(|value| {
            !value.is_empty()
                && value.len() <= MAX_BODY_TOKEN
                && value.bytes().all(|byte| byte.is_ascii_graphic())
        })
        .map(str::to_string)
}

/// The `Cookie` header for the cookies a form sign-in set: at most
/// [`MAX_COOKIES`], [`MAX_COOKIE_BYTES`] in all. `None` when none were set
/// (the sign-in didn't work) or they are too many or too big.
fn form_cookie(cookies: &[(String, String)]) -> Option<String> {
    if cookies.is_empty() || cookies.len() > MAX_COOKIES {
        return None;
    }
    let joined = cookies
        .iter()
        .map(|(name, value)| [name.as_str(), "=", value].concat())
        .collect::<Vec<_>>()
        .join("; ");
    (joined.len() <= MAX_COOKIE_BYTES).then_some(joined)
}

/// Fills `{username}`, `{password}` and `{email}` in as escaped JSON text, in
/// one pass, so text a member typed is never filled in again (a username
/// `{password}` stays a username; review, 2026-11-18).
/// What fills an account call's placeholders.
#[derive(Debug, Clone, Copy)]
pub struct AccountValues<'a> {
    /// The member's name in the app (checked by the caller: see
    /// `onboarding::app_name`).
    pub username: &'a str,
    pub password: &'a str,
    pub email: &'a str,
    /// The connection's account domain (Matrix server name, mail domain).
    pub domain: &'a str,
}

/// Fills placeholders, each value made safe by `escape`, in one pass: a
/// value can never bring in another placeholder.
fn fill_placeholders(
    template: &str,
    values: &AccountValues<'_>,
    escape: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    fill_with_extra(template, values, escape, &[])
}

/// [`fill_placeholders`] with more placeholders (`{domain_id}`, `{id}`), whose
/// values are made safe by `escape` too.
fn fill_with_extra(
    template: &str,
    values: &AccountValues<'_>,
    escape: &dyn Fn(&str) -> Option<String>,
    extra: &[(&'static str, &str)],
) -> Option<String> {
    let mut all = vec![
        ("{username}", escape(values.username)?),
        ("{password}", escape(values.password)?),
        ("{email}", escape(values.email)?),
        ("{domain}", escape(values.domain)?),
    ];
    for (placeholder, value) in extra {
        all.push((placeholder, escape(value)?));
    }
    let values = all;
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    'outer: while !rest.is_empty() {
        for (placeholder, value) in &values {
            if let Some(after) = rest.strip_prefix(placeholder) {
                out.push_str(value);
                rest = after;
                continue 'outer;
            }
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
        }
        rest = chars.as_str();
    }
    Some(out)
}

/// Text as it goes inside a JSON string.
fn json_text(text: &str) -> Option<String> {
    let quoted = serde_json::to_string(text).ok()?;
    quoted
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .map(str::to_string)
}

fn account_body(template: &str, values: &AccountValues<'_>) -> Option<String> {
    fill_placeholders(template, values, &json_text)
}

/// An app's id for an account: letters, digits, `-` and `_` only, so it is
/// always one path segment when it is put into the remove path.
/// An app's id for an account, as it goes into a path: plain characters,
/// plus `@ : .` for Matrix ids (`@robin:example.com`), never `.` or `..`
/// alone or any `..` (it would climb the path).
fn account_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && !id.contains("..")
        && id != "."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'@' | b':' | b'.'))
}

/// The integration as it acts on accounts: with the accounts' own sign-in
/// when it has one.
fn acting_for_accounts(integration: &Integration) -> std::borrow::Cow<'_, Integration> {
    match integration
        .accounts
        .as_ref()
        .and_then(|accounts| accounts.sign_in.clone())
    {
        None => std::borrow::Cow::Borrowed(integration),
        Some(sign_in) => {
            let mut acting = integration.clone();
            acting.sign_in = sign_in;
            acting.needs_key = true;
            std::borrow::Cow::Owned(acting)
        }
    }
}

/// Makes a member's account in the app (step 37). Gives the app's id for
/// it, kept so the account can be removed later. A checked `PUT` that finds
/// the name taken is [`Problem::Taken`]; one that changed an existing
/// account instead of making one is [`Problem::Changed`] (an alarm).
pub async fn make_account(
    integration: &Integration,
    target: &Target,
    key: &str,
    values: &AccountValues<'_>,
) -> Result<String, Problem> {
    let accounts = integration.accounts.as_ref().ok_or(Problem::Unreadable)?;
    let acting = acting_for_accounts(integration);
    // Never sent to an app without its key (an address changed since the key
    // was saved; review, 2026-11-18).
    if acting.needs_key && key.is_empty() {
        return Err(Problem::NoKey);
    }
    let create = &accounts.create;
    let path = fill_placeholders(&create.path, values, &|text: &str| {
        Some(crate::web::form::percent_encode(text))
    })
    .filter(|path| plain_path_ok(path))
    .ok_or(Problem::Unreadable)?;
    let form_body;
    let json_body;
    let body = match (&create.body, &create.body_form) {
        // Filled in once there is a code.
        (Some(_), _) if create.once.is_some() => Body::Nothing,
        (Some(body), _) => {
            json_body = account_body(body, values).ok_or(Problem::Unreadable)?;
            Body::Json(&json_body)
        }
        (None, Some(form)) => {
            let encode = crate::web::form::percent_encode;
            let mut fields = Vec::new();
            for (field, template) in form {
                let value =
                    fill_placeholders(template, values, &|text: &str| Some(text.to_string()))
                        .ok_or(Problem::Unreadable)?;
                fields.push([encode(field), "=".to_string(), encode(&value)].concat());
            }
            form_body = fields.join("&");
            Body::Form(&form_body)
        }
        (None, None) => return Err(Problem::Unreadable),
    };
    let session = sign_in(&acting, target, key).await?;
    let headers: Vec<(&str, &str)> = session
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    if create.jmap {
        let id = make_jmap(create, target, &path, &headers, values).await;
        if let Some((method, out)) = &session.sign_out {
            let _ = ask(target, method, out, &headers, Body::Nothing).await;
        }
        return id;
    }
    let made = async {
        // Apps that tell names apart by case: their whole list is asked
        // first, and any match ignoring case means taken.
        if let Some(unique) = &create.unique {
            let listed = ask(target, "GET", &unique.path, &headers, Body::Nothing).await?;
            let json: Value = match listed.status {
                200..=299 => serde_json::from_str(&listed.body).map_err(|_| Problem::Unreadable)?,
                401 | 403 => return Err(Problem::Refused),
                code => return Err(Problem::Status(code)),
            };
            let rows = if unique.rows.is_empty() {
                Some(&json)
            } else {
                template::lookup(&json, &unique.rows)
            };
            let Some(Value::Array(rows)) = rows else {
                return Err(Problem::Unreadable);
            };
            if rows.iter().any(|row| {
                template::lookup(row, &unique.field)
                    .and_then(Value::as_str)
                    .is_some_and(|name| name.to_lowercase() == values.username.to_lowercase())
            }) {
                return Err(Problem::Taken);
            }
        }
        // A PUT may change an existing account: the same path must be absent
        // first, and the PUT must say it made one (201).
        if let Some(absent) = &create.absent {
            let found = ask(target, "GET", &path, &headers, Body::Nothing).await?;
            let missing = found.status == 404
                && serde_json::from_str::<Value>(&found.body).is_ok_and(|json| {
                    template::lookup(&json, &absent.field).and_then(Value::as_str)
                        == Some(absent.is.as_str())
                });
            match found.status {
                _ if missing => {}
                200 => return Err(Problem::Taken),
                401 | 403 => return Err(Problem::Refused),
                code => return Err(Problem::Status(code)),
            }
        }
        let answer = match (&create.once, &create.body) {
            (Some(once), Some(template)) => {
                let code = make_once(once, target, &headers).await?;
                let filled = fill_with_extra(template, values, &json_text, &[("{once}", &code)])
                    .ok_or(Problem::Unreadable)?;
                // With the code alone: the admin's key has no part in it.
                let answer = ask(target, &create.method, &path, &[], Body::Json(&filled)).await;
                let made = answer
                    .as_ref()
                    .is_ok_and(|answer| (200..=299).contains(&answer.status));
                if !made {
                    // Nobody else may use it. Best effort: it is good for one
                    // ordinary account at most.
                    let undo = once.undo.replace("{once}", &code);
                    let _ = ask(target, "DELETE", &undo, &headers, Body::Nothing).await;
                }
                answer?
            }
            _ => ask(target, &create.method, &path, &headers, body).await?,
        };
        // The app refuses a taken name by itself, and says so.
        if let Some(taken) = &create.taken
            && !(200..=299).contains(&answer.status)
            && serde_json::from_str::<Value>(&answer.body).is_ok_and(|json| {
                template::lookup(&json, &taken.field).and_then(Value::as_str)
                    == Some(taken.is.as_str())
            })
        {
            return Err(Problem::Taken);
        }
        if answer.status == 403
            && accounts.elsewhere.as_ref().is_some_and(|elsewhere| {
                serde_json::from_str::<Value>(&answer.body).is_ok_and(|json| {
                    json.get("error")
                        .and_then(Value::as_str)
                        .is_some_and(|error| error.contains(&elsewhere.refusal))
                })
            })
        {
            return Err(Problem::SignInElsewhere);
        }
        if create.absent.is_some() && answer.status == 200 {
            return Err(Problem::Changed);
        }
        let json: Value = match answer.status {
            201 if create.absent.is_some() => {
                serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?
            }
            _ if create.absent.is_some() => return Err(Problem::Status(answer.status)),
            200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?,
            401 | 403 => return Err(Problem::Refused),
            code => return Err(Problem::Status(code)),
        };
        Ok(json)
    }
    .await;
    if let Some((method, out)) = &session.sign_out {
        let _ = ask(target, method, out, &headers, Body::Nothing).await;
    }
    let json = made?;
    let id = match create.id.as_deref() {
        Some("{username}") => Some(values.username.to_string()),
        Some(at) => template::lookup(&json, at).and_then(|value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        }),
        None => None,
    }
    .filter(|id| account_id_ok(id))
    .ok_or(Problem::Unreadable)?;
    if let Some(starts) = &create.id_starts {
        let wanted = fill_placeholders(starts, values, &|text: &str| Some(text.to_lowercase()))
            .ok_or(Problem::Unreadable)?;
        if !id.to_lowercase().starts_with(&wanted) {
            return Err(Problem::Unreadable);
        }
    }
    Ok(id)
}

/// Whether the app says right now that another service handles its sign-in,
/// so it will make no account. No answer, or any other one, is no.
pub async fn sign_in_elsewhere(integration: &Integration, target: &Target) -> bool {
    let Some(elsewhere) = integration
        .accounts
        .as_ref()
        .and_then(|accounts| accounts.elsewhere.as_ref())
    else {
        return false;
    };
    ask(target, "GET", &elsewhere.path, &[], Body::Nothing)
        .await
        .is_ok_and(|answer| {
            answer.status == 200
                && serde_json::from_str::<Value>(&answer.body).is_ok_and(|json| {
                    template::lookup(&json, &elsewhere.field)
                        .and_then(Value::as_str)
                        .is_some_and(|found| !found.is_empty())
                })
        })
}

/// Makes a code good for one new account.
async fn make_once(
    once: &Once,
    target: &Target,
    headers: &[(&str, &str)],
) -> Result<String, Problem> {
    let answer = ask(target, "POST", &once.path, headers, Body::Json(&once.body)).await?;
    let json: Value = match answer.status {
        200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?,
        401 | 403 => return Err(Problem::Refused),
        code => return Err(Problem::Status(code)),
    };
    template::lookup(&json, &once.at)
        .and_then(Value::as_str)
        // One path segment, whatever the app says.
        .filter(|code| {
            !code.is_empty()
                && code.len() <= 100
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .map(str::to_string)
        .ok_or(Problem::Unreadable)
}

/// The JSON of a JMAP answer: 2xx only. A refused key or address (401, 403)
/// is [`Problem::Refused`], never asked again.
fn jmap_json(answer: &fetch::Answer) -> Result<Value, Problem> {
    match answer.status {
        200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable),
        401 | 403 => Err(Problem::Refused),
        code => Err(Problem::Status(code)),
    }
}

/// The one answer a JMAP request asked for. Stalwart answers 200 for every
/// method-level result, errors included, so: any `error` response is read
/// (`forbidden` is [`Problem::Refused`], anything else [`Problem::Unreadable`],
/// and only its short `type` word is ever logged); then exactly one response
/// must be there, with this method name and the call id `c1`. Gives its
/// arguments.
fn jmap_single<'a>(json: &'a Value, method: &str) -> Result<&'a Value, Problem> {
    let responses = json
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or(Problem::Unreadable)?;
    for response in responses {
        let parts = response.as_array().map(Vec::as_slice).unwrap_or_default();
        if parts.first().and_then(Value::as_str) == Some("error") {
            let kind = parts
                .get(1)
                .and_then(|args| args.get("type"))
                .and_then(Value::as_str)
                .filter(|kind| kind.len() <= 32 && kind.bytes().all(|b| b.is_ascii_alphanumeric()));
            return Err(if kind == Some("forbidden") {
                Problem::Refused
            } else {
                eprintln!(
                    "The mail server answered a request with an error of type {}.",
                    kind.unwrap_or("unknown")
                );
                Problem::Unreadable
            });
        }
    }
    let [only] = responses.as_slice() else {
        return Err(Problem::Unreadable);
    };
    match only.as_array().map(Vec::as_slice) {
        Some([name, args, call])
            if name.as_str() == Some(method) && call.as_str() == Some("c1") && args.is_object() =>
        {
            Ok(args)
        }
        _ => Err(Problem::Unreadable),
    }
}

/// The `type` word of a refusal inside a JMAP answer.
fn jmap_type(refusal: &Value) -> Option<&str> {
    refusal.get("type").and_then(Value::as_str)
}

/// An answer's map of results (`created`, `notCreated`, …): an object, or
/// absent or null (nothing).
fn jmap_map<'a>(
    args: &'a Value,
    name: &str,
) -> Result<Option<&'a serde_json::Map<String, Value>>, Problem> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(Problem::Unreadable),
    }
}

/// What a JMAP create answered: the new account's id from `created.new.id`
/// and nowhere else (a duplicate's answer names the *existing* account's id,
/// which is never read), or why not.
fn jmap_created(args: &Value) -> Result<String, Problem> {
    let created = jmap_map(args, "created")?.filter(|map| !map.is_empty());
    let refused = jmap_map(args, "notCreated")?.filter(|map| !map.is_empty());
    match (created, refused) {
        (Some(created), None) => {
            let mut only = created.iter();
            match (only.next(), only.next()) {
                (Some((name, made)), None) if name == "new" => made
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| account_id_ok(id))
                    .map(str::to_string)
                    .ok_or(Problem::Unreadable),
                _ => Err(Problem::Unreadable),
            }
        }
        (None, Some(refused)) => {
            let mut only = refused.iter();
            let (Some((name, why)), None) = (only.next(), only.next()) else {
                return Err(Problem::Unreadable);
            };
            if name != "new" {
                return Err(Problem::Unreadable);
            }
            match jmap_type(why) {
                // Only a clash on the address means the name is taken.
                Some("primaryKeyViolation")
                    if why
                        .get("properties")
                        .and_then(Value::as_array)
                        .is_some_and(|names| names.iter().any(|n| n.as_str() == Some("email"))) =>
                {
                    Err(Problem::Taken)
                }
                Some("forbidden") => Err(Problem::Refused),
                _ => Err(Problem::Unreadable),
            }
        }
        _ => Err(Problem::Unreadable),
    }
}

/// What a JMAP lock answered: `updated` must name exactly the account
/// asked about, and nothing else.
fn jmap_locked(args: &Value, id: &str) -> Result<(), Problem> {
    let updated = jmap_map(args, "updated")?.filter(|map| !map.is_empty());
    let refused = jmap_map(args, "notUpdated")?.filter(|map| !map.is_empty());
    match (updated, refused) {
        (Some(updated), None) => {
            let mut only = updated.keys();
            match (only.next(), only.next()) {
                (Some(name), None) if name == id => Ok(()),
                _ => Err(Problem::Unreadable),
            }
        }
        (None, Some(refused)) => {
            let mut only = refused.iter();
            match (only.next(), only.next()) {
                (Some((name, why)), None) if name == id => match jmap_type(why) {
                    Some("notFound") => Err(Problem::Status(404)),
                    Some("forbidden") => Err(Problem::Refused),
                    _ => Err(Problem::Unreadable),
                },
                _ => Err(Problem::Unreadable),
            }
        }
        _ => Err(Problem::Unreadable),
    }
}

/// Makes an account over JMAP: the domain's id first (its own request), then
/// the create. Gives the id from `created.new.id`.
async fn make_jmap(
    create: &AccountCall,
    target: &Target,
    path: &str,
    headers: &[(&str, &str)],
    values: &AccountValues<'_>,
) -> Result<String, Problem> {
    let mut domain_id = None;
    if let Some(domain) = &create.domain_id {
        let body = account_body(&domain.body, values).ok_or(Problem::Unreadable)?;
        let answer = ask(target, &create.method, path, headers, Body::Json(&body)).await?;
        let json = jmap_json(&answer)?;
        jmap_single(&json, "x:Domain/query")?;
        let Some(Value::Array(ids)) = template::lookup(&json, &domain.at) else {
            return Err(Problem::Unreadable);
        };
        domain_id = Some(match ids.as_slice() {
            [] => return Err(Problem::DomainUnknown),
            [Value::String(id)] if account_id_ok(id) => id.clone(),
            _ => return Err(Problem::Unreadable),
        });
    }
    let extra: Vec<(&'static str, &str)> = domain_id
        .as_deref()
        .map(|id| ("{domain_id}", id))
        .into_iter()
        .collect();
    let template = create.body.as_deref().ok_or(Problem::Unreadable)?;
    let body = fill_with_extra(template, values, &json_text, &extra).ok_or(Problem::Unreadable)?;
    let answer = ask(target, &create.method, path, headers, Body::Json(&body)).await?;
    let json = jmap_json(&answer)?;
    jmap_created(jmap_single(&json, "x:Account/set")?)
}

/// Whether the account with this id in the app still has this name. Not
/// found: [`Problem::Status`] 404; another name: [`Problem::NotTheSame`].
async fn jmap_same_name(
    target: &Target,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    id: &str,
    name: &str,
) -> Result<(), Problem> {
    let body = serde_json::json!({
        "using": ["urn:ietf:params:jmap:core", "urn:stalwart:jmap"],
        "methodCalls": [["x:Account/get", {"ids": [id], "properties": ["name"]}, "c1"]]
    })
    .to_string();
    let answer = ask(target, method, path, headers, Body::Json(&body)).await?;
    let json = jmap_json(&answer)?;
    let args = jmap_single(&json, "x:Account/get")?;
    match args
        .get("list")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        Some([]) => Err(Problem::Status(404)),
        Some([one]) => match one.get("name").and_then(Value::as_str) {
            Some(found) if found.eq_ignore_ascii_case(name) => Ok(()),
            Some(_) => Err(Problem::NotTheSame),
            None => Err(Problem::Unreadable),
        },
        _ => Err(Problem::Unreadable),
    }
}

/// Removes an account Bottleship made in the app. `name` is the name it
/// was made under (a JMAP lock checks it first).
/// The libraries an app lists, as (name, id), for the invite form and for
/// checking what an invite chose.
pub async fn read_libraries(
    integration: &Integration,
    target: &Target,
    key: &str,
) -> Result<Vec<(String, String)>, Problem> {
    let libraries = integration
        .accounts
        .as_ref()
        .and_then(|accounts| accounts.options.as_ref())
        .and_then(|options| options.libraries.as_ref())
        .ok_or(Problem::Unreadable)?;
    let acting = acting_for_accounts(integration);
    if acting.needs_key && key.is_empty() {
        return Err(Problem::NoKey);
    }
    let session = sign_in(&acting, target, key).await?;
    let headers: Vec<(&str, &str)> = session
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let answer = ask(target, "GET", &libraries.path, &headers, Body::Nothing).await;
    if let Some((method, out)) = &session.sign_out {
        let _ = ask(target, method, out, &headers, Body::Nothing).await;
    }
    let answer = answer?;
    let json: Value = match answer.status {
        200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?,
        401 | 403 => return Err(Problem::Refused),
        code => return Err(Problem::Status(code)),
    };
    let Value::Array(rows) = json else {
        return Err(Problem::Unreadable);
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            let name = template::lookup(row, &libraries.name).and_then(Value::as_str)?;
            let id = template::lookup(row, &libraries.id).and_then(Value::as_str)?;
            (account_id_ok(id) && !name.is_empty()).then(|| (name.to_string(), id.to_string()))
        })
        .take(200)
        .collect())
}

/// Applies what an invite chose to a new account: the account is read as the
/// app holds it, the chosen fields are changed and sent back. `chosen` is
/// (key, value): `1` or `0` for a yes/no, a number, or for `libraries` the
/// chosen ids joined by commas. Anything not in the file's list of choices
/// is ignored, and library ids the app does not list are dropped, so a
/// stored value can never reach a field the file did not name.
pub async fn apply_options(
    integration: &Integration,
    target: &Target,
    key: &str,
    id: &str,
    chosen: &[(String, String)],
) -> Result<(), Problem> {
    let options = integration
        .accounts
        .as_ref()
        .and_then(|accounts| accounts.options.as_ref())
        .ok_or(Problem::Unreadable)?;
    if !account_id_ok(id) {
        return Err(Problem::Unreadable);
    }
    let acting = acting_for_accounts(integration);
    if acting.needs_key && key.is_empty() {
        return Err(Problem::NoKey);
    }
    let listed = match (
        &options.libraries,
        chosen.iter().any(|(name, _)| name == "libraries"),
    ) {
        (Some(_), true) => Some(read_libraries(integration, target, key).await?),
        _ => None,
    };
    let read = options.read.replace("{id}", id);
    let write = options.write.replace("{id}", id);
    let session = sign_in(&acting, target, key).await?;
    let headers: Vec<(&str, &str)> = session
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let done = async {
        let answer = ask(target, "GET", &read, &headers, Body::Nothing).await?;
        let mut json: Value = match answer.status {
            200..=299 => serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?,
            401 | 403 => return Err(Problem::Refused),
            code => return Err(Problem::Status(code)),
        };
        let Some(Value::Object(object)) = json.get_mut(&options.object) else {
            return Err(Problem::Unreadable);
        };
        for (name, value) in chosen {
            if let Some(choice) = options.choices.iter().find(|choice| &choice.key == name) {
                match choice.kind {
                    ChoiceKind::Toggle => {
                        object.insert(choice.set.clone(), Value::Bool(value == "1"));
                    }
                    ChoiceKind::Number => {
                        if let Ok(number) = value.parse::<i64>()
                            && (0..=CHOICE_NUMBER_MAX).contains(&number)
                        {
                            object.insert(choice.set.clone(), Value::from(number));
                        }
                    }
                }
            } else if name == "libraries"
                && let (Some(libraries), Some(listed)) = (&options.libraries, &listed)
            {
                let ids: Vec<Value> = value
                    .split(',')
                    .filter(|wanted| listed.iter().any(|(_, id)| id == wanted))
                    .map(|id| Value::String(id.to_string()))
                    .collect();
                object.insert(libraries.all.clone(), Value::Bool(false));
                object.insert(libraries.list.clone(), Value::Array(ids));
            }
        }
        let body =
            serde_json::to_string(&json[&options.object]).map_err(|_| Problem::Unreadable)?;
        let sent = ask(target, "POST", &write, &headers, Body::Json(&body)).await?;
        match sent.status {
            200..=299 => Ok(()),
            401 | 403 => Err(Problem::Refused),
            code => Err(Problem::Status(code)),
        }
    }
    .await;
    if let Some((method, out)) = &session.sign_out {
        let _ = ask(target, method, out, &headers, Body::Nothing).await;
    }
    done
}

/// Sets one account's password in the app to `password`, with the
/// connection's key. The caller shows it once and never keeps it.
pub async fn set_account_password(
    integration: &Integration,
    target: &Target,
    key: &str,
    id: &str,
    password: &str,
) -> Result<(), Problem> {
    let accounts = integration.accounts.as_ref().ok_or(Problem::Unreadable)?;
    let call = accounts.password.as_ref().ok_or(Problem::Unreadable)?;
    let acting = acting_for_accounts(integration);
    if !account_id_ok(id) || (acting.needs_key && key.is_empty()) || password.is_empty() {
        return Err(Problem::Unreadable);
    }
    let path = call.path.replace("{id}", id);
    let body = call.body.as_deref().and_then(|body| {
        fill_with_extra(
            body,
            &AccountValues {
                username: "",
                password,
                email: "",
                domain: "",
            },
            &json_text,
            &[],
        )
    });
    let Some(body) = body else {
        return Err(Problem::Unreadable);
    };
    let session = sign_in(&acting, target, key).await?;
    let headers: Vec<(&str, &str)> = session
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let answer = ask(target, &call.method, &path, &headers, Body::Json(&body)).await;
    if let Some((method, out)) = &session.sign_out {
        let _ = ask(target, method, out, &headers, Body::Nothing).await;
    }
    match answer?.status {
        200..=299 => Ok(()),
        401 | 403 => Err(Problem::Refused),
        code => Err(Problem::Status(code)),
    }
}

pub async fn remove_account(
    integration: &Integration,
    target: &Target,
    key: &str,
    id: &str,
    name: &str,
) -> Result<(), Problem> {
    let accounts = integration.accounts.as_ref().ok_or(Problem::Unreadable)?;
    let acting = acting_for_accounts(integration);
    let remove = &accounts.remove;
    if !account_id_ok(id)
        || (acting.needs_key && key.is_empty())
        || (remove.jmap && name.is_empty())
    {
        return Err(Problem::Unreadable);
    }
    let path = remove.path.replace("{id}", id);
    // Locking: a new random password nobody keeps, so the account stays with
    // what it holds and can't be signed in to (step 45d).
    let password = match remove.style {
        RemoveStyle::Lock if !remove.jmap => {
            crate::onboarding::new_password().ok_or(Problem::Unreadable)?
        }
        // By hand sends nothing at all: the caller never gets here.
        RemoveStyle::ByHand => return Err(Problem::Unreadable),
        RemoveStyle::Lock | RemoveStyle::Delete => String::new(),
    };
    // A JMAP lock names the account in its body, filled in as escaped JSON
    // text in the same single pass.
    let extra: &[(&'static str, &str)] = if remove.jmap { &[("{id}", id)] } else { &[] };
    let body = remove.body.as_deref().map(|body| {
        fill_with_extra(
            body,
            &AccountValues {
                username: "",
                password: &password,
                email: "",
                domain: "",
            },
            &json_text,
            extra,
        )
    });
    let body = match &body {
        None => Body::Nothing,
        Some(Some(body)) => Body::Json(body),
        Some(None) => return Err(Problem::Unreadable),
    };
    let session = sign_in(&acting, target, key).await?;
    let headers: Vec<(&str, &str)> = session
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    // Stalwart gives an id out again once its account is deleted, so before
    // a lock the id must still be the member's mailbox: its name is asked
    // first, and anything else is left alone.
    let checked = if remove.jmap {
        jmap_same_name(target, &remove.method, &path, &headers, id, name).await
    } else {
        Ok(())
    };
    let answer = match checked {
        Ok(()) => ask(target, &remove.method, &path, &headers, body).await,
        Err(problem) => Err(problem),
    };
    if let Some((method, out)) = &session.sign_out {
        let _ = ask(target, method, out, &headers, Body::Nothing).await;
    }
    let answer = answer?;
    if remove.jmap {
        // 401 and 403 are the key or its address being refused: said once,
        // never asked again (Stalwart can ban an address).
        let json = jmap_json(&answer)?;
        return jmap_locked(jmap_single(&json, "x:Account/set")?, id);
    }
    match answer.status {
        200..=299 => Ok(()),
        // Gone already counts as removed, but only when the app itself says
        // so: a proxy's or a wrong address's bare 404 would otherwise drop
        // the record of an account that still works. A lock that finds
        // nothing is a problem to look at, not a success (review,
        // 2026-11-20).
        404 if remove.style == RemoveStyle::Delete
            && serde_json::from_str::<Value>(&answer.body).is_ok() =>
        {
            Ok(())
        }
        401 | 403 => Err(Problem::Refused),
        code => Err(Problem::Status(code)),
    }
}

/// Asks the app and makes the tile's lines.
pub async fn run(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    now: i64,
) -> Result<Vec<Line>, Problem> {
    run_all(integration, target, key, now, None)
        .await
        .map(|found| found.lines)
}

/// Everything one run of an integration found.
#[derive(Debug, Default)]
pub struct Found {
    pub lines: Vec<Line>,
    /// Device records (step 44), from reads that make them.
    pub devices: Vec<devices::Device>,
    /// Summary numbers, for the history (step 49b).
    pub numbers: Vec<crate::history::Number>,
    /// The optional reads that gave nothing, by their place in the file's
    /// list, from 0.
    pub skipped: Vec<usize>,
}

/// The lines of one of the integration's views; `""` is its tile's own.
/// With `pictures` (the connection and its stored address), the lines'
/// pictures not kept yet are fetched in the same run (widget faces, part 4).
pub async fn run_view(
    integration: &Integration,
    view: &str,
    target: &Target,
    key: Option<&str>,
    now: i64,
    pictures: Option<(i64, &str)>,
) -> Result<Vec<Line>, Problem> {
    let mut acting = integration.clone();
    if !view.is_empty() {
        let Some(reads) = integration.views.get(view) else {
            return Err(Problem::Unavailable);
        };
        acting.reads = reads.clone();
    }
    run_all(&acting, target, key, now, pictures)
        .await
        .map(|found| found.lines)
}

/// The numbers of the graph view: those the file names with a
/// `graph_<name>` word.
pub async fn run_graph(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    now: i64,
) -> Result<Vec<Named>, Problem> {
    let Some(reads) = integration.views.get(crate::boards::reads::GRAPH_VIEW) else {
        return Err(Problem::Unavailable);
    };
    let mut acting = integration.clone();
    acting.reads = reads.clone();
    Ok(run_all(&acting, target, key, now, None)
        .await?
        .numbers
        .into_iter()
        .filter(|number| {
            integration
                .words
                .contains_key(&["graph_", &number.name].concat())
        })
        .map(|number| (number.name, number.value))
        .collect())
}

/// A sign-in kept from one run to the next, in memory only: the open map
/// asks every few seconds and must not sign in each time (#590). Only a
/// session that needs no signing out is kept, and only while it is used.
pub struct Kept {
    session: Session,
    used: std::time::Instant,
    /// Where it was made and with which key: it is used nowhere else, so a
    /// connection whose address or key changed signs in afresh.
    address: crate::fetch::AppAddress,
    trusted: Option<Vec<u8>>,
    key: String,
}

impl Kept {
    /// Whether it was used recently enough to be used again.
    pub fn fresh(&self) -> bool {
        self.used.elapsed() < KEPT_FOR
    }
}

/// A kept sign-in not used for this long is given up (OpenWrt ends an idle
/// session after a minute).
const KEPT_FOR: std::time::Duration = std::time::Duration::from_secs(30);

/// [`run`], keeping the device records too, and with `pictures` (see
/// [`run_view`]) fetching the lines' pictures before signing out.
pub async fn run_all(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    now: i64,
    pictures: Option<(i64, &str)>,
) -> Result<Found, Problem> {
    run_kept(integration, target, key, now, pictures, None).await
}

/// [`run_all`] for a caller that asks again within seconds: the sign-in of
/// the last run is used again where it can be, and this run's is left in
/// `kept` for the next. A run that fails leaves nothing, so the next one
/// signs in afresh.
pub async fn run_again(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    now: i64,
    kept: &mut Option<Kept>,
) -> Result<Found, Problem> {
    run_kept(integration, target, key, now, None, Some(kept)).await
}

async fn run_kept(
    integration: &Integration,
    target: &Target,
    key: Option<&str>,
    now: i64,
    pictures: Option<(i64, &str)>,
    mut kept: Option<&mut Option<Kept>>,
) -> Result<Found, Problem> {
    let key = key.unwrap_or("");
    if integration.needs_key && key.is_empty() {
        return Err(Problem::NoKey);
    }
    // A key that goes into the address is checked again here and put where
    // `{key}` stands, whatever was stored.
    let keyed;
    let integration = if integration.key_is_path() {
        if !path_key_ok(key) {
            return Err(Problem::NoKey);
        }
        let mut copy = integration.clone();
        for read in copy.reads.iter_mut() {
            read.path = read.path.replace("{key}", key);
        }
        keyed = copy;
        &keyed
    } else {
        integration
    };
    let again = kept.as_deref_mut().and_then(Option::take).filter(|kept| {
        kept.used.elapsed() < KEPT_FOR
            && kept.address == target.address
            && kept.trusted == target.trusted
            && kept.key == key
    });
    let session = match again {
        Some(kept) => kept.session,
        None => sign_in(integration, target, key).await?,
    };
    // Never one that is signed out of below.
    let to_keep = (kept.is_some() && session.sign_out.is_none()).then(|| session.clone());
    let Session {
        headers,
        query,
        sign_out,
        secrets: more_secrets,
        body_token,
        form,
        places,
    } = session;
    let placed;
    let integration = if places.is_empty() {
        integration
    } else {
        let mut copy = integration.clone();
        for read in copy.reads.iter_mut() {
            for (stands_for, id) in &places {
                read.path = read.path.replace(stands_for, id);
            }
        }
        placed = copy;
        &placed
    };
    let header_refs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    // The key itself first, where the file says what it must be like.
    if let Some(check) = &integration.key_check
        && let Err(problem) = check_key(check, target, &header_refs).await
    {
        if let Some((method, out)) = &sign_out {
            let _ = ask(target, method, out, &header_refs, Body::Nothing).await;
        }
        return Err(problem);
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut devices: Vec<devices::Device> = Vec::new();
    let mut own_router = devices::OwnRouter::default();
    let mut numbers: Vec<crate::history::Number> = Vec::new();
    let mut result = Ok(());
    let mut skipped: Vec<usize> = Vec::new();
    // The open map asks every few seconds and says what it skipped once.
    let quiet = kept.is_some();
    let asked = std::sync::Mutex::new(Vec::new());
    let asking = Asking {
        target,
        headers: &header_refs,
        query: &query,
        body_token: body_token.as_deref(),
        form: form.as_deref(),
        asked: &asked,
    };
    for (index, read) in integration.reads.iter().enumerate() {
        match read_one(integration, read, &asking, now).await {
            Ok((mut found, more, found_numbers)) => {
                if read.graph_under_first.is_some() {
                    if let (Some(first), Some(drawn)) = (lines.first_mut(), found.pop()) {
                        first.graph = drawn.graph;
                        first.graph_label = drawn.graph_label;
                    }
                } else {
                    lines.append(&mut found);
                }
                numbers.extend(found_numbers.into_iter().map(|(name, value)| {
                    crate::history::Number {
                        read: index,
                        name,
                        value,
                    }
                }));
                let more = match &read.devices {
                    Some(shape) => own_router.take(shape, more),
                    None => more,
                };
                // The same device from two reads is one device.
                for device in more {
                    devices::merge(&mut devices, device);
                }
            }
            // Only what went wrong is logged: the stored form holds no key,
            // token or answer.
            Err(problem) if read.optional => {
                skipped.push(index);
                if !quiet {
                    eprintln!(
                        "integration {}: optional read {} skipped: {}",
                        integration.key,
                        index + 1,
                        problem.to_stored()
                    );
                }
            }
            Err(problem) if read.or_say.is_some() => {
                eprintln!(
                    "integration {}: read {} skipped: {}",
                    integration.key,
                    index + 1,
                    problem.to_stored()
                );
                let said = read
                    .or_say
                    .as_ref()
                    .and_then(|key| integration.words.get(key));
                lines.push(
                    Line::new("", "", None)
                        .looking(crate::widgets::Look::Number)
                        .headed(said.cloned()),
                );
            }
            Err(problem) => {
                result = Err(problem);
                break;
            }
        }
    }
    // A line that would show the key or the session's token is dropped
    // (review, 2026-11-18: a file must not be able to put them on a tile).
    let secrets: Vec<&str> = [key]
        .into_iter()
        .chain(
            headers
                .iter()
                // Fixed headers are ordinary words, not secrets.
                .filter(|(name, value)| {
                    !integration
                        .headers
                        .iter()
                        .any(|fixed| fixed.name == *name && fixed.value == *value)
                })
                .map(|(_, value)| value.as_str()),
        )
        .chain(more_secrets.iter().map(String::as_str))
        .filter(|secret| secret.len() >= 8)
        .collect();
    keep_secrets_off(&mut lines, &secrets);
    // Pictures, from lines that passed that check, while still signed in
    // (widget faces, part 4). Only a successful run's.
    if let (Some((connection, address)), Ok(())) = (pictures, &result) {
        crate::boards::line_pictures::fetch_new(
            connection,
            target,
            address,
            &header_refs,
            &lines,
            now,
        )
        .await;
    }
    if let Some((method, out)) = sign_out {
        // Best effort: an unclosed session simply runs out later.
        let _ = ask(target, method, &out, &header_refs, Body::Nothing).await;
    }
    // What the file's reads said about the router itself goes to the router.
    own_router.settle(&mut devices);
    devices::keep_secrets_off(&mut devices, &secrets);
    // A session is kept only when every read answered with it: one that the
    // app no longer knows (a restart) makes the next run sign in afresh.
    if let (Some(slot), Some(session), Ok(()), true) = (kept, to_keep, &result, skipped.is_empty())
    {
        *slot = Some(Kept {
            session,
            used: std::time::Instant::now(),
            address: target.address.clone(),
            trusted: target.trusted.clone(),
            key: key.to_string(),
        });
    }
    numbers.retain(|number| {
        let written = number.value.to_string();
        !secrets.iter().any(|secret| written.contains(secret))
    });
    match result {
        // Asked without a key, and the app wants one.
        Err(Problem::Refused) if key.is_empty() => Err(Problem::NoKey),
        Err(problem) => Err(problem),
        Ok(()) => Ok(Found {
            lines,
            devices,
            numbers,
            skipped,
        }),
    }
}

/// Asks the app about the key ([`KeyCheck`]): refused is refused, and an
/// answer that doesn't say what the file expects means the key can do too
/// much.
async fn check_key(
    check: &KeyCheck,
    target: &Target,
    headers: &[(&str, &str)],
) -> Result<(), Problem> {
    let answer = ask(target, "GET", &check.path, headers, Body::Nothing).await?;
    match answer.status {
        200..=299 => {}
        401 | 403 => return Err(Problem::Refused),
        code => return Err(Problem::Status(code)),
    }
    let json: Value = serde_json::from_str(&answer.body).map_err(|_| Problem::Unreadable)?;
    let context = Context {
        row: &json,
        soonest: None,
        words: None,
    };
    if check
        .expect
        .iter()
        .all(|expected| template::fill(expected, &context).is_some())
    {
        Ok(())
    } else {
        Err(Problem::KeyTooStrong)
    }
}

/// Drops lines showing any of `secrets` (the key, a session's token).
fn keep_secrets_off(lines: &mut Vec<Line>, secrets: &[&str]) {
    lines.retain(|line| {
        // Everything a line can carry: its words, its cells (shown on the
        // table face; missed before 2026-11-30) and its picture's path, as
        // written and with its `%` codes undone.
        let picture = line.picture.as_deref().unwrap_or("");
        let link = line.link.as_deref().unwrap_or("");
        let decoded = percent_encoding::percent_decode_str(picture).decode_utf8_lossy();
        !secrets
            .iter()
            .filter(|secret| !secret.is_empty())
            .any(|secret| {
                line.main.contains(secret)
                    || line.sub.contains(secret)
                    || line.heading.as_deref().unwrap_or("").contains(secret)
                    || line.from.as_deref().unwrap_or("").contains(secret)
                    || line
                        .cells
                        .iter()
                        .any(|cell| cell.label.contains(secret) || cell.text.contains(secret))
                    || picture.contains(secret)
                    || link.contains(secret)
                    || decoded.contains(secret)
            })
    });
}

/// How every read of one run is asked: where, and with what sign-in.
struct Asking<'a> {
    target: &'a Target,
    headers: &'a [(&'a str, &'a str)],
    query: &'a [(String, String)],
    body_token: Option<&'a str>,
    /// `post_field`: every read posts this form (the key as one field).
    form: Option<&'a str>,
    /// Answers of this run that a later read's `join` asks for again: the
    /// app is asked once.
    asked: &'a std::sync::Mutex<Vec<Asked>>,
}

/// A read's path and posted JSON as the file has them, and its answer.
type Asked = (String, Option<String>, Value);

/// One read's lines, device records, and summary numbers.
type ReadFound = (Vec<Line>, Vec<devices::Device>, Vec<Named>);

async fn read_one(
    integration: &Integration,
    read: &Read,
    asking: &Asking<'_>,
    now: i64,
) -> Result<ReadFound, Problem> {
    let Asking {
        target,
        headers,
        query,
        body_token,
        form,
        asked,
    } = *asking;
    let with_query = |path: String| with_query(query, path);
    let path = with_query(fill_path(&read.path, now).ok_or(Problem::Unreadable)?);
    let mut session_value: Option<String> = None;
    let posted = posted(read.post.as_deref(), body_token)?;
    // A redirect is never followed, so a posted key goes out once, to the
    // connection's own address.
    let (method, body) = match (&posted, form) {
        (Some(post), _) => ("POST", Body::Json(post)),
        (None, Some(form)) => ("POST", Body::Form(form)),
        (None, None) => ("GET", Body::Nothing),
    };
    if read.reader == Reader::Warrior {
        let parsed = warrior::listen(target, now).await?;
        let (lines, numbers) = lines_and_numbers(integration, read, &parsed, now)?;
        return Ok((lines, devices_from(read, &parsed)?, numbers));
    }
    if let Some(each) = &read.each {
        return read_each(integration, read, each, asking, now).await;
    }
    let mut answer = ask(target, method, &path, headers, body).await?;
    // Transmission: a 409 hands out the session header; asked once more with
    // it, never again.
    if answer.status == 409
        && let Some(name) = &read.session_header
        && let Some(value) = answer.header(name).map(str::to_string)
        && value.len() <= 200
        && value.bytes().all(|b| b.is_ascii_graphic())
    {
        let mut again: Vec<(&str, &str)> = headers.to_vec();
        again.push((name.as_str(), value.as_str()));
        answer = ask(target, method, &path, &again, body).await?;
        session_value = Some(value);
    }
    let mut read = std::borrow::Cow::Borrowed(read);
    if answer.status == 404
        && let Some(other) = &read.or_path
    {
        let other = with_query(fill_path(other, now).ok_or(Problem::Unreadable)?);
        answer = ask(target, method, &other, headers, body).await?;
        if let Some(rows) = read.or_rows.clone() {
            read.to_mut().rows = Some(rows);
        }
    }
    let read = read.as_ref();
    match answer.status {
        200..=299 => {}
        401 | 403 => return Err(Problem::Refused),
        code => return Err(Problem::Status(code)),
    }
    let mut parsed = readers::read(read.reader, &answer.body).ok_or(Problem::Unreadable)?;
    // Omada says no inside a 200.
    if matches!(integration.sign_in, SignIn::Omada) {
        omada_worked(&parsed)?;
    }
    let same = |path: &str, post: Option<&str>, other: &Read| {
        other.join.as_ref().is_some_and(|join| {
            join.path.as_deref().unwrap_or(&other.path) == path && join.post.as_deref() == post
        })
    };
    if read.join.is_none()
        && integration
            .reads
            .iter()
            .any(|other| same(&read.path, read.post.as_deref(), other))
        && let Ok(mut asked) = asked.lock()
    {
        asked.push((read.path.clone(), read.post.clone(), parsed.clone()));
    }
    if let Some(join) = &read.join {
        let path = join.path.as_deref().unwrap_or(&read.path);
        let known = asked.lock().ok().and_then(|asked| {
            asked
                .iter()
                .find(|(asked, post, _)| asked == path && post.as_deref() == join.post.as_deref())
                .map(|(_, _, answer)| answer.clone())
        });
        let more = match known {
            Some(answer) => answer,
            None => {
                let answer = ask_more(asking, read.reader, path, join.post.as_deref(), now).await?;
                // Another read of this run may want the same answer beside
                // its rows.
                if let Ok(mut asked) = asked.lock() {
                    asked.push((path.to_string(), join.post.clone(), answer.clone()));
                }
                answer
            }
        };
        joined(&mut parsed, read, join, &more);
    }
    let (mut lines, mut numbers) = lines_and_numbers(integration, read, &parsed, now)?;
    let mut found = devices_from(read, &parsed)?;
    // The session id the app handed out never shows on a tile.
    if let Some(value) = session_value.as_deref().filter(|value| value.len() >= 8) {
        keep_secrets_off(&mut lines, &[value]);
        devices::keep_secrets_off(&mut found, &[value]);
        keep_secrets_off_numbers(&mut numbers, &[value]);
    }
    Ok((lines, found, numbers))
}

/// A path with the sign-in's query parameters added.
fn with_query(query: &[(String, String)], mut path: String) -> String {
    for (name, value) in query {
        path.push(if path.contains('?') { '&' } else { '?' });
        path.push_str(&format!(
            "{}={}",
            crate::web::form::percent_encode(name),
            crate::web::form::percent_encode(value)
        ));
    }
    path
}

/// A read's posted JSON, with `{token}` filled in as escaped JSON text (it
/// sits inside quotes).
fn posted(post: Option<&str>, body_token: Option<&str>) -> Result<Option<String>, Problem> {
    Ok(match (post, body_token) {
        (Some(post), Some(token)) => {
            Some(post.replace("{token}", &json_inner(token).ok_or(Problem::Unreadable)?))
        }
        (Some(post), None) => Some(post.to_string()),
        (None, _) => None,
    })
}

/// One more answer for a read (`join`, `each`): asked as the read itself
/// is, without its second tries.
async fn ask_more(
    asking: &Asking<'_>,
    reader: Reader,
    path: &str,
    post: Option<&str>,
    now: i64,
) -> Result<Value, Problem> {
    let path = with_query(
        asking.query,
        fill_path(path, now).ok_or(Problem::Unreadable)?,
    );
    let posted = posted(post, asking.body_token)?;
    let (method, body) = match (&posted, asking.form) {
        (Some(post), _) => ("POST", Body::Json(post)),
        (None, Some(form)) => ("POST", Body::Form(form)),
        (None, None) => ("GET", Body::Nothing),
    };
    let answer = ask(asking.target, method, &path, asking.headers, body).await?;
    match answer.status {
        200..=299 => {}
        401 | 403 => return Err(Problem::Refused),
        code => return Err(Problem::Status(code)),
    }
    readers::read(reader, &answer.body).ok_or(Problem::Unreadable)
}

/// Puts beside each row of `answer` its entry in `more` (see [`Join`]). A
/// row without an entry stays as it is.
pub fn joined(answer: &mut Value, read: &Read, join: &Join, more: &Value) {
    let entries = match template::lookup(more, &join.rows) {
        Some(Value::Object(entries)) => Some(entries),
        // A plain list, searched with `by` (MikroTik's interfaces).
        Some(Value::Array(_)) if join.by.is_some() => None,
        _ => return,
    };
    let list = match template::lookup(more, &join.rows) {
        Some(Value::Array(list)) => list.as_slice(),
        _ => &[],
    };
    let entry_of = |name: String| -> Option<Value> {
        let Some(by) = &join.by else {
            return entries?.get(&name).cloned();
        };
        let says = |entry: &Value| {
            template::lookup(entry, by)
                .and_then(template::as_words)
                .as_ref()
                == Some(&name)
        };
        let Some(entries) = entries else {
            return list
                .iter()
                .take(MAX_SUMMARY_ROWS)
                .find(|entry| says(entry))
                .cloned();
        };
        let (key, entry) = entries
            .iter()
            .take(MAX_SUMMARY_ROWS)
            .find(|(_, entry)| says(entry))?;
        let mut entry = entry.clone();
        if let (Some(field), Value::Object(fields)) = (&join.keyed, &mut entry) {
            fields.insert(field.clone(), Value::String(key.clone()));
        }
        Some(entry)
    };
    let mut here = answer;
    for part in read.rows.as_deref().unwrap_or("").split('.') {
        if part.is_empty() {
            continue;
        }
        let next = match here {
            Value::Object(map) => map.get_mut(part),
            Value::Array(items) => part.parse::<usize>().ok().and_then(|at| items.get_mut(at)),
            _ => None,
        };
        let Some(next) = next else {
            return;
        };
        here = next;
    }
    let rows: Vec<&mut Value> = match here {
        Value::Array(rows) => rows.iter_mut().collect(),
        // Keyed rows, or one row.
        Value::Object(rows) if read.keyed.is_some() => rows.values_mut().collect(),
        one => vec![one],
    };
    for row in rows.into_iter().take(MAX_SUMMARY_ROWS) {
        let entry = template::lookup(row, &join.on)
            .and_then(template::as_words)
            .and_then(entry_of);
        if let (Some(entry), Value::Object(fields)) = (entry, row) {
            fields.insert(join.under.clone(), entry);
        }
    }
}

/// Whether a name a first answer listed may stand where `{each}` does: it
/// goes into a path or into posted JSON as it is.
fn each_name_ok(name: &str) -> bool {
    (1..=MAX_EACH_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// The rows of one answer of an `each` read, with what the answer says once
/// carried into each; `None` when the answer doesn't fill `expect`.
pub fn each_rows(
    integration: &Integration,
    read: &Read,
    each: &Each,
    answer: &Value,
) -> Option<Vec<Value>> {
    let whole = template::Context {
        row: answer,
        soonest: None,
        words: Some(&integration.words),
    };
    if read
        .expect
        .iter()
        .any(|expected| template::fill(expected, &whole).is_none())
    {
        return None;
    }
    let carried: Vec<(&String, &Value)> = each
        .carry
        .iter()
        .filter_map(|(name, path)| Some((name, template::lookup(answer, path)?)))
        .collect();
    Some(
        rows_of(read, answer, 2 * devices::MAX_DEVICES)
            .into_iter()
            .map(|row| {
                let mut row = row.into_owned();
                if let Value::Object(fields) = &mut row {
                    for (name, value) in &carried {
                        fields.insert((*name).clone(), (*value).clone());
                    }
                }
                row
            })
            .collect(),
    )
}

/// The read, with every answer's rows already gathered into one list.
pub fn each_gathered(read: &Read) -> Read {
    let mut plain = read.clone();
    plain.rows = Some(String::new());
    plain.keyed = None;
    plain.matching.clear();
    plain.expect.clear();
    plain.each = None;
    plain
}

/// A read asked once for each thing a first answer lists (see [`Each`]).
async fn read_each(
    integration: &Integration,
    read: &Read,
    each: &Each,
    asking: &Asking<'_>,
    now: i64,
) -> Result<ReadFound, Problem> {
    let path = each.path.as_deref().unwrap_or(&read.path);
    let listed = ask_more(asking, read.reader, path, each.post.as_deref(), now).await?;
    let Some(Value::Array(names)) = template::lookup(&listed, &each.rows) else {
        return Err(Problem::Unreadable);
    };
    let mut rows: Vec<Value> = Vec::new();
    for name in names
        .iter()
        .filter_map(Value::as_str)
        .filter(|name| each_name_ok(name))
        .take(MAX_EACH)
    {
        let path = read.path.replace("{each}", name);
        let post = read.post.as_ref().map(|post| post.replace("{each}", name));
        let answer = ask_more(asking, read.reader, &path, post.as_deref(), now).await?;
        if let Some(more) = each_rows(integration, read, each, &answer) {
            rows.extend(more);
        }
    }
    let all = Value::Array(rows);
    let plain = each_gathered(read);
    let (lines, numbers) = lines_and_numbers(integration, &plain, &all, now)?;
    Ok((lines, devices_from(&plain, &all)?, numbers))
}

/// Drops numbers whose written form shows any of `secrets`, like lines.
fn keep_secrets_off_numbers(numbers: &mut Vec<Named>, secrets: &[&str]) {
    numbers.retain(|(_, value)| {
        let written = value.to_string();
        !secrets.iter().any(|secret| written.contains(secret))
    });
}

/// A read's rows: the answer itself, a list in it, or (with `keyed`) an
/// object's entries, each with its name added under the `keyed` field.
fn rows_of<'a>(read: &Read, answer: &'a Value, most: usize) -> Vec<std::borrow::Cow<'a, Value>> {
    use std::borrow::Cow;
    let Some(path) = &read.rows else {
        return vec![Cow::Borrowed(answer)];
    };
    match (template::lookup(answer, path), &read.keyed) {
        (Some(Value::Object(entries)), Some(field)) => entries
            .iter()
            .map(|(name, value)| {
                let mut row = match value {
                    Value::Object(fields) => fields.clone(),
                    other => {
                        let mut fields = serde_json::Map::new();
                        fields.insert("value".into(), other.clone());
                        fields
                    }
                };
                row.insert(field.clone(), Value::String(name.clone()));
                Cow::Owned(Value::Object(row))
            })
            .filter(|row| matches_read(read, row))
            .take(most)
            .collect(),
        (_, Some(_)) => Vec::new(),
        (Some(Value::Array(rows)), None) => rows
            .iter()
            .filter(|row| matches_read(read, row))
            .take(most)
            .map(Cow::Borrowed)
            .collect(),
        // XML with one element where there could be several: one row.
        (Some(object @ Value::Object(_)), None) if matches_read(read, object) => {
            vec![Cow::Borrowed(object)]
        }
        _ => Vec::new(),
    }
}

/// Whether a row says what the read's `match` asks for (every pair).
fn matches_read(read: &Read, row: &Value) -> bool {
    read.matching.iter().all(|(path, wanted)| {
        let Some(said) = template::lookup(row, path).and_then(template::as_words) else {
            return false;
        };
        match wanted.strip_suffix('*') {
            Some(start) => said.starts_with(start),
            None => said == *wanted,
        }
    })
}

/// The rows that fill every one of the read's `only` templates.
fn kept<'a>(
    read: &Read,
    words: &'a std::collections::BTreeMap<String, String>,
    rows: Vec<std::borrow::Cow<'a, Value>>,
) -> Vec<std::borrow::Cow<'a, Value>> {
    if read.only.is_empty() {
        return rows;
    }
    rows.into_iter()
        .filter(|row| {
            let context = template::Context {
                row: row.as_ref(),
                soonest: None,
                words: Some(words),
            };
            read.only
                .iter()
                .all(|kept| template::fill(kept, &context).is_some())
        })
        .collect()
}

/// The device records a read makes from an answer (none, if it makes none).
/// Rows past the usual row limit count here too, up to
/// [`devices::MAX_DEVICES`]: a home network can be bigger than a tile.
/// A device read whose rows aren't there is an error answer (OpenWrt's
/// "access denied"), not an empty network.
pub fn devices_from(read: &Read, answer: &Value) -> Result<Vec<devices::Device>, Problem> {
    let Some(shape) = &read.devices else {
        return Ok(Vec::new());
    };
    let there = read
        .rows
        .as_deref()
        .map(|path| template::lookup(answer, path));
    if !matches!(there, Some(Some(Value::Array(_) | Value::Object(_)))) {
        return Err(Problem::Unreadable);
    }
    // Twice the limit: the same device may be listed more than once.
    let rows = rows_of(read, answer, 2 * devices::MAX_DEVICES);
    Ok(devices::devices(shape, rows.iter().map(|row| row.as_ref())))
}

/// The lines a read makes from an answer (its own function, so recorded
/// answers can be tested without an app).
pub fn lines_from(
    integration: &Integration,
    read: &Read,
    answer: &Value,
    now: i64,
) -> Result<Vec<Line>, Problem> {
    lines_and_numbers(integration, read, answer, now).map(|(lines, _)| lines)
}

/// A summary's number and its name (`count`, or a sum's).
pub type Named = (String, f64);

/// [`lines_from`], with the numbers of a summary (its `count` and each
/// sum, by name) for the history (step 49b).
pub fn lines_and_numbers(
    integration: &Integration,
    read: &Read,
    answer: &Value,
    now: i64,
) -> Result<(Vec<Line>, Vec<Named>), Problem> {
    // What the answer must say before anything is read from it.
    let whole = template::Context {
        row: answer,
        soonest: None,
        words: Some(&integration.words),
    };
    if read
        .expect
        .iter()
        .any(|expected| template::fill(expected, &whole).is_none())
    {
        return Err(Problem::Unreadable);
    }
    let single = read.rows.is_none() || read.summary;
    // Keyed rows come from an object; anything else is an error answer
    // (OpenWrt's "access denied"), not an empty network.
    if let (Some(path), Some(_)) = (&read.rows, &read.keyed)
        && !matches!(template::lookup(answer, path), Some(Value::Object(_)))
    {
        return Err(Problem::Unreadable);
    }
    let found = kept(read, &integration.words, rows_of(read, answer, MAX_ROWS));
    let mut rows: Vec<&Value> = found.iter().map(|row| row.as_ref()).collect();
    let counted;
    let mut numbers = Vec::new();
    if read.summary {
        // A device read counts its devices, all of them, not the rows a
        // tile shows (review, 2026-11-19).
        // Every row of the answer, not only the ones a tile shows.
        let all = if read.devices.is_some() && read.sums.is_empty() {
            Vec::new()
        } else {
            kept(
                read,
                &integration.words,
                rows_of(read, answer, MAX_SUMMARY_ROWS),
            )
        };
        let count = match &read.devices {
            Some(_) => devices_from(read, answer)?.len(),
            None => all.len(),
        };
        let mut summary = serde_json::Map::new();
        summary.insert("count".into(), Value::from(count));
        #[allow(clippy::cast_precision_loss)]
        numbers.push(("count".to_string(), count as f64));
        for (name, path) in &read.sums {
            let mut found = all
                .iter()
                .filter_map(|row| template::lookup(row.as_ref(), path))
                .filter_map(|value| {
                    value
                        .as_f64()
                        .or_else(|| value.as_str()?.trim().parse().ok())
                })
                .filter(|number: &f64| number.is_finite())
                .peekable();
            // The app left it out: missing, so a graph has a gap there
            // and not a fall to 0. Nothing to add up is still 0.
            if !all.is_empty() && found.peek().is_none() {
                continue;
            }
            let total: f64 = found.sum();
            if total.is_finite() {
                summary.insert(name.clone(), Value::from(total));
                numbers.push((name.clone(), total));
            }
        }
        counted = Value::Object(summary);
        rows = vec![&counted];
    }
    let heading = read
        .heading
        .as_ref()
        .and_then(|key| integration.words.get(key))
        .and_then(|words| {
            template::fill(
                words,
                &template::Context {
                    row: answer,
                    soonest: None,
                    words: Some(&integration.words),
                },
            )
        });
    if let Some(field) = &read.graph_under_first {
        let unit = f64::from(read.graph_unit.unwrap_or(1).max(1));
        let mut drawn: Vec<Value> = rows
            .iter()
            .filter_map(|row| template::lookup(row, field)?.as_f64())
            .map(|number| Value::from(number / unit))
            .collect();
        drawn.reverse();
        let mut carrier = Line::new("", "", None).with_graph(graph_numbers(&Value::Array(drawn)));
        carrier.graph_label = heading;
        return Ok((vec![carrier], numbers));
    }
    let mut lines = Vec::new();
    'rows: for row in rows {
        for shape in &read.lines {
            if lines.len() >= MAX_LINES_MADE {
                break 'rows;
            }
            match line(integration, shape, row, now) {
                Some(line) => lines.push(line.headed(heading.clone())),
                None if single && shape.needed => return Err(Problem::Unreadable),
                None => {}
            }
        }
    }
    if read.sort_by_moment {
        lines.sort_by_key(|line| line.at);
    }
    if read.newest_first {
        lines.sort_by_key(|line| std::cmp::Reverse(line.at));
    }
    if let Some(limit) = read.limit {
        lines.truncate(limit);
    }
    Ok((lines, numbers))
}

/// A list's numbers, whole, for a line's graph. What isn't a number (a
/// missing hour) is left out.
fn graph_numbers(list: &Value) -> Vec<i64> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .filter(|number| number.abs() < 1e12)
        // Bounded above, so the cast can't wrap.
        .map(|number| {
            #[allow(clippy::cast_possible_truncation)]
            let whole = number.round() as i64;
            whole
        })
        .collect()
}

fn line(integration: &Integration, shape: &LineShape, row: &Value, now: i64) -> Option<Line> {
    let plain = Context {
        row,
        soonest: None,
        words: Some(&integration.words),
    };
    for required in &shape.require {
        template::fill(required, &plain)?;
    }
    let (at, soonest) = match &shape.moment {
        None => (None, None),
        Some(Moment::Field(field)) => {
            (Some(template::moment(template::lookup(row, field)?)?), None)
        }
        Some(Moment::Soonest {
            soonest,
            not_before,
        }) => {
            let (at, words) = soonest
                .iter()
                .filter_map(|(field, words)| {
                    let at = template::moment(template::lookup(row, field)?)?;
                    Some((at, words))
                })
                .filter(|(at, _)| *at > now.saturating_add(*not_before))
                .min_by_key(|(at, _)| *at)?;
            (Some(at), integration.words.get(words).map(String::as_str))
        }
    };
    let context = Context {
        row,
        soonest,
        words: Some(&integration.words),
    };
    let words = |key: &String| {
        integration
            .words
            .get(key)
            .and_then(|template| template::fill(template, &context))
    };
    let main = shape.main.iter().find_map(words)?;
    // Without the admins-only words (#396); the checks make sure a word
    // for everyone follows one that is only for admins. A line with no such
    // word that fills in makes no line, rather than one without its main.
    let shared_main = shape
        .main
        .iter()
        .filter(|key| !shape.admins_only.contains(key))
        .find_map(words)?;
    let detail: Vec<(bool, String)> = shape
        .detail
        .iter()
        .filter_map(|key| Some((shape.admins_only.contains(key), words(key)?)))
        .filter(|(_, text)| !text.is_empty())
        .collect();
    let all_detail = detail
        .iter()
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    let shared_detail = detail
        .iter()
        .filter(|(admins, _)| !admins)
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    let look = match shape.look {
        LookName::Plain => crate::widgets::Look::Plain,
        LookName::Number => crate::widgets::Look::Number,
        LookName::Day => crate::widgets::Look::Day,
        LookName::Past => crate::widgets::Look::Past,
        LookName::Bar => {
            let bar = shape.bar.as_ref()?;
            let number = |template: &str| template::fill(template, &context)?.parse::<u64>().ok();
            let value = number(&bar.value)?;
            let max = number(&bar.max)?.max(1);
            crate::widgets::Look::Bar {
                value: value.min(max),
                max,
            }
        }
    };
    // A cell whose value doesn't fill in is empty, not a missing line.
    let cells = shape
        .cells
        .iter()
        .map(|cell| crate::widgets::Cell {
            label: words(&cell.label).unwrap_or_default(),
            text: words(&cell.value).unwrap_or_default(),
        })
        .collect();
    let admins_cells: Vec<usize> = shape
        .cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| shape.admins_only.contains(&cell.value))
        .map(|(at, _)| at)
        .collect();
    Some(
        Line::new(&main, &all_detail, at)
            .shared_as(Some(&shared_main), &shared_detail, admins_cells)
            .looking(look)
            .with_cells(cells)
            .as_total(shape.total)
            .with_picture(
                shape
                    .picture
                    .as_deref()
                    .and_then(|template| template::fill(template, &context)),
            )
            .with_link(
                shape
                    .link
                    .as_deref()
                    .and_then(|template| template::fill(template, &context)),
            )
            .with_code(
                shape
                    .code
                    .as_deref()
                    .and_then(|template| template::fill(template, &context)),
            )
            .with_graph(
                shape
                    .graph
                    .as_deref()
                    .and_then(|path| template::lookup(row, path))
                    .map(graph_numbers)
                    .unwrap_or_default(),
            )
            .graph_shown_as(
                shape
                    .graph_name
                    .as_ref()
                    .and_then(|key| integration.words.get(key))
                    .map(String::as_str),
                shape.graph_least_top,
            )
            .named_from(
                shape
                    .from
                    .as_deref()
                    .and_then(|template| template::fill(template, &context)),
            ),
    )
}

/// The integrations inside Bottleship (built-in features, step 30; more in
/// step 31).
pub const BUILT_IN: [(&str, &str); 84] = [
    ("jellyfin", include_str!("../../integrations/jellyfin.json")),
    ("pihole", include_str!("../../integrations/pihole.json")),
    ("sonarr", include_str!("../../integrations/sonarr.json")),
    ("radarr", include_str!("../../integrations/radarr.json")),
    // Step 31's starter set, each read from the real app on dev-box.
    ("plex", include_str!("../../integrations/plex.json")),
    ("lidarr", include_str!("../../integrations/lidarr.json")),
    ("prowlarr", include_str!("../../integrations/prowlarr.json")),
    (
        "qbittorrent",
        include_str!("../../integrations/qbittorrent.json"),
    ),
    ("seerr", include_str!("../../integrations/seerr.json")),
    // Step 44: the network map's first source.
    ("openwrt", include_str!("../../integrations/openwrt.json")),
    ("omada", include_str!("../../integrations/omada.json")),
    ("unifi", include_str!("../../integrations/unifi.json")),
    // Step 52 (f151): UniFi OS consoles take an API key (Integrations
    // page) and keep the Network app under /proxy/network.
    ("unifi-os", include_str!("../../integrations/unifi-os.json")),
    ("whisparr", include_str!("../../integrations/whisparr.json")),
    (
        "whisparr3",
        include_str!("../../integrations/whisparr3.json"),
    ),
    ("sportarr", include_str!("../../integrations/sportarr.json")),
    (
        "bookshelf",
        include_str!("../../integrations/bookshelf.json"),
    ),
    ("kapowarr", include_str!("../../integrations/kapowarr.json")),
    (
        "listenarr",
        include_str!("../../integrations/listenarr.json"),
    ),
    ("komga", include_str!("../../integrations/komga.json")),
    ("stash", include_str!("../../integrations/stash.json")),
    (
        "audiobookshelf",
        include_str!("../../integrations/audiobookshelf.json"),
    ),
    // Visitor numbers from GilbN's GeoMetrikks (2026-11-30).
    (
        "geometrikks",
        include_str!("../../integrations/geometrikks.json"),
    ),
    (
        "vaultwarden",
        include_str!("../../integrations/vaultwarden.json"),
    ),
    ("nzbget", include_str!("../../integrations/nzbget.json")),
    ("immich", include_str!("../../integrations/immich.json")),
    (
        "nextcloud",
        include_str!("../../integrations/nextcloud.json"),
    ),
    (
        "nextcloud-info",
        include_str!("../../integrations/nextcloud-info.json"),
    ),
    // #202: a calendar's own address (`/remote.php/dav/calendars/<user>/<calendar>/`);
    // Nextcloud expands repeating events itself (`expand=1`).
    (
        "nextcloud-calendar",
        include_str!("../../integrations/nextcloud-calendar.json"),
    ),
    ("mastodon", include_str!("../../integrations/mastodon.json")),
    (
        "mastodon-admin",
        include_str!("../../integrations/mastodon-admin.json"),
    ),
    ("peertube", include_str!("../../integrations/peertube.json")),
    (
        "invoiceninja",
        include_str!("../../integrations/invoiceninja.json"),
    ),
    ("synapse", include_str!("../../integrations/synapse.json")),
    // #265: checked against a real Tuwunel 2.0.0.
    ("tuwunel", include_str!("../../integrations/tuwunel.json")),
    // Step 45e: tiles that aren't apps. A news feed reads its connection's
    // address itself; the weather asks Open-Meteo for a rounded place.
    ("rss", include_str!("../../integrations/rss.json")),
    ("weather", include_str!("../../integrations/weather.json")),
    // s65 (#116): Open-Meteo's air quality, for a rounded place like the weather.
    (
        "airquality",
        include_str!("../../integrations/airquality.json"),
    ),
    // Step 45h (f146), each read from the real app on dev-box.
    ("grimoire", include_str!("../../integrations/grimoire.json")),
    ("logchef", include_str!("../../integrations/logchef.json")),
    // Step 45 (f132): mailboxes over JMAP. The default key can only make
    // mailboxes; the second kind also locks them (a stronger key).
    ("stalwart", include_str!("../../integrations/stalwart.json")),
    (
        "stalwart-lock",
        include_str!("../../integrations/stalwart-lock.json"),
    ),
    // Step 45i (f155), each read from the real app on dev-box.
    ("warpgate", include_str!("../../integrations/warpgate.json")),
    ("proxmox", include_str!("../../integrations/proxmox.json")),
    (
        "homeassistant",
        include_str!("../../integrations/homeassistant.json"),
    ),
    ("forgejo", include_str!("../../integrations/forgejo.json")),
    ("matomo", include_str!("../../integrations/matomo.json")),
    ("ollama", include_str!("../../integrations/ollama.json")),
    (
        "octoprint",
        include_str!("../../integrations/octoprint.json"),
    ),
    (
        "worldmonitor",
        include_str!("../../integrations/worldmonitor.json"),
    ),
    ("glances", include_str!("../../integrations/glances.json")),
    ("netdata", include_str!("../../integrations/netdata.json")),
    // 0.0.6: a home server's own summary, with a read-only token (#589).
    ("frigate", include_str!("../../integrations/frigate.json")),
    ("recasaos", include_str!("../../integrations/recasaos.json")),
    // Step 64: more of what Homarr reads, so its boards import.
    (
        "speedtest-tracker",
        include_str!("../../integrations/speedtest-tracker.json"),
    ),
    (
        "paperless-ngx",
        include_str!("../../integrations/paperless-ngx.json"),
    ),
    ("traefik", include_str!("../../integrations/traefik.json")),
    ("wud", include_str!("../../integrations/wud.json")),
    ("peanut", include_str!("../../integrations/peanut.json")),
    ("llamacpp", include_str!("../../integrations/llamacpp.json")),
    ("opnsense", include_str!("../../integrations/opnsense.json")),
    ("mikrotik", include_str!("../../integrations/mikrotik.json")),
    ("pfsense", include_str!("../../integrations/pfsense.json")),
    ("tdarr", include_str!("../../integrations/tdarr.json")),
    ("patchmon", include_str!("../../integrations/patchmon.json")),
    (
        "thingport",
        include_str!("../../integrations/thingport.json"),
    ),
    ("umami", include_str!("../../integrations/umami.json")),
    // 0.0.6: a news reader, read through its Google Reader-compatible API.
    ("freshrss", include_str!("../../integrations/freshrss.json")),
    ("wazuh", include_str!("../../integrations/wazuh.json")),
    (
        "minecraft",
        include_str!("../../integrations/minecraft.json"),
    ),
    ("stock", include_str!("../../integrations/stock.json")),
    (
        "archiveteam-warrior",
        include_str!("../../integrations/archiveteam-warrior.json"),
    ),
    (
        "timetable",
        include_str!("../../integrations/timetable.json"),
    ),
    ("releases", include_str!("../../integrations/releases.json")),
    ("gluetun", include_str!("../../integrations/gluetun.json")),
    ("coolify", include_str!("../../integrations/coolify.json")),
    // 0.0.5: a Docker manager, read through its metrics page (no key).
    ("dockhand", include_str!("../../integrations/dockhand.json")),
    // 0.0.5: a YouTube downloader, read with its read-only status key.
    ("youtarr", include_str!("../../integrations/youtarr.json")),
    ("sabnzbd", include_str!("../../integrations/sabnzbd.json")),
    // 0.0.6: what the Graphs page asks (see `queries`).
    (
        "prometheus",
        include_str!("../../integrations/prometheus.json"),
    ),
    ("grafana", include_str!("../../integrations/grafana.json")),
    // Recognise-only: what they keep about people, for the privacy notice.
    ("tautulli", include_str!("../../integrations/tautulli.json")),
    (
        "jellystat",
        include_str!("../../integrations/jellystat.json"),
    ),
    ("emby", include_str!("../../integrations/emby.json")),
];

/// Whether new tiles for this app start admins-only. Built-in files only:
/// what a plugin's file says can't make a tile narrower or wider here.
pub fn private_by_default(key: &str) -> bool {
    // An admin-made API can return anything, so its items start admins-only.
    key.starts_with("custom-") || built_in(key).is_some_and(|integration| integration.private)
}

/// A built-in integration by key.
pub fn built_in(key: &str) -> Option<Integration> {
    BUILT_IN
        .iter()
        .find(|(name, _)| *name == key)
        .and_then(|(_, text)| read_any(text.as_bytes()).ok())
}

#[cfg(test)]
mod tests;
