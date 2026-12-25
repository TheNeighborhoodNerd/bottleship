//! What the pages say about Traefik, and what words about Caddy become while
//! Traefik is Bottleship's proxy.

use std::borrow::Cow;

use super::api::{ApiError, Believes, First, Rival, Whose};
use super::apply::{FILE, Outcome};
use super::settings;
use crate::web::text::Text;

pub const BEHIND: &str =
    "Traefik doesn't have the last change yet, so an address you added or changed may not work.";
pub const BEHIND_LINK: &str = "See why";

pub const LEAD: &str = "The proxy takes your visitors in and sends each address to the right app. Bottleship asks for the sign-in.";
pub const WHICH: &str = "Your proxy";
pub const CADDY: &str = "Caddy";
pub const CADDY_HINT: &str = "Bottleship looks after it. Pick this if you have none yet.";
pub const TRAEFIK: &str = "Traefik";
pub const TRAEFIK_HINT: &str = "Keep the Traefik 3 you already have. Bottleship adds one settings file of its own and leaves yours alone.";
pub const SPACE: &str = " ";
pub const COMMA: &str = ", ";
pub const COLON: &str = ": ";
pub const STOP_SPACE: &str = ". ";
pub const PICK: &str = "Show";
/// Above the settings to copy.
pub const OWN_FILE: &str =
    "You don't have to copy these for Traefik 3: Bottleship can write and check them itself.";
pub const OWN_FILE_LINK: &str = "Connect Traefik";

pub const CONNECT: &str = "Connect Traefik";
pub const CONNECT_LEAD: &str = "Bottleship asks Traefik what it runs, so it can check every change. Traefik needs its API on, and Bottleship its settings folder.";
pub const ONE_COMMAND: &str = "On the server, run these two lines. They find your Traefik's container, show every change first, ask before they make them, and can undo them. If Traefik lacks a start setting, they say so, and restart it once if you agree.";
pub const HOW: &str = "How to set up both";
pub const HOW_FOLDER: &str = "Traefik reads settings files from one folder (its file provider). Give Bottleship's container the same folder, its place there, and the name and port Traefik reaches Bottleship at. Both must be on one container network:";
pub const HOW_FOLDER_TEXT: &str = "Traefik's start settings:\n  --providers.file.directory=/etc/traefik/dynamic\n  --providers.file.watch=true\n\nBottleship's container:\n  volume:\n    /your/traefik/dynamic:/etc/traefik/dynamic\n  environment:\n    BOTTLESHIP_TRAEFIK_DIR=/etc/traefik/dynamic\n    BOTTLESHIP_CADDY_UPSTREAM=bottleship:8585";
pub const HOW_API: &str = "The API is the part Traefik's dashboard uses. The shortest way, for a port only your own network reaches:";
pub const HOW_API_TEXT: &str = "Traefik's start settings:\n  --api.insecure=true";
pub const HOW_LOGIN: &str = "Better, with a password. Leave api.insecure out and put this in a file of your own in that folder, such as api.yml. The command htpasswd -nB admin makes the line for users.";
pub const HOW_LOGIN_TEXT: &str = "Traefik's start settings:\n  --api=true\n\napi.yml:\n  http:\n    routers:\n      my-api:\n        rule: \"Host(`traefik.example.com`)\"\n        entryPoints: [\"websecure\"]\n        service: \"api@internal\"\n        middlewares: [\"my-api-login\"]\n        tls: {}\n    middlewares:\n      my-api-login:\n        basicAuth:\n          users: [\"admin:...\"]";
pub const HOW_RESTART: &str = "Start settings count after Traefik restarts, and a new folder after Bottleship's container is made again.";
pub const NO_FOLDER: &str = "Bottleship doesn't have Traefik's settings folder yet: BOTTLESHIP_TRAEFIK_DIR isn't set. The command above does it, and \"How to set up both\" has the lines.";
pub const ADDRESS: &str = "Address of Traefik's API";
pub const ADDRESS_HINT: &str = "As Bottleship reaches it, such as http://traefik:8080.";
pub const LOGIN: &str = "It asks for a name and password";
pub const NAME: &str = "Name";
pub const PASSWORD: &str = "Password";
pub const PASSWORD_HINT: &str = "Locked away and never shown again.";
pub const PASSWORD_KEPT: &str = "Locked away. Leave it empty to keep it.";
pub const LOOK: &str = "Look at my Traefik";
pub const CONNECTION: &str = "How Bottleship reaches Traefik";

