//! The boxes a form shows for signing in to an app: as many as the app takes,
//! called what the app calls them (`ask` in its file, `docs/SIGN-IN.md`).
//! Settings, Apps and the add-a-tile form use the same ones. The page's script
//! switches them when another app is picked (`static/shell.js`); without it a
//! button reloads the form for the app picked.

use std::collections::BTreeMap;

use maud::{Markup, html};
use serde::Serialize;

use crate::imports::words::SPACE;
use crate::integrations::{Integration, Login, SignIn};
use crate::web::form::FormAnswers;
use crate::web::pages::common::answer;
use crate::web::text::Text;
use crate::web::ui::{SAVED_SECRET_SHOWN, Ui, field_problem};

/// One box.
#[derive(Debug, Clone, Serialize)]
pub struct OneBox {
    label: String,
    hint: String,
    /// Not a secret: typed where it can be read.
    plain: bool,
}

/// Two boxes, saved as one key.
#[derive(Debug, Clone, Serialize)]
pub struct TwoBoxes {
    first: String,
    second: String,
    hint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Which {
    One,
    Two,
}

/// What one app's form shows.
#[derive(Debug, Clone, Default, Serialize)]
pub struct AppBoxes {
    one: Option<OneBox>,
    two: Option<TwoBoxes>,
    /// The one of them that stays folded away until asked for.
    more: Option<Which>,
    /// The words that unfold it.
    words: String,
}

/// Every app's boxes, by its kind.
pub type BoxesByKind = BTreeMap<String, AppBoxes>;

/// What `app`'s form shows.
pub(super) fn boxes_of(ui: &Ui, app: &Integration) -> AppBoxes {
    let pair = |first: &str, second: &str, hint: &str| TwoBoxes {
        first: first.to_string(),
        second: second.to_string(),
        hint: hint.to_string(),
    };
    let Some(ask) = &app.ask else {
        // A name-and-password custom app made before files said what to ask.
        if app.key.starts_with("custom-") && matches!(app.sign_in, SignIn::Basic) {
            let first = ui.t(Text::ConnectionUserName);
            let second = ui.t(Text::ConnectionPassword);
            return AppBoxes {
                two: Some(pair(&first, &second, "")),
                ..AppBoxes::default()
            };
        }
        // A plugin that says nothing: the one box, as before.
        let own = app.find.as_ref().map(|find| find.key_hint.as_str());
        return AppBoxes {
            one: Some(OneBox {
                label: ui.t(Text::ConnectionSecretLabel).into_owned(),
                hint: own
                    .filter(|hint| !hint.is_empty())
                    .map_or_else(|| ui.t(Text::ConnectionSecretHint).into_owned(), Into::into),
                plain: false,
            }),
            ..AppBoxes::default()
        };
    };
    let mut shown = AppBoxes::default();
    match ask.boxes.as_slice() {
        [] => return shown,
        [label] => {
            shown.one = Some(OneBox {
                label: label.clone(),
                hint: ask.hint.clone(),
                plain: ask.plain,
            });
        }
        [first, second, ..] => shown.two = Some(pair(first, second, &ask.hint)),
    }
    if ask.optional {
        shown.more = Some(if shown.one.is_some() {
            Which::One
        } else {
            Which::Two
        });
        shown.words = ui.t(Text::SignInAsks).into_owned();
    } else if let Some(other) = &ask.other
        && let [first, second] = other.boxes.as_slice()
    {
        shown.two = Some(pair(first, second, &other.hint));
        shown.more = Some(Which::Two);
        shown.words = ui.t(Text::SignInWithPassword).into_owned();
    }
    shown
}

impl AppBoxes {
    /// The form name of the box a problem points to.
    pub(super) fn first_box(&self) -> &'static str {
        if self.one.is_some() {
            "secret"
        } else {
            "secret_name"
        }
    }
}

