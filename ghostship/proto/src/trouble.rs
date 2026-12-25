//! Why Podman's or Docker's socket can't be read, in plain words (#520).
//!
//! Ghostship puts one of these sentences first in the problem it sends, and
//! Bottleship recognises it by that start to show the one fix, instead of the
//! engine library's own words. Both read the sentences from here, so they
//! can't drift apart.

use serde::{Deserialize, Serialize};

/// The feature word in a Ghostship's Hello: it reads [`ContainersNowRequest`].
/// Bottleship never sends the request to one without it (an older Ghostship
/// would end the connection on a message it doesn't know).
pub const FEATURE_CONTAINERS_NOW: &str = "containers_now";

/// "Check again": read the containers now, and say why if they can't be
/// read. Answered with a `Result`; the list or the reason follows as usual.
/// Needs `containers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainersNowRequest {
    pub id: u64,
    pub at: i64,
}

/// The socket file isn't there: Podman's socket is off, or the folder isn't
/// mounted in.
pub const NO_SOCKET: &str =
    "Ghostship can't find Podman's or Docker's socket. Turn the socket on, then restart Ghostship.";

/// The file is there, but the account Ghostship is started as may not open it.
pub const REFUSED: &str = "Ghostship isn't allowed to open Podman's or Docker's socket. The account Ghostship is started as needs access to it.";

/// The most characters of a problem that are sent and kept. It holds the
/// reason, the facts about the socket and what the engine's library said.
pub const MAX_PROBLEM: usize = 900;

/// A number from the host, with its name when Ghostship could look it up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Id {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Id {
    /// The name, or the number when there is none.
    #[must_use]
    pub fn shown(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.id.to_string())
    }
}

/// Who Ghostship is, as the socket sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocketAccount {
    pub user: Id,
    /// Its own group first, then the others it is in.
    pub groups: Vec<Id>,
}

/// The socket file: who it belongs to and who may open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocketFile {
    pub owner: Id,
    pub group: Id,
    /// The permission bits only (0o660, say).
    pub mode: u32,
}

/// What Ghostship found when it was refused: the path it tried, and, when
/// it could read them, its own account and the socket file's owner, group
/// and mode (#549). Never a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocketFacts {
    pub socket: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<SocketAccount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<SocketFile>,
    /// Which Ghostship says so, and whether its own file changed since
    /// (#623); an older one leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<Running>,
}

/// When the problem was found and by which Ghostship, so the page can say
/// that a corrected file isn't in use yet. Times are the host's own clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub started: i64,
    /// When this Ghostship first met the problem.
    pub found: i64,
    /// When its own file changed after it started, if Ghostship can see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    /// systemd says the file changed and it hasn't read it yet.
    /// `None` when it couldn't ask: a bus turns away an account the host
    /// has no name for, which is the usual one here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload: Option<bool>,
}

/// What the socket's permission bits say about Ghostship's account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Only the owner and the file's group may open it, and Ghostship's
    /// account is in neither.
    Neither,
    /// The bits give Ghostship's account no way in, and the group isn't the
    /// way to give one.
    Blocked,
    /// The bits let Ghostship's account in: something else stops it (such as
    /// SELinux).
    LooksAllowed,
}

impl SocketFile {
    /// The file as `ls -l` shows it for a socket: `srw-rw----`.
    #[must_use]
    pub fn mode_text(&self) -> String {
        let mut out = String::from("s");
        for shift in [6, 3, 0] {
            let bits = (self.mode >> shift) & 0o7;
            out.push(if bits & 0o4 != 0 { 'r' } else { '-' });
            out.push(if bits & 0o2 != 0 { 'w' } else { '-' });
            out.push(if bits & 0o1 != 0 { 'x' } else { '-' });
        }
        out
    }
}

