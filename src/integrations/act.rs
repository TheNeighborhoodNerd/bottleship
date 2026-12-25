//! Running an integration's action: one fixed request that changes the app
//! (plan 2026-11-25). Nothing typed reaches it: method, path and body are the
//! file's own. It is sent once, and what came back is told apart from what
//! may have happened. Who may run one is the page's business
//! (`web::pages::board_actions`).

use super::{Action, Body, Integration, Session, SignIn, sign_in, template};
use crate::fetch::{self, FetchError, Request};
use crate::widgets::apps::Target;

/// How it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// The app was never asked: no key, signing in failed, or nothing answered.
    NotSent,
    /// The app answered no.
    Refused,
    /// It was sent, and no usable answer came. It may have happened.
    Unknown,
}

impl Outcome {
    /// For the log and the page's address.
    pub fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::NotSent => "not_sent",
            Self::Refused => "refused",
            Self::Unknown => "unknown",
        }
    }
}

/// Sign-ins whose key goes into each read's query or body: an action would
/// go out unsigned.
fn signs_in_reads_only(sign_in: &SignIn) -> bool {
    matches!(
        sign_in,
        SignIn::Query { .. } | SignIn::Place | SignIn::Path | SignIn::PostField { .. }
    )
}

/// Runs `action` of `integration`, whose own it must be.
pub async fn run(
    integration: &Integration,
    action: &Action,
    target: &Target,
    key: Option<&str>,
) -> Outcome {
    let key = key.unwrap_or("");
    if (integration.needs_key && key.is_empty()) || signs_in_reads_only(&integration.sign_in) {
        return Outcome::NotSent;
    }
    let Ok(Session {
        headers,
        query,
        sign_out,
        body_token,
        form,
        ..
    }) = sign_in(integration, target, key).await
    else {
        return Outcome::NotSent;
    };
    let headers: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let outcome = if !query.is_empty() || body_token.is_some() || form.is_some() {
        Outcome::NotSent
    } else {
        send(action, target, &headers).await
    };
    if let Some((method, out)) = sign_out {
        // Best effort: an unclosed session simply runs out later.
        let _ = super::ask(target, method, &out, &headers, Body::Nothing).await;
    }
    outcome
}

async fn send(action: &Action, target: &Target, headers: &[(&str, &str)]) -> Outcome {
    let mut paths = vec![action.path.as_str()];
    paths.extend(action.or_path.as_deref());
    let (json, form) = match (&action.body, action.form) {
        (Some(body), true) => (None, Some(body.as_str())),
        (Some(body), false) => (Some(body.as_str()), None),
        (None, _) => (None, None),
    };
    for (index, path) in paths.iter().enumerate() {
        let answer = fetch::send_trusting(
            &target.address,
            &Request {
                method: &action.method,
                path,
                headers,
                json,
                form,
            },
            target.trusted.as_deref(),
        )
        .await;
        let answer = match answer {
            Ok(answer) => answer,
            // The clock covers connecting too, but can't tell which it was.
            Err(FetchError::TimedOut | FetchError::BadAnswer) => return Outcome::Unknown,
            Err(_) if index == 0 => return Outcome::NotSent,
            // The first path was asked, and answered 404.
            Err(_) => return Outcome::Refused,
        };
        match answer.status {
            200..=299 => {
                // Not the answer it should be isn't a no: it may have acted.
                return if worked(action, &answer.body) {
                    Outcome::Done
                } else {
                    Outcome::Unknown
                };
            }
            // Nothing was done there: the other name, once.
            404 if index + 1 < paths.len() => continue,
            // A proxy's own "took too long": the app may have had it.
            408 => return Outcome::Unknown,
            400..=499 => return Outcome::Refused,
            // A redirect after a POST is how many apps say "done".
            _ => return Outcome::Unknown,
        }
    }
    Outcome::Refused
}