pub const READY: &str = "Ready";
pub const RUNNING: &str = "Running";
pub const NOT_SAFE: &str = "Not safe yet";
pub const NOT_READY: &str = "Not ready yet";
pub const PUT_BACK: &str = "Put back";
pub const OPEN: &str = "An app may be open";
pub const NOT_SENT: &str = "Not sent";
pub const NOT_SAFE_NOW: &str = "Not safe";
pub const SILENT: &str = "No answer";
pub const BUSY: &str = "Sending";
pub const CHANGED: &str = "Not up to date";

pub const NOTHING_YET: &str = "Nothing is changed yet. Bottleship will write one file,";
pub const FOR_THESE: &str = "for these addresses:";
pub const ITSELF: &str = "Bottleship";
pub const A_SITE: &str = "a website of Bottleship's";
pub const CERTIFICATES: &str = "Certificates";
pub const CERTIFICATES_HINT: &str =
    "Traefik gets them, the way you set it up. These are the ones it uses now.";
pub const CERTIFICATES_OWN: &str = "Traefik's default certificate";
pub const NO_PASSWORD: &str = "Traefik's API answers without a password.";
pub const ADD_PASSWORD: &str = "Add the password";
pub const GO_WITHOUT: &str =
    "You can go on without one if only your own network reaches that address.";
pub const USE: &str = "Use Traefik";

pub const WATCHES: &str = "Bottleship looks every minute whether each app is still behind the sign-in, and alerts you if one is not.";
pub const HOME_ONLY: &str = "Visitors can come in once you go online. The tests start then too.";
pub const TEST: &str = "Test it now";
pub const STOP: &str = "Stop using Traefik";
pub const LOOK_AGAIN: &str = "Look again";
pub const TRY_AGAIN: &str = "Try again";

pub const NOTHING_CHANGED: &str = "Nothing was changed. Fix this in Traefik first:";
pub const FIX_THIS: &str = "Fix this in Traefik:";
pub const BELIEVES: &str = "Traefik believes any visitor about their address.";
pub const BELIEVES_DO: &str = "Remove this line and restart Traefik:";
const CHANGES_DO: &str =
    "Take it off that entry point, put it on your own routers instead, and restart Traefik:";
pub const REMOVE_ROUTER: &str = "Remove its label or settings.";
pub const PASTED: &str = "Traefik has the settings you copied from Bottleship earlier.";
pub const PASTED_DO: &str =
    "Take them out of your file, because Bottleship writes its own now. They are:";
pub const ALERTED: &str = "You also got an alert.";
pub const WRONG: &str = "What was wrong:";
pub const BACK: &str =
    "Traefik didn't take the new settings within 15 seconds, so the old ones are back and running.";
pub const BACK_UNSURE: &str = "Traefik didn't take the new settings within 15 seconds. The old file is back, but Traefik hasn't shown yet that it runs it.";
pub const BACK_NONE: &str =
    "Traefik didn't take Bottleship's settings within 15 seconds, so they were taken out again.";
pub const UNDER_WAY: &str =
    "Traefik is getting the last change now. This takes up to half a minute.";
/// While Traefik doesn't answer, whether it runs at all isn't known.
pub const OLD_KEPT: &str = "Traefik still has the settings from before, and uses them whenever it runs. What you changed since then isn't in it yet.";
pub const OLD_RUNS: &str =
    "The addresses from before keep working. What you changed since then doesn't yet.";
pub const NOT_RUNNING: &str = "Traefik isn't running Bottleship's current settings. Someone changed them, or Traefik can't read them.";

