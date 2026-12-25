//! Why Podman's or Docker's socket can't be read, in plain words (#520).
//!
//! `bollard` hides the cause: a missing socket file, a refused connection
//! and a permission error all show as "Error in the hyper legacy client:
//! client error (Connect)". The cause is there, a few links down the error's
//! own chain of `source()`s, as a `std::io::Error`. This reads it from there.

use ghostship_proto::trouble::{Id, SocketAccount, SocketFacts, SocketFile};
use std::error::Error;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::sync::OnceLock;

/// How far down an error's chain is read.
const MOST_LINKS: usize = 16;

/// Why the engine can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The socket file isn't there: Podman's socket is off, or the folder
    /// isn't mounted in.
    NoSocket,
    /// The file is there, but this account may not open it.
    Refused,
    /// Nobody answers behind the file (a stale or stopped socket).
    NoAnswer,
    /// The engine accepted and then said nothing in time.
    TooSlow,
}

impl Trouble {
    /// The word for this reason.
    pub fn word(self) -> &'static str {
        match self {
            Self::NoSocket => "no_socket",
            Self::Refused => "refused",
            Self::NoAnswer => "no_answer",
            Self::TooSlow => "too_slow",
        }
    }

    /// What it means and what to do, for the page. The sentences live in
    /// `ghostship_proto::trouble`, where Bottleship reads them too.
    pub fn words(self) -> &'static str {
        match self {
            Self::NoSocket => ghostship_proto::trouble::NO_SOCKET,
            Self::Refused => ghostship_proto::trouble::REFUSED,
            Self::NoAnswer => ghostship_proto::trouble::NO_ANSWER,
            Self::TooSlow => ghostship_proto::trouble::TOO_SLOW,
        }
    }
}

/// The reason in an error, found by reading every link of its chain; `None`
/// when no link says (the error is shown as it is).
pub fn trouble(error: &(dyn Error + 'static)) -> Option<Trouble> {
    let mut link = Some(error);
    for _ in 0..MOST_LINKS {
        let current = link?;
        if let Some(own) = current.downcast_ref::<bollard::errors::Error>() {
            match own {
                bollard::errors::Error::SocketNotFoundError(_) => return Some(Trouble::NoSocket),
                bollard::errors::Error::RequestTimeoutError => return Some(Trouble::TooSlow),
                _ => {}
            }
        }
        if let Some(io) = current.downcast_ref::<std::io::Error>()
            && let Some(found) = by_kind(io.kind())
        {
            return Some(found);
        }
        link = current.source();
    }
    None
}

fn by_kind(kind: ErrorKind) -> Option<Trouble> {
    match kind {
        ErrorKind::NotFound => Some(Trouble::NoSocket),
        ErrorKind::PermissionDenied => Some(Trouble::Refused),
        ErrorKind::ConnectionRefused
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::NotConnected
        | ErrorKind::BrokenPipe
        | ErrorKind::UnexpectedEof => Some(Trouble::NoAnswer),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Some(Trouble::TooSlow),
        _ => None,
    }
}

/// The socket path this Ghostship was set to use, kept so that a refusal
/// can say what it found at that path (#549). Set by [`remember_socket`].
static SOCKET: OnceLock<String> = OnceLock::new();

/// Keeps the path of the socket in use (it never changes while running).
pub fn remember_socket(path: &str) {
    let _ = SOCKET.set(path.to_string());
}

/// The words for a refused socket: the reason, then what Ghostship found
/// at the socket it was set to use, then what the library said (`rest`).
fn refused_said(rest: &str) -> String {
    let reason = Trouble::Refused.words();
    match SOCKET.get() {
        Some(path) => ghostship_proto::trouble::with_facts(reason, &socket_facts(path), rest),
        None => format!("{reason}{rest}"),
    }
}

/// What Ghostship can read about `socket` and about itself: its own account
/// from `/proc/self/status`, the file from the file system, and names from
/// this machine's own `/etc/passwd` and `/etc/group` where they have the
/// number (inside a container they often don't, and the number is shown).
pub fn socket_facts(socket: &str) -> SocketFacts {
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let file = std::fs::metadata(socket).ok();
    facts_from(
        socket,
        &status,
        &users,
        &groups,
        file.map(|m| (m.uid(), m.gid(), m.mode())),
    )
}

/// [`socket_facts`] from what was read, so a test can hand it any.
fn facts_from(
    socket: &str,
    status: &str,
    passwd: &str,
    group: &str,
    file: Option<(u32, u32, u32)>,
) -> SocketFacts {
    let user = |id: u32| Id {
        id,
        name: name_of(passwd, id),
    };
    let group_id = |id: u32| Id {
        id,
        name: name_of(group, id),
    };
    SocketFacts {
        socket: socket.to_string(),
        account: account_from(status).map(|(uid, gid, others)| {
            let mut groups = vec![group_id(gid)];
            groups.extend(others.into_iter().filter(|id| *id != gid).map(group_id));
            SocketAccount {
                user: user(uid),
                groups,
            }
        }),
        file: file.map(|(owner, owner_group, mode)| SocketFile {
            owner: user(owner),
            group: group_id(owner_group),
            mode: mode & 0o7777,
        }),
        running: None,
    }
}

/// The effective user and group and the other groups, from the text of
/// `/proc/self/status`.
fn account_from(status: &str) -> Option<(u32, u32, Vec<u32>)> {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map(|rest| {
                rest.split_whitespace()
                    .filter_map(|word| word.parse::<u32>().ok())
                    .collect::<Vec<u32>>()
            })
    };
    let uid = *field("Uid:")?.get(1)?;
    let gid = *field("Gid:")?.get(1)?;
    Some((uid, gid, field("Groups:").unwrap_or_default()))
}