impl SocketFacts {
    /// Whether the bits should let Ghostship's account open the socket
    /// (opening a socket needs write permission). `None` when either side
    /// is unknown.
    #[must_use]
    pub fn reach(&self) -> Option<Reach> {
        let account = self.account.as_ref()?;
        let file = self.file.as_ref()?;
        if account.user.id == 0 {
            return Some(Reach::LooksAllowed);
        }
        let mine = if account.user.id == file.owner.id {
            0o200
        } else if account.groups.iter().any(|group| group.id == file.group.id) {
            0o020
        } else {
            0o002
        };
        Some(if file.mode & mine != 0 {
            Reach::LooksAllowed
        } else if mine == 0o002 && file.mode & 0o020 != 0 {
            Reach::Neither
        } else {
            Reach::Blocked
        })
    }
}

/// How the facts sit in a problem, right after the reason:
/// `<reason> [socket {json}] (<engine's words>)`.
const FACTS_OPEN: &str = " [socket ";

/// The most characters Bottleship keeps of a problem's sentence (the reason and what the engine
/// said), apart from the facts (its `containers_problem` column is limited to this).
pub const MAX_SENTENCE: usize = 300;

/// The most groups of Ghostship's account that the facts list; a long list is cut, keeping the one
/// that decides whether it may open the socket.
const MAX_GROUPS: usize = 16;

/// `text` cut to `limit` characters, ending in an ellipsis when something was cut.
fn shortened(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    if limit > 0 {
        out.push('…');
    }
    out
}

/// `facts` with at most `most` groups for the account: its own (first) group and the file's group
/// always stay, so what the bits allow doesn't change.
fn with_groups_capped(facts: &SocketFacts, most: usize) -> SocketFacts {
    let mut capped = facts.clone();
    let file_group = facts.file.as_ref().map(|file| file.group.id);
    if let Some(account) = capped.account.as_mut() {
        let mut kept: Vec<Id> = Vec::new();
        for (at, group) in account.groups.iter().enumerate() {
            if at == 0 || Some(group.id) == file_group {
                kept.push(group.clone());
            }
        }
        for group in &account.groups {
            if kept.len() >= most.max(1) {
                break;
            }
            if !kept.contains(group) {
                kept.push(group.clone());
            }
        }
        // Keep the order they came in.
        kept.sort_by_key(|group| account.groups.iter().position(|each| each == group));
        account.groups = kept;
    }
    capped
}

/// The problem for a refused socket: the reason, then the facts, then what
/// the engine's library said (`rest`). It always fits [`MAX_PROBLEM`] with the facts whole: the
/// engine's own words are cut first (to fit [`MAX_SENTENCE`] with the reason), then the group list;
/// if the facts still don't fit, they are left out and only the sentence goes.
#[must_use]
pub fn with_facts(reason: &str, facts: &SocketFacts, rest: &str) -> String {
    let rest = shortened(rest, MAX_SENTENCE.saturating_sub(reason.chars().count()));
    let mut most = MAX_GROUPS;
    loop {
        let capped = with_groups_capped(facts, most);
        let Ok(json) = serde_json::to_string(&capped) else {
            break;
        };
        let whole = format!("{reason}{FACTS_OPEN}{json}]{rest}");
        if whole.chars().count() <= MAX_PROBLEM {
            return whole;
        }
        let groups = capped
            .account
            .as_ref()
            .map_or(0, |account| account.groups.len());
        if groups <= 2 {
            break;
        }
        most = groups / 2;
    }
    format!("{reason}{rest}")
}

/// `problem` with `running` among its facts. Only for a socket that is
/// missing or refused, where a change to Ghostship's file is the cure.
#[must_use]
pub fn with_running(problem: &str, socket: &str, running: Running) -> String {
    let Some(reason) = [NO_SOCKET, REFUSED]
        .into_iter()
        .find(|reason| problem.starts_with(reason))
    else {
        return problem.to_string();
    };
    let (found, rest) = split(&problem[reason.len()..]);
    let mut facts = found.unwrap_or_else(|| SocketFacts {
        socket: socket.to_string(),
        account: None,
        file: None,
        running: None,
    });
    facts.running = Some(running);
    with_facts(reason, &facts, rest)
}