pub const DOMAIN: &str = "Bottleship's web address";
pub const ONLINE: &str = "Go online";
pub const BEFORE_ONLINE: &str = "Bottleship can't go online yet: Traefik doesn't have its settings as they are now, so nobody could reach it. The Traefik card on this page says why.";
pub const NEW_KEY_SENT: &str = "Traefik has the new key. The old one stops working in 2 minutes.";
pub const NOW_USED: &str = "Traefik took Bottleship's settings.";
pub const TESTED: &str = "Bottleship looked again just now.";
pub const STOPPED: &str = "Bottleship's file is out of Traefik.";
pub const STOPPED_UNSURE: &str = "Bottleship's file is out of the folder, but Traefik didn't answer, so Bottleship can't see whether it noticed.";
pub const STOPPED_HOME: &str = "Bottleship answers only at home again, at its own address.";
pub const TO_PROXY: &str = "Back to the Proxy page";

pub const STOP_TITLE: &str = "Stop using Traefik?";
pub const STOP_LEAD: &str =
    "Bottleship takes its file out of Traefik. Your own Traefik settings stay.";
pub const STOP_OPEN: &str = "These become open to anyone, without signing in:";
pub const STOP_SHUT: &str = "These stop answering until something else serves them:";
pub const STOP_SHUT_ALL: &str =
    "Nothing becomes open. These stop answering until something else serves them:";
pub const STOP_ITSELF: &str = "Bottleship itself. At home it still answers at its own address.";
pub const STOP_ONLINE: &str = "Bottleship is online through Traefik, so stopping also takes it off the internet. Open it at home, at its own address, afterwards.";
pub const STOP_BLIND: &str = "Traefik doesn't answer, so Bottleship can't see which of your own routers would take over. Any app below could become open to anyone.";
pub const STOP_AGREE_ALL: &str = "I know that these may become open to anyone";
pub const STOP_NEEDS_TICK: &str = "Tick the box to say that these may be open to anyone.";
pub const YOUR_PASSWORD: &str = "Your password";
pub const KEEP: &str = "Keep using it";

pub const CLOUDFLARE: &str = "These steps are for Caddy, and your proxy is Traefik. Point your tunnel at Traefik yourself, and list the tunnel's address in Traefik's forwardedHeaders.trustedIPs.";

pub fn title(version: &str) -> String {
    [TRAEFIK, " ", version].concat().trim_end().to_string()
}

pub fn app_behind(name: &str) -> String {
    format!("{name}, behind the sign-in")
}

pub fn no_password(address: &str) -> String {
    format!(
        "Anyone who can reach {address} can read the key Traefik shows Bottleship, and with it could pretend to be at home. Put a password on the API in Traefik, then give it to Bottleship."
    )
}

pub fn answered(count: usize) -> String {
    match count {
        1 => "Traefik took Bottleship's settings, and its address answered as it should.".into(),
        _ => format!(
            "Traefik took Bottleship's settings, and all {count} addresses answered as they should."
        ),
    }
}

/// `app`: what the name is to people.
pub fn has_router(rival: &Rival, app: Option<&str>) -> (String, String) {
    let router = &rival.router;
    if rival.name == "*" {
        return (
            format!("{router} answers for any address"),
            "It could come before Bottleship's sign-in. Give it an address of its own, or remove it."
                .into(),
        );
    }
    let what = app.unwrap_or(&rival.name);
    (
        format!("{} already has a router", rival.name),
        format!("{router}. People could reach {what} through it without signing in."),
    )
}

pub fn believes(believes: &Believes) -> (String, &'static str) {
    match &believes.by {
        None => (BELIEVES.into(), BELIEVES_DO),
        Some(name) => (
            format!("{name} changes what Bottleship is told about each visit there."),
            CHANGES_DO,
        ),
    }
}

/// `first`: a middleware on an entry point.
pub fn runs_first(first: &First) -> String {
    let First { entry, name, asks } = first;
    if *asks {
        format!(
            "{name}, on the entry point {entry}, decides who may come in before Bottleship does. Whoever it turns away never sees Bottleship's sign-in."
        )
    } else {
        format!(
            "{name}, on the entry point {entry}, runs before Bottleship's sign-in, and Bottleship can't tell what it does. If it changes visitors' addresses, Bottleship believes it."
        )
    }
}