/// The name for `id` in a `/etc/passwd` or `/etc/group` text (`name:x:id:...`).
fn name_of(table: &str, id: u32) -> Option<String> {
    table.lines().find_map(|line| {
        let mut parts = line.split(':');
        let name = parts.next()?;
        let number = parts.nth(1)?.parse::<u32>().ok()?;
        (number == id && !name.is_empty()).then(|| name.to_string())
    })
}

/// Whether this account can open the engine's socket: what
/// `ghostship status` says. `Err` has the reason in words and, for a refusal,
/// what Ghostship found (#549).
pub fn check_socket(socket: &str) -> Result<(), String> {
    match std::os::unix::net::UnixStream::connect(socket) {
        Ok(_) => Ok(()),
        Err(error) => Err(match by_kind(error.kind()) {
            Some(Trouble::Refused) => {
                format!(
                    "{}\n{}",
                    Trouble::Refused.words(),
                    describe(&socket_facts(socket))
                )
            }
            Some(found) => format!("{} (looked for {socket})", found.words()),
            None => format!("can't use the container socket {socket}: {error}"),
        }),
    }
}

/// What was found at a socket, as lines of plain words, and what the
/// permission bits say to do.
fn describe(facts: &SocketFacts) -> String {
    describe_lines(facts).join("\n")
}

/// [`describe`], a line at a time.
fn describe_lines(facts: &SocketFacts) -> Vec<String> {
    use ghostship_proto::trouble::Reach;
    let mut lines = vec![format!("The socket it tried: {}", facts.socket)];
    match &facts.account {
        Some(account) => {
            let groups: Vec<String> = account.groups.iter().map(Id::shown).collect();
            lines.push(format!(
                "Ghostship's account: {} (user {}), in {}",
                account.user.shown(),
                account.user.id,
                groups.join(", ")
            ));
        }
        None => lines.push("Ghostship's account: unknown".to_string()),
    }
    match &facts.file {
        Some(file) => lines.push(format!(
            "The socket belongs to: user {}, group {}, mode {}",
            file.owner.shown(),
            file.group.shown(),
            file.mode_text()
        )),
        None => lines.push("The socket belongs to: unknown".to_string()),
    }
    lines.push(
        match facts.reach() {
            // Podman's default. The group root is never the answer.
            Some(Reach::Neither) if facts.file.as_ref().is_some_and(|file| file.group.id == 0) => {
                "Only root may open it, which is normal for Podman: in Ghostship's file, set User=0:0 and end the line for /data with :U, run systemctl daemon-reload, then restart Ghostship. Don't put its account in the group root. (Allowing service control, writing stacks or changing the host needs Ghostship's own user instead: see Quadlets in the guide.)"
            }
            Some(Reach::Neither) => {
                "Only its owner and its group may open it, and Ghostship's account is in neither: put that account in the group, then restart Ghostship."
            }
            Some(Reach::Blocked) => {
                "Its mode doesn't let Ghostship's account open it: change who may open it (its group or its mode), then restart Ghostship."
            }
            Some(Reach::LooksAllowed) => {
                "Its permissions allow Ghostship's account, so something else is stopping it, such as SELinux or a security rule on the container."
            }
            None => "Ghostship couldn't read enough to say which.",
        }
        .to_string(),
    );
    lines
}