/// The app's name for what it still needs, for a sentence: "API key",
/// "service token", "client ID and client secret".
pub(super) fn login_words(ui: &Ui, login: &Login) -> String {
    // "Service token" reads "service token" in a sentence; "API key" stays.
    let lower = |label: &str| {
        let mut letters = label.chars();
        match (letters.next(), letters.clone().next()) {
            (Some(first), Some(second)) if second.is_lowercase() => {
                first.to_lowercase().chain(letters).collect()
            }
            _ => label.to_string(),
        }
    };
    match login {
        Login::Key => ui.t(Text::LoginKey).into_owned(),
        Login::NameAndPassword => ui.t(Text::LoginNameAndPassword).into_owned(),
        Login::One(label) => lower(label),
        Login::Two(first, second) => ui
            .t(Text::LoginTwo)
            .replacen("{second}", &lower(second), 1)
            .replacen("{first}", &lower(first), 1),
    }
}

/// The key as typed. Two boxes are joined the way the app is sent them
/// (`name:password`, or with the app's own mark); with both empty it is the
/// one box.
pub(super) fn typed_secret(answers: &FormAnswers, kind: &str) -> Result<String, Text> {
    let app = crate::integrations::built_in(kind);
    let ask = app.as_ref().and_then(|app| app.ask.as_ref());
    let one = answer(answers, "secret");
    let first = answer(answers, "secret_name").trim();
    let second = answer(answers, "secret_password");
    let either = ask.is_some_and(|ask| ask.other.is_some());
    match (first.is_empty(), second.is_empty()) {
        // No key or token holds a colon: it is how the two ways are told apart.
        (true, true) if either && one.contains(':') => Err(Text::SignInKeyColon),
        (true, true) => Ok(one.to_string()),
        (false, false) if !one.is_empty() => Err(Text::SignInOneWay),
        (false, false) => {
            let join = ask.and_then(|ask| ask.join.as_deref()).unwrap_or(":");
            if first.contains(join) {
                return Err(if join == "=" {
                    Text::SignInFirstBoxEquals
                } else {
                    Text::SignInFirstBoxColon
                });
            }
            Ok([first, join, second].concat())
        }
        _ => Err(Text::ConnectionBothNeeded),
    }
}

/// Where the boxes stand and what they show.
pub(super) struct SignInBoxes<'a> {
    pub boxes: &'a BoxesByKind,
    /// The app picked now.
    pub chosen: &'a str,
    /// The `id` of the list an app is picked from, where it can be changed.
    pub from: Option<&'a str>,
    /// What the boxes' `id`s start with.
    pub prefix: &'a str,
    /// A key is saved already.
    pub saved: bool,
    pub problem: Option<Text>,
}

/// Every app's boxes, once on a page, for the script to take them from.
pub(super) fn sign_in_data(boxes: &BoxesByKind) -> Markup {
    html! {
        div hidden data-signin-apps=(serde_json::json!(boxes)) {}
    }
}