pub fn is_open(rival: &Rival) -> (String, String) {
    let router = &rival.router;
    if rival.name == "*" {
        return (
            "Any app may be open without signing in.".into(),
            format!("The router {router} answers for any address. Remove it from Traefik."),
        );
    }
    let first = format!("{} may be open without signing in.", rival.name);
    // Bottleship's own router, changed by something else.
    let then = if rival.whose == Whose::Ours {
        "Something changed Bottleship's settings in Traefik. Press Try again to put them right."
            .into()
    } else {
        format!("Another router, {router}, serves it too. Remove it from Traefik.")
    };
    (first, then)
}

pub fn takes_over(app: &str, router: &str) -> String {
    format!("({app}): your router {router} takes over")
}
pub fn takes_all(router: &str) -> String {
    format!(": your router {router} answers for any address and may take over")
}
pub fn agree(apps: &[String]) -> String {
    match apps {
        [one] => format!("{one} may be open to anyone"),
        _ => format!("{} may be open to anyone", apps.join(", ")),
    }
}

pub fn api(error: &ApiError) -> String {
    match error {
        ApiError::Unreachable(_) => "Nothing answers at this address. Check it, that Traefik runs, and that Bottleship's container can reach it.".into(),
        ApiError::Password => "It asks for a name and password, or doesn't accept these.".into(),
        ApiError::NoApi(status) => format!("Something answers there ({status}), but not Traefik's API. Turn the API on in Traefik."),
        ApiError::NotTraefik => "Something answers there, but it isn't Traefik.".into(),
        ApiError::Version(version) => format!("This is Traefik {version}. Bottleship works with Traefik 3."),
    }
}

pub const NO_DOMAIN: &str = "Choose Bottleship's web address first, below.";
pub const BAD_ADDRESS: &str = "Type the address as http://traefik:8080.";
pub const NO_ENTRY: &str = "Traefik has no entry point for web visitors.";
pub const BAD_TEXT: &str = "Bottleship couldn't make settings that Traefik can read from your addresses, so it wrote nothing.";

/// A refusal in one line; `None` for those with lists of their own.
pub fn why(outcome: &Outcome) -> Option<String> {
    Some(match outcome {
        Outcome::Taken(_) | Outcome::Believes(_) | Outcome::Rivals(_) => return None,
        Outcome::NoFolder => NO_FOLDER.into(),
        Outcome::NoDomain => NO_DOMAIN.into(),
        Outcome::NoApiAddress => BAD_ADDRESS.into(),
        Outcome::Api(error) => api(error),
        Outcome::NoEntry => NO_ENTRY.into(),
        Outcome::KeyShown(router) => key_shown(router),
        Outcome::UpstreamProtected(app) => protected(app),
        Outcome::BadText => BAD_TEXT.into(),
        Outcome::CouldNotWrite(why) => could_not_write(why),
        Outcome::FileNotOurs => not_ours(),
        Outcome::PutBack { why, .. } => wrong(why).join(SPACE),
        Outcome::StillThere(why) => still_there(why),
    })
}

/// Any refusal, all of it, for the setup command.
pub fn plain(outcome: &Outcome) -> String {
    let lines: Vec<String> = match outcome {
        Outcome::Rivals(rivals) => rivals
            .iter()
            .map(|rival| {
                let (what, then) = has_router(rival, None);
                [&what, STOP_SPACE, &then].concat()
            })
            .collect(),
        Outcome::Believes(all) => all
            .iter()
            .map(|one| {
                let (what, then) = believes(one);
                [&what, SPACE, then, SPACE, &one.setting].concat()
            })
            .collect(),
        Outcome::PutBack { why, .. } => std::iter::once(NOT_AS_WRITTEN.to_string())
            .chain(wrong(why))
            .collect(),
        other => why(other).into_iter().collect(),
    };
    lines.join("\n")
}

const NOT_AS_WRITTEN: &str = "Traefik didn't take Bottleship's settings as they were written:";