/// What follows the reason, split into the facts (when it starts with
/// them, whole), the facts' own text, and the rest.
fn split_raw(after_reason: &str) -> Option<(SocketFacts, &str, &str)> {
    let inner = after_reason.strip_prefix(FACTS_OPEN)?;
    let mut found = serde_json::Deserializer::from_str(inner).into_iter::<SocketFacts>();
    let facts = found.next()?.ok()?;
    let end = found.byte_offset();
    let rest = inner[end..].strip_prefix(']')?;
    Some((facts, &inner[..end], rest))
}

/// [`split_raw`] without the facts' text: the facts and the rest.
fn split(after_reason: &str) -> (Option<SocketFacts>, &str) {
    match split_raw(after_reason) {
        Some((facts, _, rest)) => (Some(facts), rest),
        None => (None, after_reason),
    }
}

/// A problem taken apart for keeping: the sentence (the reason and what the
/// engine said, without the facts) and the facts' JSON, when it has them
/// whole. Anything else comes back as it is, with no facts.
#[must_use]
pub fn separate(problem: &str) -> (String, Option<String>) {
    if let Some(reason) = known(problem)
        && let Some((_, json, rest)) = problem.strip_prefix(reason).and_then(split_raw)
    {
        return (format!("{reason}{rest}"), Some(json.to_string()));
    }
    (problem.to_string(), None)
}

/// The facts from their kept JSON; `None` when it isn't whole facts.
#[must_use]
pub fn facts_from_json(json: &str) -> Option<SocketFacts> {
    serde_json::from_str(json).ok()
}

/// The facts a problem carries after its `reason`, if it has them whole.
#[must_use]
pub fn facts(problem: &str, reason: &str) -> Option<SocketFacts> {
    problem.strip_prefix(reason).and_then(|rest| split(rest).0)
}

/// Nobody answers behind the file (a stale or stopped socket).
pub const NO_ANSWER: &str =
    "Podman or Docker isn't answering on its socket. Restart the socket, then Ghostship.";

/// The engine accepted and then said nothing in time.
pub const TOO_SLOW: &str = "Podman or Docker isn't answering in time: it may be paused or very busy. Check again in a minute, or restart it.";

/// Every reason.
pub const ALL: [&str; 4] = [NO_SOCKET, REFUSED, NO_ANSWER, TOO_SLOW];

/// Sentences an older Ghostship put first, still known when one arrives.
pub const EARLIER: [&str; 1] = [
    "Ghostship isn't allowed to open Podman's or Docker's socket. The account it runs as needs access to it.",
];

/// The reason a problem starts with, when it starts with one of the four
/// (or an earlier wording of one); a cause nobody could read gives `None`.
#[must_use]
pub fn known(problem: &str) -> Option<&'static str> {
    ALL.into_iter()
        .chain(EARLIER)
        .find(|reason| problem.starts_with(reason))
}