/// A problem as it is written to Ghostship's own log: for a refused socket,
/// the facts in the same plain words `ghostship status` prints (one line,
/// each sentence ending in a full stop) where the wire form has the raw
/// `[socket {...}]`. Any other problem, and a refusal with no facts, comes back
/// as it is. The raw form stays on the wire; Bottleship keeps it apart.
#[must_use]
pub fn for_log(problem: &str) -> String {
    use ghostship_proto::trouble::{facts_from_json, known, separate};
    let (sentence, json) = separate(problem);
    let (Some(reason), Some(found)) = (known(&sentence), json.as_deref().and_then(facts_from_json))
    else {
        return problem.to_string();
    };
    let rest = sentence.strip_prefix(reason).unwrap_or("");
    let said: Vec<String> = describe_lines(&found)
        .into_iter()
        .map(|line| {
            if line.ends_with('.') {
                line
            } else {
                format!("{line}.")
            }
        })
        .collect();
    format!("{reason} {}{rest}", said.join(" "))
}

/// How long a read of the engine's lists waits for an answer before the
/// engine counts as too slow. (The library's own limit is 120 seconds for
/// each request, and a round makes several: minutes of nothing said.)
pub const READ_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// A read of the engine that gives up after `limit`: past it the answer is
/// [`Trouble::TooSlow`], in words, rather than silence.
pub async fn within<T>(
    what: &str,
    limit: std::time::Duration,
    read: impl std::future::Future<Output = Result<T, bollard::errors::Error>>,
) -> Result<T, String> {
    match tokio::time::timeout(limit, read).await {
        Ok(Ok(found)) => Ok(found),
        Ok(Err(error)) => Err(said(what, &error)),
        Err(_) => Err(format!(
            "{} ({what} couldn't be read: no answer after {limit:?})",
            Trouble::TooSlow.words()
        )),
    }
}