/// Before the setup command takes the file out.
pub fn would_open(name: &str, address: &str, routers: &[&Rival]) -> String {
    match routers.first() {
        Some(rival) => format!("{name} ({address}), through your router {}", rival.router),
        None => format!("{name} ({address}), as far as Bottleship can tell"),
    }
}

/// What wasn't as in Bottleship's file, from [`super::api::Running::took`].
pub fn wrong(all: &[String]) -> Vec<String> {
    // Without the mark the file isn't there at all, nor is the rest.
    if all.iter().any(|one| one.starts_with(settings::MARK)) {
        return vec!["Traefik didn't take in the file. Its own log says why.".into()];
    }
    all.iter()
        .map(|one| match one.as_str() {
            settings::KEY => {
                "Bottleship's key arrives changed. Another settings file may use the same name."
                    .into()
            }
            settings::GATE => {
                "The sign-in check arrives changed. Another settings file may use the same name."
                    .into()
            }
            other if other.starts_with("bottleship-") => format!("Router {other}"),
            other => other.into(),
        })
        .collect()
}

pub fn key_shown(router: &str) -> String {
    format!(
        "The router {router} shows Traefik's API to everyone, without a password, and with it Bottleship's key. Put a password on it, or remove it."
    )
}
pub fn protected(app: &str) -> String {
    format!(
        "{app} points at a part of Bottleship or its proxy that nobody may open. Change where it runs."
    )
}
pub fn could_not_write(why: &str) -> String {
    format!("Bottleship couldn't use the settings folder: {why}")
}
pub fn not_ours() -> String {
    format!(
        "There is already a {FILE} in the folder that this Bottleship didn't write, such as the settings you copied from it earlier. Move it away, then look again."
    )
}
pub fn still_there(why: &str) -> String {
    format!(
        "Traefik didn't take the new settings, and Bottleship couldn't put the old file back: {why}. It tries again every minute."
    )
}