fn worked(action: &Action, body: &str) -> bool {
    if action.expect.is_empty() {
        return true;
    }
    let Ok(row) = serde_json::from_str(body) else {
        return false;
    };
    let context = template::Context {
        row: &row,
        soonest: None,
        words: None,
    };
    action
        .expect
        .iter()
        .all(|expect| template::fill(expect, &context).is_some())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A made-up app: answers each request in turn, and keeps what it was sent.
    async fn app(answers: &[&str]) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        let answers: Vec<String> = answers.iter().map(|a| a.to_string()).collect();
        tokio::spawn(async move {
            for answer in answers {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut buffer = vec![0; 4096];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                kept.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buffer[..read]).into_owned());
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        (port, seen)
    }

    fn says(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn integration(change: impl FnOnce(&mut Value)) -> Integration {
        let mut value: Value =
            serde_json::from_str(include_str!("../../integrations/sonarr.json")).unwrap();
        value["actions"] = json!([{
            "id": "stop", "words": "series", "method": "POST", "path": "/api/stop",
            "or_path": "/api/pause", "body": "hashes=all", "form": true,
            "on": "downloads"
        }]);
        change(&mut value);
        crate::integrations::read_any(value.to_string().as_bytes()).unwrap()
    }

    async fn run_with(answers: &[&str], change: impl FnOnce(&mut Value)) -> (Outcome, Vec<String>) {
        let (port, seen) = app(answers).await;
        let integration = integration(change);
        let target = Target {
            address: crate::fetch::AppAddress::parse_connection(&format!(
                "http://127.0.0.1:{port}"
            ))
            .unwrap(),
            trusted: None,
        };
        let outcome = run(
            &integration,
            &integration.actions[0],
            &target,
            Some("key-123456"),
        )
        .await;
        let sent = seen.lock().unwrap().clone();
        (outcome, sent)
    }

    #[tokio::test]
    async fn it_is_sent_once_as_written_with_the_key() {
        let (outcome, sent) = run_with(&[&says("200 OK", "")], |_| {}).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].starts_with("POST /api/stop "), "{}", sent[0]);
        assert!(sent[0].ends_with("hashes=all"), "{}", sent[0]);
        assert!(sent[0].contains("key-123456"));
    }

    #[tokio::test]
    async fn the_other_path_is_tried_only_after_a_404() {
        let (outcome, sent) =
            run_with(&[&says("404 Not Found", ""), &says("200 OK", "")], |_| {}).await;
        assert_eq!((outcome, sent.len()), (Outcome::Done, 2));
        assert!(sent[1].starts_with("POST /api/pause "));
        for (status, expected) in [
            ("403 Forbidden", Outcome::Refused),
            ("302 Found", Outcome::Unknown),
            ("408 Request Timeout", Outcome::Unknown),
            ("500 Oops", Outcome::Unknown),
        ] {
            let (outcome, sent) = run_with(&[&says(status, ""), &says("200 OK", "")], |_| {}).await;
            assert_eq!((outcome, sent.len()), (expected, 1), "{status}");
        }
        let both = run_with(
            &[&says("404 Not Found", ""), &says("404 Not Found", "")],
            |_| {},
        )
        .await;
        assert_eq!((both.0, both.1.len()), (Outcome::Refused, 2));
    }

    #[tokio::test]
    async fn a_200_without_the_right_answer_is_not_done_and_may_have_happened() {
        let expecting = |value: &mut Value| {
            value["actions"][0]["expect"] = json!(["{result|true}"]);
        };
        for (body, expected) in [
            ("{\"result\":true}", Outcome::Done),
            ("{\"result\":false}", Outcome::Unknown),
            ("{\"error\":{\"code\":1}}", Outcome::Unknown),
            ("not json", Outcome::Unknown),
            ("", Outcome::Unknown),
        ] {
            let (outcome, _) = run_with(&[&says("200 OK", body)], expecting).await;
            assert_eq!(outcome, expected, "{body}");
        }
    }

    #[tokio::test]
    async fn no_usable_answer_may_have_happened_and_nothing_answering_did_not() {
        let (outcome, sent) = run_with(
            &["HTTP/1.1 200 OK\r\nContent-Length: 900\r\n\r\ncut off", "x"],
            |_| {},
        )
        .await;
        assert_eq!((outcome, sent.len()), (Outcome::Unknown, 1));
        let (outcome, sent) = run_with(&["", "x"], |_| {}).await;
        assert_eq!((outcome, sent.len()), (Outcome::Unknown, 1));
        let integration = integration(|_| {});
        let target = Target {
            address: crate::fetch::AppAddress::parse_connection("http://127.0.0.1:9").unwrap(),
            trusted: None,
        };
        let action = &integration.actions[0];
        assert_eq!(
            run(&integration, action, &target, Some("key-123456")).await,
            Outcome::NotSent
        );
        assert_eq!(
            run(&integration, action, &target, None).await,
            Outcome::NotSent,
            "no key"
        );
    }

    /// Signing in is never "may have happened", and signing out never
    /// changes how it went.
    #[tokio::test]
    async fn signing_in_and_out_dont_change_how_it_went() {
        let login = |value: &mut Value| {
            value["sign_in"] = json!({"style": "login", "path": "/in",
                "body": "{\"password\":\"{key}\"}", "token": "sid", "header": "X-Sid",
                "sign_out": "/in"});
        };
        for answer in [says("401 No", ""), says("500 Oops", ""), String::new()] {
            let (outcome, sent) = run_with(&[&answer, &says("200 OK", "")], login).await;
            assert_eq!(outcome, Outcome::NotSent, "{answer}");
            assert!(
                sent.iter().all(|one| !one.contains("/api/stop")),
                "{answer}"
            );
        }
        let ok = says("200 OK", "{\"sid\":\"abcdefgh12\"}");
        for (answer, expected) in [
            (says("200 OK", ""), Outcome::Done),
            (says("500 Oops", ""), Outcome::Unknown),
        ] {
            let (outcome, sent) = run_with(&[&ok, &answer, &says("500 Oops", "")], login).await;
            assert_eq!(outcome, expected);
            assert_eq!(sent.len(), 3, "in, the action once, out");
            assert!(sent[1].starts_with("POST /api/stop "));
            assert!(sent[2].starts_with("DELETE /in "), "{}", sent[2]);
        }
    }

    /// What the shipped files look for, in the apps' real answers.
    #[test]
    fn the_shipped_actions_know_their_apps_answers() {
        let action = |key: &str, id: &str| {
            crate::integrations::built_in(key)
                .unwrap()
                .actions
                .into_iter()
                .find(|action| action.id == id)
                .unwrap()
        };
        for (key, id, answer, done) in [
            (
                "nzbget",
                "pause",
                "{\"version\":\"1.1\",\"result\":true}",
                true,
            ),
            (
                "nzbget",
                "pause",
                "{\"version\":\"1.1\",\"error\":{\"code\":2}}",
                false,
            ),
            (
                "pihole",
                "off-5",
                "{\"blocking\":\"disabled\",\"timer\":300,\"took\":0.1}",
                true,
            ),
            (
                "pihole",
                "off-5",
                "{\"blocking\":\"disabled\",\"timer\":null}",
                false,
            ),
            (
                "pihole",
                "off",
                "{\"blocking\":\"disabled\",\"timer\":null}",
                true,
            ),
            (
                "pihole",
                "on",
                "{\"blocking\":\"enabled\",\"timer\":null}",
                true,
            ),
            (
                "pihole",
                "on",
                "{\"blocking\":\"disabled\",\"timer\":null}",
                false,
            ),
        ] {
            assert_eq!(
                worked(&action(key, id), answer),
                done,
                "{key} {id} {answer}"
            );
        }
        let pause = action("qbittorrent", "pause");
        assert_eq!(pause.path, "/api/v2/torrents/stop");
        assert_eq!(pause.or_path.as_deref(), Some("/api/v2/torrents/pause"));
    }

    #[test]
    fn a_plugin_may_not_carry_what_running_needs() {
        let file = |extra: Value| {
            let mut value: Value =
                serde_json::from_str(include_str!("../../integrations/sonarr.json")).unwrap();
            let mut action =
                json!({"id": "stop", "words": "series", "method": "POST", "path": "/x"});
            for (key, given) in extra.as_object().unwrap() {
                action[key] = given.clone();
            }
            value["actions"] = json!([action]);
            // Only a built-in file may carry a privacy sheet.
            value.as_object_mut().unwrap().remove("privacy");
            value.to_string()
        };
        assert!(crate::integrations::read(file(json!({})).as_bytes()).is_ok());
        for extra in [
            json!({"body": "{}"}),
            json!({"body": "a=b", "form": true}),
            json!({"or_path": "/y"}),
            json!({"expect": ["{a}"]}),
            json!({"on": "downloads"}),
        ] {
            let file = file(extra.clone());
            assert!(
                crate::integrations::read(file.as_bytes()).is_err(),
                "{extra}"
            );
            assert!(
                crate::integrations::read_any(file.as_bytes()).is_ok(),
                "{extra}"
            );
        }
        for extra in [
            json!({"body": "not json"}),
            json!({"body": "a=b c", "form": true}),
            json!({"or_path": "/{id}"}),
            json!({"on": "weather"}),
            json!({"expect": ["{"]}),
            json!({"expect": ["always true"]}),
            json!({"form": true}),
        ] {
            assert!(
                crate::integrations::read_any(file(extra.clone()).as_bytes()).is_err(),
                "{extra}"
            );
        }
    }
}
