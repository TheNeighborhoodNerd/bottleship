//! Who may see what: the one access check (f16, f42).
//!
//! Everything in Bottleship that can be hidden from some visitors (pages now;
//! apps, widgets and hosted sites in later steps) asks [`may_see`]. There is
//! deliberately only this one function, so the rule can't drift between
//! places, and so a later feature that needs the same answer (a login gate
//! for apps, or "Log in with Bottleship") can call it too.
//!
//! The compiler can't check these rules, because which group may see which
//! page is data that changes while Bottleship runs (see the note in
//! [`crate::auth`]). They are covered by the table of cases below.
//!
//! The rule, in one sentence: admins see everything; anyone signed in sees
//! what is for everyone or for signed-in people, plus what is for a group
//! they are in, or for their rank or a lower one; visitors who aren't signed
//! in see only what is for everyone.

use crate::auth::{GroupId, Rank};

/// Who a page, app or widget is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visibility {
    Everyone,
    /// Anyone with an account.
    SignedIn,
    /// Signed-in people of this rank or higher (Organizr's "minimum
    /// group"). Admins and Co-Admins always qualify.
    RankAndAbove(Rank),
    /// Members of any of these groups. An empty list means "no group at
    /// all", so only admins see it.
    Groups(Vec<GroupId>),
}

/// The person asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Viewer {
    /// Not signed in.
    Anonymous,
    /// Signed in, not an admin: their rank, and the groups they are in.
    Member {
        rank: Rank,
        groups: Vec<GroupId>,
    },
    Admin,
}

/// May `viewer` see something with this `visibility`?
pub fn may_see(visibility: &Visibility, viewer: &Viewer) -> bool {
    match viewer {
        Viewer::Admin => true,
        Viewer::Anonymous => matches!(visibility, Visibility::Everyone),
        Viewer::Member { rank, groups } => match visibility {
            Visibility::Everyone | Visibility::SignedIn => true,
            Visibility::RankAndAbove(minimum) => rank.at_least(*minimum),
            Visibility::Groups(allowed) => allowed.iter().any(|group| groups.contains(group)),
        },
    }
}

/// Who may see something (a website, a dashboard). Admins always may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    Everyone,
    SignedIn,
    /// Signed-in people of this rank or higher: Power Users and above, or
    /// Super Users and above (Organizr's "minimum group").
    RankAndAbove(Rank),
    /// Members of any of these groups. With none left (the only group was
    /// deleted), only admins: it fails closed.
    Groups(Vec<GroupId>),
    /// Where every new website and dashboard starts, so nothing is public
    /// by accident.
    Admins,
}

impl Access {
    /// The same rule in the words of the one access check.
    pub fn visibility(&self) -> Visibility {
        match self {
            Self::Everyone => Visibility::Everyone,
            Self::SignedIn => Visibility::SignedIn,
            Self::RankAndAbove(rank) => Visibility::RankAndAbove(*rank),
            Self::Groups(groups) => Visibility::Groups(groups.clone()),
            Self::Admins => Visibility::Groups(Vec::new()),
        }
    }

    /// Open to anyone, signed in or not.
    pub fn is_public(&self) -> bool {
        matches!(self, Self::Everyone)
    }

    /// Whether everyone who may open something with access `site` may also
    /// see something with this access. Narrow on purpose: open to everyone or
    /// an equal rule count; anything else (even a rule that happens to be
    /// wider) doesn't. What only admins may see never counts, not even for a
    /// place only admins open: whoever writes its pages need not be an admin.
    /// Used where one thing's words are put into another's pages, so that
    /// whoever can write that page can't read what its visitors may not.
    pub fn covers(&self, site: &Self) -> bool {
        match (self, site) {
            (Self::Everyone, _) => true,
            (Self::Admins, _) => false,
            (Self::Groups(mine), Self::Groups(theirs)) => {
                // The same groups, in any order. With none at all, only
                // admins: that is "admins" too.
                !mine.is_empty()
                    && theirs.iter().all(|group| mine.contains(group))
                    && mine.iter().all(|group| theirs.contains(group))
            }
            (mine, theirs) => mine == theirs,
        }
    }