/// The boxes for the app picked, ready for the script to change.
pub(super) fn sign_in_boxes(ui: &Ui, form: &SignInBoxes<'_>) -> Markup {
    let none = AppBoxes::default();
    let shown = form.boxes.get(form.chosen).unwrap_or(&none);
    let id = |part: &str| [form.prefix, part].concat();
    let keep = form.saved.then(|| ui.t(Text::SignInKeep));
    let placeholder = form.saved.then_some(SAVED_SECRET_SHOWN);
    // A box not asked for is hidden, and sends nothing.
    let one_off = shown.one.is_none();
    let two_off = shown.two.is_none();
    let one_problem = form.problem.filter(|_| !one_off);
    let two_problem = form.problem.filter(|_| one_off && !two_off);
    let described = |hint: &str, problem: bool, name: &str| {
        let (hint_id, problem_id) = (
            id(&[name, "-hint"].concat()),
            id(&[name, "-problem"].concat()),
        );
        [
            (!hint.is_empty()).then_some(hint_id),
            problem.then_some(problem_id),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(SPACE)
    };
    // The hint, and what an empty box does where a key is saved.
    let hint = |own: &str| match &keep {
        Some(keep) if own.is_empty() => keep.to_string(),
        Some(keep) => [own, keep.as_ref()].join(SPACE),
        None => own.to_string(),
    };
    let one = || {
        let spec = shown.one.as_ref();
        let words = spec.map(|spec| hint(&spec.hint)).unwrap_or_default();
        let described_by = described(&words, one_problem.is_some(), "secret");
        html! {
            div.field.field-has-problem[one_problem.is_some()] data-signin-one hidden[one_off] {
                label.label for=(id("secret")) { (spec.map(|spec| spec.label.as_str()).unwrap_or_default()) }
                p.hint id=(id("secret-hint")) hidden[words.is_empty()] { (words) }
                @if let Some(problem) = one_problem {
                    (field_problem(ui, Some(&id("secret-problem")), problem))
                }
                input.text-input type=(if spec.is_some_and(|spec| spec.plain) { "text" } else { "password" })
                    id=(id("secret")) name="secret" value="" placeholder=[placeholder]
                    autocomplete="off" autocapitalize="off" spellcheck="false" disabled[one_off]
                    aria-describedby=[(!described_by.is_empty()).then_some(described_by)]
                    aria-invalid=[one_problem.as_ref().map(|_| "true")];
            }
        }
    };
    let two = || {
        let spec = shown.two.as_ref();
        let words = spec.map(|spec| hint(&spec.hint)).unwrap_or_default();
        let described_by = described(&words, two_problem.is_some(), "secret_name");
        html! {
            div data-signin-two hidden[two_off] {
                div.field.field-has-problem[two_problem.is_some()] {
                    label.label for=(id("secret_name")) { (spec.map(|spec| spec.first.as_str()).unwrap_or_default()) }
                    p.hint id=(id("secret_name-hint")) hidden[words.is_empty()] { (words) }
                    @if let Some(problem) = two_problem {
                        (field_problem(ui, Some(&id("secret_name-problem")), problem))
                    }
                    input.text-input type="text" id=(id("secret_name")) name="secret_name" value=""
                        placeholder=[placeholder] autocomplete="off" autocapitalize="off"
                        spellcheck="false" disabled[two_off]
                        aria-describedby=[(!described_by.is_empty()).then_some(described_by)]
                        aria-invalid=[two_problem.as_ref().map(|_| "true")];
                }
                div.field {
                    label.label for=(id("secret_password")) { (spec.map(|spec| spec.second.as_str()).unwrap_or_default()) }
                    // `new-password`: a browser doesn't put the admin's own
                    // saved password in here.
                    input.text-input type="password" id=(id("secret_password")) name="secret_password"
                        value="" placeholder=[placeholder] autocomplete="new-password"
                        autocapitalize="off" spellcheck="false" disabled[two_off];
                }
            }
        }
    };
    // Unfolded where there is something to see in it.
    let open =
        form.problem.is_some() || (form.saved && shown.words.as_str() == ui.t(Text::SignInAsks));
    let keep_words = keep.as_deref();
    html! {
        div data-signin-from=[form.from] data-signin-keep=[keep_words] {
            div data-signin-main {
                @if shown.more != Some(Which::One) { (one()) }
                @if shown.more != Some(Which::Two) { (two()) }
            }
            details.signin-more hidden[shown.more.is_none()] open[open && shown.more.is_some()] {
                summary { (shown.words) }
                @if shown.more == Some(Which::One) { (one()) }
                @if shown.more == Some(Which::Two) { (two()) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_boxes_are_joined_and_half_of_them_is_refused() {
        let typed = |kind: &str, form: &str| typed_secret(&FormAnswers::parse(form), kind).ok();
        let pair = "secret_name=+sam+&secret_password=a%3ab%21c";
        assert_eq!(typed("nzbget", pair).as_deref(), Some("sam:a:b!c"));
        // The app's own mark between the two.
        assert_eq!(
            typed("proxmox", "secret_name=a%21b&secret_password=c").as_deref(),
            Some("a!b=c")
        );
        // Both empty: the one box, which keeps the saved key when empty too.
        assert_eq!(typed("sonarr", "secret=abc123").as_deref(), Some("abc123"));
        assert_eq!(
            typed("nzbget", "secret_name=&secret_password=").as_deref(),
            Some("")
        );
        assert!(typed("nzbget", "secret_name=sam").is_none());
        assert!(typed("nzbget", "secret_password=hunter2&secret=abc").is_none());
        assert!(typed("nzbget", "secret_name=a%3ab&secret_password=c").is_none());
        // Where either way works, one of them, and no colon in a key.
        assert_eq!(
            typed("qbittorrent", "secret=qbt_abc").as_deref(),
            Some("qbt_abc")
        );
        assert!(typed("qbittorrent", "secret=a%3ab").is_none());
        assert!(typed("qbittorrent", "secret=k&secret_name=a&secret_password=b").is_none());
    }
}
