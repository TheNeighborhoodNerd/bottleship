//! Home: what `/` shows each kind of person (the homepage plan, 2026-11-17).
//!
//! The decision of 2026-11-17 replaces "there is no homepage": `/` is a real
//! homepage. Settings -> Homepage holds one choice for each kind of person
//! ([`Audience`]); this module reads those choices ([`Choice`]) and says
//! which are allowed for whom. Working out the page is done by
//! `crate::web::pages::home`, and the admin's own Home is kept by
//! [`crate::sites::home`].

pub mod backdrops;
pub mod templates;

use crate::access::Viewer;
use crate::auth::{HomeSettings, Rank};

/// The Homepage settings address, back at "Build your own" with a notice.
pub fn build_your_own_address(notice: &str) -> String {
    format!("/admin/landing?notice={notice}#build-your-own")
}

/// Who is looking at `/`, as far as Home is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Not signed in.
    Visitors,
    Users,
    PowerUsers,
    SuperUsers,
    Admins,
}

impl Audience {
    pub const ALL: [Self; 5] = [
        Self::Visitors,
        Self::Users,
        Self::PowerUsers,
        Self::SuperUsers,
        Self::Admins,
    ];

    pub fn of(viewer: &Viewer) -> Self {
        match viewer {
            Viewer::Anonymous => Self::Visitors,
            Viewer::Admin => Self::Admins,
            Viewer::Member { rank, .. } => match rank {
                Rank::SuperUser => Self::SuperUsers,
                Rank::PowerUser => Self::PowerUsers,
                _ => Self::Users,
            },
        }
    }

    /// The form field (and heading id) for this audience.
    pub fn field(self) -> &'static str {
        match self {
            Self::Visitors => "home_visitors",
            Self::Users => "home_users",
            Self::PowerUsers => "home_power_users",
            Self::SuperUsers => "home_super_users",
            Self::Admins => "home_admins",
        }
    }

    pub fn is_visitors(self) -> bool {
        self == Self::Visitors
    }

    /// What this audience gets until an admin chooses: visitors the sign-in
    /// screen, everyone else Bottleship Home.
    pub fn default_choice(self) -> Choice {
        if self.is_visitors() {
            Choice::SignIn
        } else {
            Choice::Builtin
        }
    }

    /// The stored word for this audience.
    pub fn word(self, settings: &HomeSettings) -> &str {
        match self {
            Self::Visitors => &settings.visitors,
            Self::Users => &settings.users,
            Self::PowerUsers => &settings.power_users,
            Self::SuperUsers => &settings.super_users,
            Self::Admins => &settings.admins,
        }
    }

    /// The choice for this audience. A word Bottleship doesn't know, or a
    /// kind that isn't allowed for them (the sign-in screen for someone
    /// signed in, a dashboard for a visitor), is the audience's default.
    pub fn choice(self, settings: &HomeSettings) -> Choice {
        match Choice::from_word(self.word(settings)) {
            Some(choice) if choice.allowed_for(self) => choice,
            _ => self.default_choice(),
        }
    }
}

/// One thing `/` can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The sign-in screen (visitors only).
    SignIn,
    /// Bottleship Home: the built-in default.
    Builtin,
    Page(i64),
    Dashboard(i64),
    /// Opens an app (its own address).
    App(i64),
    /// Opens a hosted website.
    Site(i64),
}

impl Choice {
    /// Reads a stored word. `None` for anything unknown: a damaged or
    /// tampered value never points anywhere.
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "signin" => return Some(Self::SignIn),
            "builtin" => return Some(Self::Builtin),
            _ => {}
        }
        let (kind, id) = word.split_once(':')?;
        // Plain digits only: no sign, no spaces.
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let id = id.parse::<i64>().ok()?;
        match kind {
            "page" => Some(Self::Page(id)),
            "dashboard" => Some(Self::Dashboard(id)),
            "app" => Some(Self::App(id)),
            "site" => Some(Self::Site(id)),
            _ => None,
        }
    }

    pub fn word(self) -> String {
        match self {
            Self::SignIn => "signin".to_string(),
            Self::Builtin => "builtin".to_string(),
            Self::Page(id) => format!("page:{id}"),
            Self::Dashboard(id) => format!("dashboard:{id}"),
            Self::App(id) => format!("app:{id}"),
            Self::Site(id) => format!("site:{id}"),
        }
    }

    /// Which kinds each audience may be given. Visitors: the sign-in screen,
    /// Bottleship Home, and a page, app or website (the last three only if
    /// open to everyone, checked when shown).
    /// Signed-in people: everything but the sign-in screen.
    pub fn allowed_for(self, audience: Audience) -> bool {
        match self {
            Self::SignIn => audience.is_visitors(),
            Self::Dashboard(_) => !audience.is_visitors(),
            _ => true,
        }
    }
}