/// What a failed read says: the reason in plain words first (the page cuts
/// long text at the end), then what the engine's library said.
pub fn said(what: &str, error: &bollard::errors::Error) -> String {
    let rest = format!(" ({what} couldn't be read: {error})");
    match trouble(error) {
        Some(Trouble::Refused) => refused_said(&rest),
        Some(found) => format!("{}{rest}", found.words()),
        None => format!("{what} couldn't be read: {error}"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use bollard::Docker;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;

    /// An error with another inside it, as `hyper` wraps `io`'s.
    #[derive(Debug)]
    struct Wrapped(Box<dyn Error + Send + Sync>);

    impl std::fmt::Display for Wrapped {
        fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("client error (Connect)")
        }
    }

    impl Error for Wrapped {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(&*self.0)
        }
    }

    fn io(kind: ErrorKind) -> std::io::Error {
        std::io::Error::new(kind, "x")
    }

    #[test]
    fn the_log_line_says_the_facts_in_words_not_json() {
        use ghostship_proto::trouble::{REFUSED, with_facts};
        let facts = facts_from(
            "/run/podman/podman.sock",
            "Uid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\nGroups:\t1000\n",
            "root:x:0:0::/root:/bin/sh\nghostship:x:1000:1000::/:/bin/sh\n",
            "root:x:0:\nghostship:x:1000:\npodman:x:998:\n",
            Some((0, 998, 0o140_660)),
        );
        let wire = with_facts(
            REFUSED,
            &facts,
            " (the container list couldn't be read: denied)",
        );
        assert!(wire.contains("[socket {"));
        let logged = for_log(&wire);
        assert!(!logged.contains("[socket") && !logged.contains('{') && !logged.contains('\n'));
        for wanted in [
            REFUSED,
            "The socket it tried: /run/podman/podman.sock.",
            "Ghostship's account: ghostship (user 1000), in ghostship.",
            "The socket belongs to: user root, group podman, mode srw-rw----.",
            "put that account in the group",
            " (the container list couldn't be read: denied)",
        ] {
            assert!(logged.contains(wanted), "{wanted} in {logged}");
        }
        // The reason comes first and the engine's words last, as on the wire.
        assert!(logged.starts_with(REFUSED) && logged.ends_with("denied)"));
        // Anything without facts is logged as it is.
        let plain = format!("{REFUSED} (it said no)");
        assert_eq!(for_log(&plain), plain);
        assert_eq!(for_log("boom"), "boom");
    }

    #[test]
    fn the_cause_is_read_from_deep_in_the_chain() {
        let deep = Wrapped(Box::new(Wrapped(Box::new(io(ErrorKind::NotFound)))));
        assert_eq!(trouble(&deep), Some(Trouble::NoSocket));
        for (kind, expected) in [
            (ErrorKind::PermissionDenied, Trouble::Refused),
            (ErrorKind::ConnectionRefused, Trouble::NoAnswer),
            (ErrorKind::ConnectionReset, Trouble::NoAnswer),
            (ErrorKind::TimedOut, Trouble::TooSlow),
        ] {
            assert_eq!(trouble(&Wrapped(Box::new(io(kind)))), Some(expected));
        }
        // A cause that says nothing is shown as it is.
        assert_eq!(
            trouble(&Wrapped(Box::new(io(ErrorKind::InvalidData)))),
            None
        );
        assert_eq!(trouble(&io(ErrorKind::Other)), None);
        // Each reason has words and a word.
        for found in [
            Trouble::NoSocket,
            Trouble::Refused,
            Trouble::NoAnswer,
            Trouble::TooSlow,
        ] {
            assert!(found.words().ends_with('.'));
            assert!(
                found
                    .word()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_')
            );
        }
    }

    #[test]
    fn the_account_and_the_file_are_read_from_what_the_system_says() {
        let status = "Name:\tghostship\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\nGroups:\t1000 5 998 \n";
        let passwd = "root:x:0:0:root:/root:/bin/sh\nghostship:x:1000:1000::/h:/bin/sh\n";
        let group = "root:x:0:\npodman:x:998:\n";
        let found = facts_from(
            "/run/podman/podman.sock",
            status,
            passwd,
            group,
            Some((0, 998, 0o140_660)),
        );
        let account = found.account.unwrap();
        assert_eq!(account.user.shown(), "ghostship");
        // Its own group first, then the others, each once; names where known.
        let shown: Vec<String> = account.groups.iter().map(Id::shown).collect();
        assert_eq!(shown, ["1000", "5", "podman"]);
        let file = found.file.unwrap();
        assert_eq!(
            (file.owner.shown(), file.group.shown()),
            ("root".into(), "podman".into())
        );
        // Only the permission bits are kept (not the file type).
        assert_eq!(file.mode, 0o660);
        // Nothing readable: nothing guessed.
        let none = facts_from("/s", "", "", "", None);
        assert!(none.account.is_none() && none.file.is_none());
    }

    #[tokio::test]
    async fn the_socket_check_says_yes_or_what_is_wrong() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("podman.sock");
        let path = socket.to_string_lossy().to_string();
        // Not there.
        let missing = check_socket(&path).unwrap_err();
        assert!(missing.starts_with(Trouble::NoSocket.words()), "{missing}");
        // There and open.
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(check_socket(&path), Ok(()));
        // Root opens everything: nothing more to check there.
        if std::fs::metadata(folder.path()).unwrap().uid() == 0 {
            return;
        }
        // There, and this account may not open it: the reason and the facts.
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o000)).unwrap();
        let refused = check_socket(&path).unwrap_err();
        assert!(refused.starts_with(Trouble::Refused.words()), "{refused}");
        assert!(
            refused.contains(&format!("The socket it tried: {path}")),
            "{refused}"
        );
        assert!(refused.contains("mode s---------"), "{refused}");
        drop(listener);
    }

    /// What a failed read of the container list says, from a real socket.
    async fn said_for(socket: &Path, seconds: u64) -> String {
        let docker = Docker::connect_with_unix(
            &socket.to_string_lossy(),
            seconds,
            bollard::API_DEFAULT_VERSION,
        )
        .unwrap();
        let error = docker
            .list_containers(None::<bollard::query_parameters::ListContainersOptions>)
            .await
            .unwrap_err();
        let said = said("the container list", &error);
        assert!(!said.starts_with("Error in the hyper"), "{said}");
        said
    }

    #[tokio::test]
    async fn a_socket_file_that_went_away_says_no_socket() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("podman.sock");
        // Never there: the connection itself is refused by the library.
        let error =
            Docker::connect_with_unix(&socket.to_string_lossy(), 5, bollard::API_DEFAULT_VERSION)
                .err()
                .unwrap();
        assert_eq!(trouble(&error), Some(Trouble::NoSocket));
        assert!(said("the container list", &error).starts_with(Trouble::NoSocket.words()));
        // There when the client was made, gone when it asks: the usual way
        // `podman.socket` stopping looks.
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let docker =
            Docker::connect_with_unix(&socket.to_string_lossy(), 5, bollard::API_DEFAULT_VERSION)
                .unwrap();
        drop(listener);
        std::fs::remove_file(&socket).unwrap();
        let error = docker
            .list_containers(None::<bollard::query_parameters::ListContainersOptions>)
            .await
            .unwrap_err();
        assert_eq!(trouble(&error), Some(Trouble::NoSocket), "{error:?}");
    }

    #[tokio::test]
    async fn a_socket_nobody_listens_on_says_no_answer() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("podman.sock");
        // The file stays behind after the listener is gone: a refused
        // connection.
        drop(tokio::net::UnixListener::bind(&socket).unwrap());
        let said = said_for(&socket, 5).await;
        assert!(said.starts_with(Trouble::NoAnswer.words()), "{said}");
    }

    #[tokio::test]
    async fn a_socket_this_account_may_not_open_says_refused() {
        let folder = tempfile::tempdir().unwrap();
        // Root opens everything: nothing to check there.
        if std::fs::metadata(folder.path()).unwrap().uid() == 0 {
            return;
        }
        let socket = folder.path().join("podman.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o000)).unwrap();
        let said = said_for(&socket, 5).await;
        assert!(said.starts_with(Trouble::Refused.words()), "{said}");
        drop(listener);
    }

    #[tokio::test]
    async fn a_read_that_never_ends_is_too_slow_after_its_limit() {
        let never = std::future::pending::<Result<(), bollard::errors::Error>>();
        let said = within(
            "the container list",
            std::time::Duration::from_millis(50),
            never,
        )
        .await
        .unwrap_err();
        assert!(said.starts_with(Trouble::TooSlow.words()), "{said}");
        assert_eq!(
            within("x", READ_LIMIT, async {
                Ok::<_, bollard::errors::Error>(3)
            })
            .await
            .unwrap(),
            3
        );
        let failed = within("x", READ_LIMIT, async {
            Err::<(), _>(bollard::errors::Error::RequestTimeoutError)
        })
        .await
        .unwrap_err();
        assert!(failed.starts_with(Trouble::TooSlow.words()), "{failed}");
    }

    #[tokio::test]
    async fn a_socket_that_never_answers_says_too_slow() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("podman.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        // Accepts, keeps the connection open and says nothing.
        let holder = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let said = said_for(&socket, 1).await;
        assert!(said.starts_with(Trouble::TooSlow.words()), "{said}");
        holder.abort();
    }
}