/// What a problem says after its reason: the engine library's own words,
/// without the brackets around them. Empty when it says nothing more.
#[must_use]
pub fn detail<'a>(problem: &'a str, reason: &str) -> &'a str {
    problem
        .strip_prefix(reason)
        .map(|rest| split(rest).1)
        .map(str::trim)
        .map(|rest| rest.strip_prefix('(').unwrap_or(rest))
        .map(|rest| rest.strip_suffix(')').unwrap_or(rest))
        .unwrap_or("")
        .trim()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn facts_for_tests(mode: u32, groups: &[u32]) -> SocketFacts {
        let id = |id: u32, name: Option<&str>| Id {
            id,
            name: name.map(str::to_string),
        };
        SocketFacts {
            socket: "/run/podman/podman.sock".into(),
            account: Some(SocketAccount {
                user: id(1000, Some("ghostship")),
                groups: groups.iter().map(|group| id(*group, None)).collect(),
            }),
            file: Some(SocketFile {
                owner: id(0, Some("root")),
                group: id(998, Some("podman")),
                mode,
            }),
            running: None,
        }
    }

    #[test]
    fn facts_ride_between_the_reason_and_the_engines_words() {
        let facts = facts_for_tests(0o660, &[1000]);
        let said = with_facts(
            REFUSED,
            &facts,
            " (the container list couldn't be read: denied [x])",
        );
        assert_eq!(known(&said), Some(REFUSED));
        assert_eq!(super::facts(&said, REFUSED), Some(facts));
        assert_eq!(
            detail(&said, REFUSED),
            "the container list couldn't be read: denied [x]"
        );
        // Without facts, as an older Ghostship sends it.
        let plain = format!("{REFUSED} (it said no)");
        assert_eq!(super::facts(&plain, REFUSED), None);
        assert_eq!(detail(&plain, REFUSED), "it said no");
        // Cut short by a length limit: not facts, and not mistaken for any.
        let cut: String = said.chars().take(REFUSED.len() + 30).collect();
        assert_eq!(super::facts(&cut, REFUSED), None);
    }

    #[test]
    fn which_ghostship_said_it_rides_with_the_facts() {
        let running = Running {
            started: 100,
            found: 200,
            changed: Some(300),
            reload: Some(true),
        };
        let facts = facts_for_tests(0o660, &[1000]);
        let said = with_facts(REFUSED, &facts, " (denied)");
        let more = with_running(&said, "/other", running);
        let back = super::facts(&more, REFUSED).unwrap();
        assert_eq!(back.running, Some(running));
        assert_eq!((back.socket, back.file), (facts.socket, facts.file));
        assert_eq!(detail(&more, REFUSED), "denied");
        // A missing socket has no facts of its own: only its path and this.
        let missing = with_running(&format!("{NO_SOCKET} (x)"), "/run/s", running);
        assert!(missing.chars().count() <= MAX_PROBLEM);
        let (sentence, json) = separate(&missing);
        assert_eq!(sentence, format!("{NO_SOCKET} (x)"));
        let back = facts_from_json(&json.unwrap()).unwrap();
        assert_eq!(
            (back.socket.as_str(), back.running),
            ("/run/s", Some(running))
        );
        // Anything else is left as it is, and an older Ghostship's still reads.
        assert_eq!(with_running(TOO_SLOW, "/run/s", running), TOO_SLOW);
        let older = facts_from_json(r#"{"socket":"/s"}"#).unwrap();
        assert_eq!(older.running, None);
    }

    #[test]
    fn a_problem_is_taken_apart_for_keeping_and_the_facts_come_back() {
        let facts = facts_for_tests(0o660, &[1000]);
        let said = with_facts(
            REFUSED,
            &facts,
            " (the container list couldn't be read: no)",
        );
        let (sentence, json) = separate(&said);
        assert_eq!(
            sentence,
            format!("{REFUSED} (the container list couldn't be read: no)")
        );
        assert!(!sentence.contains("[socket"));
        assert!(said.len() > 300 && sentence.len() < 300);
        assert_eq!(facts_from_json(&json.unwrap()), Some(facts));
        // No facts, cut-off facts and other problems come back as they are.
        let plain = format!("{REFUSED} (x)");
        assert_eq!(separate(&plain), (plain.clone(), None));
        let cut: String = said.chars().take(REFUSED.len() + 40).collect();
        assert_eq!(separate(&cut), (cut.clone(), None));
        assert_eq!(separate("boom"), ("boom".to_string(), None));
        assert_eq!(facts_from_json("{not json"), None);
    }

    #[test]
    fn many_groups_and_long_words_still_leave_the_facts_whole() {
        // 300 groups with names, the file's group among the last, and 3000 characters from the engine.
        let mut facts = facts_for_tests(0o660, &[]);
        if let Some(account) = facts.account.as_mut() {
            account.groups = (0..300)
                .map(|n| Id {
                    id: 2000 + n,
                    name: Some(format!("a-fairly-long-group-name-{n}")),
                })
                .collect();
            account.groups.push(Id {
                id: 998,
                name: Some("podman".into()),
            });
        }
        let words = format!(
            " (the container list couldn't be read: {})",
            "x".repeat(3000)
        );
        let said = with_facts(REFUSED, &facts, &words);
        assert!(said.chars().count() <= MAX_PROBLEM);
        // The facts come back whole and apart from the sentence, which fits its own limit.
        let (sentence, json) = separate(&said);
        assert!(sentence.chars().count() <= MAX_SENTENCE);
        assert!(sentence.starts_with(REFUSED) && sentence.ends_with('…'));
        let back = facts_from_json(&json.unwrap()).unwrap();
        let groups = &back.account.as_ref().unwrap().groups;
        assert!(groups.len() < 300 && groups.len() >= 2);
        // The group that decides stays, so the verdict is the one the full list gives (let in).
        assert!(groups.iter().any(|group| group.id == 998));
        assert_eq!(back.reach(), facts.reach());
        assert_eq!(back.file, facts.file);
        // The page's own reading of it (reason, then facts) finds them too.
        assert_eq!(super::facts(&said, REFUSED), Some(back));
        // Short words and few groups are left exactly as they were.
        let small = facts_for_tests(0o660, &[1000, 998]);
        let rest = " (the container list couldn't be read: denied)";
        let kept = with_facts(REFUSED, &small, rest);
        assert_eq!(super::facts(&kept, REFUSED), Some(small));
        assert!(kept.ends_with(rest));
    }

    #[test]
    fn the_wording_an_older_ghostship_sent_is_still_known() {
        for earlier in EARLIER {
            assert_eq!(known(&format!("{earlier} (x)")), Some(earlier));
        }
    }

    #[test]
    fn the_mode_reads_as_ls_shows_it() {
        let file = |mode| facts_for_tests(mode, &[]).file.unwrap().mode_text();
        assert_eq!(file(0o660), "srw-rw----");
        assert_eq!(file(0o777), "srwxrwxrwx");
        assert_eq!(file(0o000), "s---------");
    }

    #[test]
    fn the_bits_say_whether_the_account_should_get_in() {
        // Not the owner, not in the group, others have nothing.
        assert_eq!(
            facts_for_tests(0o660, &[1000]).reach(),
            Some(Reach::Neither)
        );
        // In the file's group: let in.
        assert_eq!(
            facts_for_tests(0o660, &[1000, 998]).reach(),
            Some(Reach::LooksAllowed)
        );
        // Others may write: let in.
        assert_eq!(
            facts_for_tests(0o666, &[1000]).reach(),
            Some(Reach::LooksAllowed)
        );
        // Nobody but the owner may write: the group isn't the way in.
        assert_eq!(
            facts_for_tests(0o600, &[1000]).reach(),
            Some(Reach::Blocked)
        );
        // Unknown on either side: nothing said.
        let mut unknown = facts_for_tests(0o660, &[1000]);
        unknown.file = None;
        assert_eq!(unknown.reach(), None);
    }

    #[test]
    fn a_problem_that_starts_with_a_reason_is_known() {
        for reason in ALL {
            let said = format!("{reason} (containers couldn't be read: boom)");
            assert_eq!(known(&said), Some(reason));
            assert_eq!(detail(&said, reason), "containers couldn't be read: boom");
            assert_eq!(known(reason), Some(reason));
            assert_eq!(detail(reason, reason), "");
        }
    }

    #[test]
    fn anything_else_is_not_known() {
        assert_eq!(known("containers couldn't be read: boom"), None);
        assert_eq!(known(""), None);
        // Cut short by a length limit, a reason is no longer whole: not known.
        assert_eq!(known(&NO_SOCKET[..20]), None);
    }

    #[test]
    fn check_again_round_trips_and_refuses_extra_fields() {
        let ask = crate::ToGhostship::ContainersNow(ContainersNowRequest { id: 3, at: 9 });
        let text = serde_json::to_string(&ask).unwrap();
        assert_eq!(
            serde_json::from_str::<crate::ToGhostship>(&text).unwrap(),
            ask
        );
        assert_eq!((ask.at(), ask.id()), (9, Some(3)));
        let extra = text.replace("\"id\":3", "\"id\":3,\"more\":1");
        assert!(serde_json::from_str::<crate::ToGhostship>(&extra).is_err());
    }

    #[test]
    fn each_reason_is_one_short_sentence() {
        for reason in ALL {
            assert!(reason.ends_with('.') && reason.len() < 200);
        }
    }
}