/// What `text` is while Traefik is the proxy; `said` is what it is otherwise.
pub fn instead(text: Text, said: Cow<'static, str>) -> Cow<'static, str> {
    use Text::*;
    match text {
        SubdomainStepSendCaddy => {
            "Nothing to do for Traefik: Bottleship tells it by itself. How that went is on".into()
        }
        CaddyDomainSaved => "The web address was saved.".into(),
        CaddyDomainSavedHome => "The web address was saved, but it is a name that only works on your home network. Traefik can't get a certificate for it from the internet, so give Traefik its own, and point only your home DNS, such as Pi-hole, at it. Never forward it from your router.".into(),
        CaddyDomainWhileOnline => "Bottleship's web address can't change while Bottleship is online: everyone would be locked out until Traefik had the new one. Go back to home network first, change it, then go online again.".into(),
        CaddyDomainHint => "The address Bottleship will live at, like example.com. It must point to this server, and reach Traefik. Subdomains keep their own addresses, like blog.example.com.".into(),
        AppSavedNotice => "The app was saved.".into(),
        AppDeletedNotice => "The subdomain was deleted. Bottleship no longer lets anyone through to it.".into(),
        AppsDeletedNotice { count: 1 } => "1 subdomain was deleted. Bottleship no longer lets anyone through to it.".into(),
        AppsDeletedNotice { count } => format!("{count} subdomains were deleted. Bottleship no longer lets anyone through to them.").into(),
        DeleteWhatSend => "Bottleship takes them out of its settings for Traefik by itself.".into(),
        SiteTakeOverNextProtected | DomainTakeOverNextProtected => "That entry's address is shut by Bottleship's sign-in as soon as you go on, until Traefik has the change. Bottleship sends it at once. Both steps are written to the Activity log.".into(),
        AppCaddyByBottleship => "Bottleship writes this app's settings for Traefik.".into(),
        AppCaddyNowhere => "Traefik can't send anyone to this app yet. Fill in 'Where the app runs'.".into(),
        AppCaddyNowhereShort => "Not in Traefik yet".into(),
        AppCaddyColumn => "In Traefik".into(),
        CaddyNeverNeedsBottleship => "Traefik never depends on Bottleship. If Traefik doesn't take Bottleship's file, the old one goes back and Traefik carries on as before. If Bottleship stops, Traefik and the apps that aren't behind Bottleship's sign-in keep working.".into(),
        CaddySendBeforeOnline => "Connect Traefik first.".into(),
        CaddyGoingBackIntro => "To take Bottleship off the internet, go back to home-network mode. Traefik keeps Bottleship's file, so visitors are told Bottleship is not online, and you can go online again at any time.".into(),
        CaddyNotSeenVisitor => "Traefik hasn't passed a visitor to Bottleship since Bottleship started. Open your web address from any device to check.".into(),
        SelfTestIntro => "Once a day, and after you connect Traefik, Bottleship tries the tricks a stranger might: a request through Traefik with a made-up address and key, each app behind the sign-in without signing in, and a look at what Traefik is running. These start on this server, so they show Traefik's side; the check from outside, above, is still the proof that home and outside are told apart.".into(),
        SelfTestThroughCaddyForged => "Traefik passed on what a visitor made up. Press Test it now on the Set up tab; if that doesn't fix it, Traefik's settings for Bottleship were changed by hand.".into(),
        SelfTestThroughCaddyNever => "The test request never reached Bottleship through Traefik. Check that the web address leads to this Traefik.".into(),
        SelfTestAppOpen => "Answers without Bottleship's sign-in. The Set up tab says which router lets people in.".into(),
        SelfTestTraefikChanged => "Traefik isn't running Bottleship's current settings, so they were changed or are out of date. Press Try again on the Set up tab.".into(),
        CaddyKeyIntro => "Traefik sends Bottleship a secret key with every visit, which is how Bottleship knows a visit came through your Traefik. Make a new one if you think someone else has it, for example after a warning about requests around Traefik. Bottleship puts the new key in its file, and the old one keeps working for 2 minutes so nobody is locked out.".into(),
        CaddyNewKeyButton => "Make a new key and send it to Traefik".into(),
        EdgeBrokenHeadersAdvice => "Bottleship's settings in Traefik may have been changed by hand. Press Test it now on the Set up tab.".into(),
        OtherProxiesIntro => "For nginx (and Nginx Proxy Manager), Bottleship can show settings to copy, but its self-tests don't cover them. Use them only if you know your proxy well.".into(),
        // These only name the proxy.
        CaddyOnlineIntro
        | CaddySeenVisitor
        | CaddyWayBackCommand
        | CaddyKeyHeading
        | EdgeNoticeHeading { .. }
        | EdgeSectionHeading
        | EdgeNotThroughCaddy
        | EdgeNotThroughCaddyAdvice
        | EdgeKeyFromOutside
        | EdgeKeyFromOutsideAdvice
        | EdgeBrokenHeaders
        | EdgeProxyBeforeCaddy
        | EdgeProxyBeforeCaddyAdvice
        | EdgeFrontProxyLabel
        | SelfTestThroughCaddyPassed
        | SelfTestCaddySetupLabel
        | SelfTestNoAnswer => said.replace(CADDY, TRAEFIK).into(),
        _ => said,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_traefiks_own_words_change_and_none_names_caddy() {
        for text in [
            Text::AppSavedNotice,
            Text::CaddyKeyIntro,
            Text::CaddyKeyHeading,
            Text::EdgeKeyFromOutside,
            Text::SelfTestNoAnswer,
        ] {
            let said = instead(text, "Caddy said this.".into());
            assert!(!said.contains(CADDY), "{said}");
        }
        assert_eq!(
            instead(Text::AppGateLineIntro, "as it was".into()),
            "as it was"
        );
    }

    #[test]
    fn a_file_that_is_not_there_is_one_reason_not_twenty() {
        let all = [
            [settings::MARK, "abc"].concat(),
            settings::KEY.to_string(),
            "bottleship-app-1".to_string(),
        ];
        assert_eq!(wrong(&all).len(), 1);
        assert_eq!(wrong(&all[1..]).len(), 2);
    }
}