    /// The word stored in the database's `visibility` column.
    ///
    /// "Co-Admins and above" (or the Admin) is stored as `admins`, which is
    /// exactly who that is. The `min_rank` column only holds user, power
    /// user and super user, so storing it as `signed_in` would read back
    /// as everyone signed in: wider than it was set (2026-11-12 build
    /// review). Nothing can choose it today; this keeps it that way.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::RankAndAbove(Rank::CoAdmin | Rank::Admin) => "admins",
            Self::SignedIn | Self::RankAndAbove(_) => "signed_in",
            Self::Groups(_) => "groups",
            Self::Admins => "admins",
        }
    }

    /// The word stored in the `min_rank` column beside `visibility`.
    pub fn min_rank_word(&self) -> &'static str {
        match self {
            Self::RankAndAbove(Rank::SuperUser) => "super_user",
            Self::RankAndAbove(Rank::PowerUser) => "power_user",
            _ => "user",
        }
    }

    /// Reads the rule back from the `visibility` and `min_rank` words and the
    /// groups. An unknown word is read as the narrowest rule, admins only.
    pub fn from_words(word: &str, min_rank: &str, groups: Vec<GroupId>) -> Self {
        match word {
            "everyone" => Self::Everyone,
            "signed_in" => match min_rank {
                "super_user" => Self::RankAndAbove(Rank::SuperUser),
                "power_user" => Self::RankAndAbove(Rank::PowerUser),
                _ => Self::SignedIn,
            },
            "groups" => Self::Groups(groups),
            _ => Self::Admins,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: i64) -> GroupId {
        GroupId::new(id)
    }

    fn member(groups: &[i64]) -> Viewer {
        Viewer::Member {
            rank: Rank::User,
            groups: groups.iter().copied().map(group).collect(),
        }
    }

    #[test]
    fn stored_words_never_read_back_wider_than_they_were_set() {
        for rule in [
            Access::Everyone,
            Access::SignedIn,
            Access::RankAndAbove(Rank::User),
            Access::RankAndAbove(Rank::PowerUser),
            Access::RankAndAbove(Rank::SuperUser),
            Access::RankAndAbove(Rank::CoAdmin),
            Access::RankAndAbove(Rank::Admin),
            Access::Groups(vec![group(3)]),
            Access::Admins,
        ] {
            let back = Access::from_words(
                rule.word(),
                rule.min_rank_word(),
                match &rule {
                    Access::Groups(groups) => groups.clone(),
                    _ => Vec::new(),
                },
            );
            for viewer in [
                Viewer::Anonymous,
                member(&[]),
                member(&[3]),
                Viewer::Member {
                    rank: Rank::PowerUser,
                    groups: Vec::new(),
                },
                Viewer::Member {
                    rank: Rank::SuperUser,
                    groups: Vec::new(),
                },
                Viewer::Admin,
            ] {
                if may_see(&back.visibility(), &viewer) {
                    assert!(
                        may_see(&rule.visibility(), &viewer),
                        "{rule:?} read back as {back:?} lets in {viewer:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_rank_rule_lets_in_that_rank_and_higher() {
        let rule = Visibility::RankAndAbove(Rank::PowerUser);
        let at = |rank| Viewer::Member {
            rank,
            groups: Vec::new(),
        };
        assert!(!may_see(&rule, &Viewer::Anonymous));
        assert!(!may_see(&rule, &at(Rank::User)));
        assert!(may_see(&rule, &at(Rank::PowerUser)));
        assert!(may_see(&rule, &at(Rank::SuperUser)));
        assert!(may_see(&rule, &Viewer::Admin));
    }

    #[test]
    fn everyone_means_everyone_even_strangers() {
        for viewer in [Viewer::Anonymous, member(&[]), member(&[1]), Viewer::Admin] {
            assert!(may_see(&Visibility::Everyone, &viewer), "{viewer:?}");
        }
    }

    #[test]
    fn signed_in_means_an_account_and_nothing_less() {
        let rule = Visibility::SignedIn;
        assert!(!may_see(&rule, &Viewer::Anonymous));
        assert!(may_see(&rule, &member(&[])));
        assert!(may_see(&rule, &member(&[7])));
        assert!(may_see(&rule, &Viewer::Admin));
    }

    #[test]
    fn a_group_rule_needs_membership_of_one_of_the_groups() {
        let rule = Visibility::Groups(vec![group(1), group(2)]);
        assert!(!may_see(&rule, &Viewer::Anonymous));
        assert!(!may_see(&rule, &member(&[])));
        assert!(!may_see(&rule, &member(&[3, 4])));
        assert!(may_see(&rule, &member(&[2])));
        assert!(may_see(&rule, &member(&[4, 1])));
    }

    #[test]
    fn a_group_rule_with_no_groups_is_for_admins_alone() {
        // What is left after the only allowed group is deleted: it must
        // fail closed, not open.
        let rule = Visibility::Groups(Vec::new());
        assert!(!may_see(&rule, &Viewer::Anonymous));
        assert!(!may_see(&rule, &member(&[1, 2, 3])));
        assert!(may_see(&rule, &Viewer::Admin));
    }

    #[test]
    fn admins_see_everything() {
        for rule in [
            Visibility::Everyone,
            Visibility::SignedIn,
            Visibility::Groups(vec![group(9)]),
            Visibility::Groups(Vec::new()),
        ] {
            assert!(may_see(&rule, &Viewer::Admin), "{rule:?}");
        }
    }

    #[test]
    fn covers_is_narrow() {
        let all = [
            Access::Everyone,
            Access::SignedIn,
            Access::RankAndAbove(Rank::PowerUser),
            Access::RankAndAbove(Rank::SuperUser),
            Access::Groups(vec![group(1)]),
            Access::Groups(vec![group(1), group(2)]),
            Access::Admins,
        ];
        for table in &all {
            for site in &all {
                let expected =
                    *table == Access::Everyone || (table == site && *table != Access::Admins);
                assert_eq!(table.covers(site), expected, "{table:?} over {site:?}");
            }
        }
        // The same groups in another order are the same rule.
        assert!(
            Access::Groups(vec![group(2), group(1)])
                .covers(&Access::Groups(vec![group(1), group(2)]))
        );
        // Wider rules still don't count: a table for everyone signed in is
        // not "covering" a site for one group by this narrow comparison.
        assert!(!Access::SignedIn.covers(&Access::Groups(vec![group(1)])));
        // An admins-only table never covers any site, nor one for no group.
        assert!(!Access::Groups(Vec::new()).covers(&Access::Groups(Vec::new())));
        assert!(!Access::Admins.covers(&Access::Admins));
        assert!(!Access::Admins.covers(&Access::Everyone));
        assert!(!Access::Admins.covers(&Access::SignedIn));
    }
}
