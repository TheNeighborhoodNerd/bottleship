//! Why Podman's or Docker's socket can't be read, in plain words (#520).
//!
//! `bollard` hides the cause: a missing socket file, a refused connection
//! and a permission error all show as "Error in the hyper legacy client:
//! client error (Connect)". The cause is there, a few links down the error's
//! own chain of `source()`s, as a `std::io::Error`. This reads it from there.

use std::error::Error;
use std::io::ErrorKind;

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

    /// What it means and what to do, for the page.
    pub fn words(self) -> &'static str {
        match self {
            Self::NoSocket => {
                "Ghostship can't find Podman's or Docker's socket. Turn the socket on, then restart Ghostship."
            }
            Self::Refused => {
                "Ghostship isn't allowed to open Podman's or Docker's socket. The account it runs as needs access to it."
            }
            Self::NoAnswer => {
                "Podman or Docker isn't answering on its socket. Restart the socket, then Ghostship."
            }
            Self::TooSlow => {
                "Podman or Docker isn't answering in time: it may be paused or very busy. Check again in a minute, or restart it."
            }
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
    match trouble(error) {
        Some(found) => format!("{} ({what} couldn't be read: {error})", found.words()),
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
