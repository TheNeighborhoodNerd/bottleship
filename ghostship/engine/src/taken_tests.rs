#![allow(clippy::unwrap_used)]
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// What has each name, or no answer at all.
struct Has(Vec<(bool, &'static str, Holder)>, bool);

impl Holders for Has {
    async fn holder(&self, pod: bool, name: &str) -> Result<Option<Holder>, String> {
        if self.1 {
            return Err(UNANSWERED.to_string());
        }
        Ok(self
            .0
            .iter()
            .find(|(kind, held, _)| *kind == pod && *held == name)
            .map(|(.., holder)| holder.clone()))
    }
}

fn claim(name: &str) -> Claim {
    Claim {
        by: "web.container".into(),
        pod: false,
        name: name.into(),
        units: vec!["web.service".into()],
        project: None,
    }
}

fn unit(name: &str) -> Holder {
    Holder {
        unit: Some(name.into()),
        ..Holder::default()
    }
}

fn project(name: &str) -> Holder {
    Holder {
        project: Some(name.into()),
        ..Holder::default()
    }
}

#[tokio::test]
async fn a_name_is_free_or_the_units_own_or_refused() {
    let free = Has(Vec::new(), false);
    assert_eq!(refusal(&free, &[claim("web")]).await, None);
    let own = Has(vec![(false, "web", unit("web.service"))], false);
    assert_eq!(refusal(&own, &[claim("web")]).await, None);
    for holder in [unit("other.service"), Holder::default(), project("blog")] {
        let taken = Has(vec![(false, "web", holder)], false);
        let said = refusal(&taken, &[claim("web")]).await.unwrap();
        assert!(said.contains("web.container"), "{said}");
        assert!(said.contains("a container named \"web\""), "{said}");
        assert!(said.contains("Pick another name"), "{said}");
    }
    // A pod of the name is nothing to a container of it.
    let pod = Has(vec![(true, "web", Holder::default())], false);
    assert_eq!(refusal(&pod, &[claim("web")]).await, None);
}

#[tokio::test]
async fn a_converted_file_takes_over_its_own_projects_container_only() {
    let holders = Has(vec![(false, "web", project("blog"))], false);
    let mut from = claim("web");
    from.project = Some("blog".into());
    assert_eq!(refusal(&holders, &[from.clone()]).await, None);
    from.project = Some("shop".into());
    assert!(refusal(&holders, &[from]).await.is_some());
}

#[tokio::test]
async fn no_answer_refuses_and_nothing_to_ask_passes() {
    let silent = Has(Vec::new(), true);
    let said = refusal(&silent, &[claim("web")]).await.unwrap();
    assert!(said.contains("couldn't ask"), "{said}");
    assert_eq!(refusal(&silent, &[]).await, None);
}

/// A socket answering each request by its path: `(path ending, status,
/// body)`, 404 for anything else. Also counts the requests.
fn engine(
    answers: &'static [(&'static str, u16, &'static str)],
) -> (tempfile::TempDir, String, Arc<AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("engine.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::Relaxed);
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
            let (status, body) = answers
                .iter()
                .find(|(end, ..)| path.ends_with(end))
                .map_or((404, "{}"), |(_, status, body)| (*status, *body));
            let answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                 connection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    let socket = format!("unix://{}", socket.display());
    (folder, socket, asked)
}

#[tokio::test]
async fn podman_says_who_has_a_name() {
    let (_folder, socket, _) = engine(&[
        (
            "/containers/web/json",
            200,
            r#"{"Config":{"Labels":{"PODMAN_SYSTEMD_UNIT":"web.service"}}}"#,
        ),
        ("/containers/old/json", 200, r#"{"Config":{"Labels":null}}"#),
        ("/containers/bad/json", 500, "{}"),
        ("/version", 200, "{}"),
        // A kube pod: the unit is on its infra container only.
        (
            "/pods/kube/json",
            200,
            r#"{"Labels":{},"InfraContainerID":"abc123"}"#,
        ),
        (
            "/containers/abc123/json",
            200,
            r#"{"Config":{"Labels":{"PODMAN_SYSTEMD_UNIT":"kube.service"}}}"#,
        ),
    ]);
    let podman = Podman { socket: &socket };
    assert_eq!(
        podman.holder(false, "web").await,
        Ok(Some(unit("web.service")))
    );
    assert_eq!(
        podman.holder(false, "old").await,
        Ok(Some(Holder::default()))
    );
    assert_eq!(podman.holder(false, "none").await, Ok(None));
    assert_eq!(podman.holder(true, "none").await, Ok(None));
    assert_eq!(
        podman.holder(true, "kube").await,
        Ok(Some(unit("kube.service")))
    );
    assert!(podman.holder(false, "bad").await.is_err());
}

#[tokio::test]
async fn another_engine_or_none_is_no_answer() {
    // Docker has none of Podman's paths: that isn't "free".
    let (_folder, socket, _) = engine(&[]);
    let docker = Podman { socket: &socket };
    assert_eq!(
        docker.holder(false, "web").await,
        Err(NOT_PODMAN.to_string())
    );
    assert_eq!(
        docker.holder(true, "web").await,
        Err(NOT_PODMAN.to_string())
    );
    let gone = Podman {
        socket: "/nonexistent/engine.sock",
    };
    assert_eq!(gone.holder(false, "web").await, Err(UNANSWERED.to_string()));
}

#[tokio::test]
async fn what_cannot_be_a_name_is_never_put_in_a_request() {
    let (_folder, socket, asked) = engine(&[]);
    let podman = Podman { socket: &socket };
    for name in ["", "-x", "a/b", "../x", "a?b", "a b", "%N"] {
        assert_eq!(podman.holder(false, name).await, Ok(None), "{name}");
    }
    assert_eq!(asked.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn a_name_only_filled_in_as_the_unit_runs_is_not_taken_for_free() {
    let free = Has(Vec::new(), false);
    for name in ["${N}", "web-$N", "w\\x65b"] {
        let said = refusal(&free, &[claim(name)]).await.unwrap();
        assert!(said.contains("Write the name out"), "{said}");
    }
}

#[tokio::test]
async fn an_id_that_starts_with_the_name_is_said_so() {
    let (_folder, socket, _) = engine(&[
        (
            "/containers/db/json",
            200,
            r#"{"Name":"films","Config":{"Labels":null}}"#,
        ),
        ("/version", 200, "{}"),
    ]);
    let podman = Podman { socket: &socket };
    let said = refusal(&podman, &[claim("db")]).await.unwrap();
    assert!(said.contains("starts with \"db\""), "{said}");
}

#[tokio::test]
async fn a_conversion_takes_over_no_protected_container() {
    let (_folder, socket, _) = engine(&[
        (
            "/containers/proxy/json",
            200,
            r#"{"Name":"proxy","ImageName":"docker.io/library/caddy:2","Config":{"Labels":{"com.docker.compose.project":"blog"}}}"#,
        ),
        (
            "/containers/kept/json",
            200,
            r#"{"Name":"kept","ImageName":"docker.io/library/nginx:1","Config":{"Labels":{"com.docker.compose.project":"blog","ghostship.protected":"true"}}}"#,
        ),
        ("/version", 200, "{}"),
    ]);
    let podman = Podman { socket: &socket };
    for name in ["proxy", "kept"] {
        let mut from = claim(name);
        from.project = Some("blog".into());
        assert!(refusal(&podman, &[from]).await.is_some(), "{name}");
    }
}