/// A group of tiles on Bottleship Home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileGroup {
    Apps,
    Sites,
    Pages,
    Dashboards,
}

impl TileGroup {
    pub const ALL: [Self; 4] = [Self::Apps, Self::Sites, Self::Pages, Self::Dashboards];

    pub fn key(self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Sites => "sites",
            Self::Pages => "pages",
            Self::Dashboards => "dashboards",
        }
    }

    /// The groups in a stored comma list (unknown words are ignored).
    pub fn parse_list(list: &str) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|group| list.split(',').any(|word| word.trim() == group.key()))
            .collect()
    }

    /// The stored comma list for these groups, in the fixed order.
    pub fn list(groups: &[Self]) -> String {
        Self::ALL
            .into_iter()
            .filter(|group| groups.contains(group))
            .map(Self::key)
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn words_go_both_ways_and_nonsense_is_nothing() {
        for choice in [
            Choice::SignIn,
            Choice::Builtin,
            Choice::Page(3),
            Choice::Dashboard(4),
            Choice::App(5),
            Choice::Site(6),
        ] {
            assert_eq!(Choice::from_word(&choice.word()), Some(choice));
        }
        for bad in [
            "",
            "homepage",
            "page:",
            "page:-1",
            "page: 1",
            "page:1x",
            "page:+1",
            "thing:1",
            "https://evil.example",
            "javascript:alert(1)",
            "dashboard:99999999999999999999",
        ] {
            assert_eq!(Choice::from_word(bad), None, "{bad}");
        }
    }

    fn settings(visitors: &str, users: &str) -> HomeSettings {
        HomeSettings {
            visitors: visitors.to_string(),
            users: users.to_string(),
            power_users: String::new(),
            super_users: String::new(),
            admins: String::new(),
            welcome: String::new(),
            tiles: String::new(),
        }
    }

    #[test]
    fn a_choice_that_is_not_allowed_for_someone_is_their_default() {
        let wrong = settings("dashboard:1", "signin");
        assert_eq!(Audience::Visitors.choice(&wrong), Choice::SignIn);
        assert_eq!(Audience::Users.choice(&wrong), Choice::Builtin);
        let fine = settings("page:4", "dashboard:2");
        assert_eq!(Audience::Visitors.choice(&fine), Choice::Page(4));
        // The own Home is a page since #464: its old word means nothing.
        let old = settings("custom", "custom");
        assert_eq!(Audience::Visitors.choice(&old), Choice::SignIn);
        assert_eq!(Audience::Users.choice(&old), Choice::Builtin);
        assert_eq!(Audience::Users.choice(&fine), Choice::Dashboard(2));
        // Unknown words.
        assert_eq!(Audience::Admins.choice(&fine), Choice::Builtin);
    }

    #[test]
    fn tile_lists_keep_a_fixed_order_and_drop_unknown_words() {
        assert_eq!(
            TileGroup::parse_list("pages, apps ,nonsense"),
            vec![TileGroup::Apps, TileGroup::Pages]
        );
        assert_eq!(
            TileGroup::list(&[TileGroup::Pages, TileGroup::Apps]),
            "apps,pages"
        );
        assert!(TileGroup::parse_list("").is_empty());
    }

    #[test]
    fn audiences_follow_rank() {
        assert_eq!(Audience::of(&Viewer::Anonymous), Audience::Visitors);
        assert_eq!(Audience::of(&Viewer::Admin), Audience::Admins);
        let member = |rank| Viewer::Member {
            rank,
            groups: Vec::new(),
        };
        assert_eq!(Audience::of(&member(Rank::User)), Audience::Users);
        assert_eq!(Audience::of(&member(Rank::PowerUser)), Audience::PowerUsers);
        assert_eq!(Audience::of(&member(Rank::SuperUser)), Audience::SuperUsers);
    }
}
