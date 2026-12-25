//! The plain sentences of the privacy notice (job 8): for each thing
//! Bottleship keeps about people, what, why, for how long, and who sees it.
//! The notice is built from these for whatever is switched on, so nobody
//! writes it by hand and a feature can't keep data without a sentence (the
//! compiler needs one for every [`super::Feature`], and a test needs it to be
//! complete). Change a sentence here when the code changes what it keeps.

use super::{Feature, Share};

/// One thing kept: four short sentences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sheet {
    pub what: &'static str,
    pub why: &'static str,
    pub how_long: &'static str,
    pub who: &'static str,
}

pub fn sheet(feature: Feature) -> Sheet {
    match feature {
        Feature::Account => Sheet {
            what: "Your name, a scrambled form of your password (never the password), the ways you can sign in, and which browsers are signed in.",
            why: "To have an account and keep it safe. This is needed to have an account.",
            how_long: "Until your account is deleted.",
            who: "Admins see your name and rank. Nobody can see your password.",
        },
        Feature::ActivityLog => Sheet {
            what: "Sign-ins, failed sign-ins and the changes admins make, with the address each came from.",
            why: "To spot someone breaking in and to see who changed what. This is needed to have an account.",
            how_long: "For the number of days the admin set on the Settings page.",
            who: "Admins.",
        },
        Feature::AdminPlaces => Sheet {
            what: "The addresses an admin signed in from, and when each was last used.",
            why: "To warn when an admin signs in from somewhere new.",
            how_long: "For 90 days; the newest one stays.",
            who: "The admins.",
        },
        Feature::Visits => Sheet {
            what: "How many times each page is opened and how many different visitors there were, each day, with the site they came from, their kind of browser and their country. No cookie is used and no address, name or browser name is written down. Each day it also keeps one estimate of how many different visitors came, made without keeping any address.",
            why: "So the admins know how the site is used.",
            how_long: "Daily totals for 13 months.",
            who: "Admins.",
        },
        Feature::Machines => Sheet {
            what: "How busy each paired computer is (processor, memory, disks, temperature) and the containers running on it.",
            why: "To show its health and warn when something is wrong.",
            how_long: "Readings for 7 days, then one summary a day for 90 days.",
            who: "Admins, and anyone the admin lets see the Hosts page.",
        },
        Feature::Network => Sheet {
            what: "The devices seen on the home network: their names, addresses and makers, from routers the admin connected.",
            why: "To show what is on the network and warn about a new device.",
            how_long: "A device is forgotten 30 days after it was last seen.",
            who: "Admins.",
        },
        Feature::Funnels => Sheet {
            what: "How many times a counted link was used and a step funnel's pages were opened, each day. Nobody is linked to a count.",
            why: "To see how many people take each step towards something, such as a gift.",
            how_long: "Daily totals for 13 months.",
            who: "Admins.",
        },
        Feature::MemberPlaces => Sheet {
            what: "The address, device and app each sign-in to your account came from, and the country of that address.",
            why: "To warn you and the admins about sign-ins from somewhere new or someone sharing an account. This is needed to have an account.",
            how_long: "The address, device and app for 30 days, then only the country for 365 days.",
            who: "You see your own on your account page. Admins see everyone's.",
        },
        Feature::Reports => Sheet {
            what: "Problem reports and ideas you send: the title, what you wrote, the page you sent it from, up to three pictures, and the replies.",
            why: "So the admins can see the problem and answer you.",
            how_long: "Until an admin deletes the report.",
            who: "You, for your own reports, and every admin.",
        },
        Feature::Notices => Sheet {
            what: "Gifts told to a table by a donation site: only the parts the admin listed, such as an amount, a date, or the giver's name, email or message.",
            why: "To keep the totals without typing each gift in.",
            how_long: "Until an admin deletes the row.",
            who: "Whoever the admin shows that table to.",
        },
    }
}

/// How long a thing is kept, as this server has it set: the sentence of
/// [`sheet`], except where the admin can shorten it.
pub fn how_long(feature: Feature, facts: &super::Facts) -> String {
    match feature {
        Feature::MemberPlaces => format!(
            "The address, device and app for {} days, then only the country for {} days.",
            facts.member_full_days, facts.member_place_days
        ),
        other => sheet(other).how_long.to_string(),
    }
}

/// What is sent to someone else.
pub fn share(share: Share) -> &'static str {
    match share {
        Share::Mail => "Your email address goes to our email service, only to send you messages.",
        Share::Cloudflare => {
            "Your visits pass through Cloudflare, which carries them to this site."
        }
        Share::Plex => "Plex sign-ins go through plex.tv.",
        Share::Forgejo => {
            "Reports can be copied to a Forgejo code site the admin chose, with your username if the admin turned that on. A copy stays there if you delete your account here."
        }
    }
}

pub const HEADING: &str = "How this site handles your information";
pub const INTRO: &str = "This is what this site keeps about people and why. It is written from what is switched on right now, so it is always up to date.";
pub const KEEP_HEADING: &str = "What we keep";
pub const WHAT: &str = "What:";
pub const WHY: &str = "Why:";
pub const HOW_LONG: &str = "For how long:";
pub const WHO: &str = "Who sees it:";
pub const ADMINS_ONLY: &str = "Only if you are an admin.";
pub const SHARE_HEADING: &str = "What we share";
pub const SHARE_NOTHING: &str = "Nothing. This site does not send your information to anyone.";
pub const OTHER_HEADING: &str = "Other apps on this server";
pub const OTHER_ASK: &str = "This server runs other apps that may keep their own records, such as what you watched or where you signed in from. Ask the admin what they keep.";
pub const SELL_HEADING: &str = "What we sell";
pub const SELL_NOTHING: &str = "Nothing.";
pub const SELL_NOTE: &str = "This is the admin's promise. Bottleship cannot check it.";
pub const ADDED_HEADING: &str = "More from the admin";
pub const ACK_HEADING: &str = "Your answer";
pub const ACK_NEEDED: &str = "This is what is needed to have an account here. Please read it.";
pub const ACK_DONE: &str = "You said OK to this.";
pub const ACK_BUTTON: &str = "OK";
pub const ADMIN_HEADING: &str = "For admins";
pub const EXTRA_LABEL: &str = "Add your own text to the notice";
pub const EXTRA_HINT: &str = "It is added at the end. The sentences above are written by Bottleship from what is switched on, and cannot be removed or changed.";
pub const SELL_LABEL: &str = "Say \"We sell: nothing\"";
pub const SELL_HINT: &str =
    "On unless you turn it off. Only say it if it is true: Bottleship cannot check it.";
pub const SAVE_BUTTON: &str = "Save";
pub const SAVED: &str = "Saved.";
pub const NOTE_TITLE: &str = "Please read how this site handles your information";
pub const NOTE_BODY: &str = "What this site keeps about you has changed, or you haven't read it yet. It takes a minute, and you can say OK on that page.";
