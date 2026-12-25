//! What Traefik 3.3 really answered (2026-12-23), once with everything in a
//! settings file and once with container labels; every name is invented.

#![allow(clippy::unwrap_used)]

use super::*;

const FILE: &str = include_str!("../../tests/data/traefik-file.json");
const LABELS: &str = include_str!("../../tests/data/traefik-labels.json");

fn whys(file: &File) -> Vec<(&str, Why)> {
    file.left
        .iter()
        .map(|left| (left.what.as_str(), left.why))
        .collect()
}

#[test]
fn a_settings_file_is_listed_by_address() {
    let file = read(FILE.as_bytes(), "bottleship:8585").unwrap();
    let sites: Vec<_> = file
        .sites
        .iter()
        .map(|site| (site.address.as_str(), site.to.as_deref(), site.sign_in))
        .collect();
    let photos = Some("photos:2283");
    assert_eq!(
        sites,
        [
            ("a.example.com", photos, SignIn::Password),
            ("b.example.com", photos, SignIn::Password),
            // Through a weighted service; the name after `!` isn't one.
            ("c.example.com", photos, SignIn::None),
            // The gate is inside a chain.
            ("films.example.com", photos, SignIn::Bottleship),
            // Its own router, not the one for /api.
            ("photos.example.com", photos, SignIn::Authelia),
        ]
    );
    assert_eq!(
        whys(&file),
        [
            (r"any@file ^.+\.example\.com$", Why::Pattern),
            ("numbers@file 192.0.2.7", Why::NotAName),
            ("path@file", Why::NoAddress),
            ("broken@file e.example.com", Why::NotWorking),
            ("redir@file old.example.com", Why::NoApp),
            ("db@file", Why::NotWeb),
        ]
    );
}

#[test]
fn container_labels_are_listed_the_same_way() {
    let file = read(LABELS.as_bytes(), "bottleship:8585").unwrap();
    assert_eq!(file.sites.len(), 1);
    let films = &file.sites[0];
    assert_eq!(films.address, "films.example.org");
    assert!(films.to.as_deref().unwrap().ends_with(":8096"));
    assert_eq!(films.sign_in, SignIn::Organizr(Some(1)));
    assert!(file.left.is_empty(), "{:?}", file.left);
}

#[test]
fn nothing_secret_in_the_answer_is_kept() {
    assert!(FILE.contains("$2y$"));
    let file = format!("{:?}", read(FILE.as_bytes(), "x:1").unwrap());
    assert!(
        !file.contains("$2y$") && !file.contains("invented"),
        "{file}"
    );
    assert_eq!(
        place("https://someone:secret@nas:5001/x?key=1").as_deref(),
        Some("https://nas:5001")
    );
}

fn hosts(rule: &str) -> Option<Vec<(String, bool)>> {
    Some(
        ways(rule)?
            .into_iter()
            .filter_map(|way| Some((way.host?, way.part)))
            .collect(),
    )
}

#[test]
fn rules_are_read_as_traefik_writes_them() {
    let one = |host: &str, part| Some(vec![(host.to_string(), part)]);
    assert_eq!(hosts("Host(`a.b`)"), one("a.b", false));
    assert_eq!(hosts("host(\"a.b\") && Method(`GET`)"), one("a.b", false));
    assert_eq!(hosts("Host(`a.b`) && PathPrefix(`/`)"), one("a.b", false));
    assert_eq!(hosts("Path(`/x`) && Host(`a.b`)"), one("a.b", true));
    assert_eq!(hosts("!Host(`a.b`)"), Some(vec![]));
    let both = Some(vec![("a.b".to_string(), true), ("c.d".to_string(), true)]);
    assert_eq!(hosts("(Host(`a.b`) || Host(`c.d`)) && Path(`/x`)"), both);
    // Traefik 2: two names in one.
    assert_eq!(hosts("Host(`a.b`, `c.d`) && Path(`/x`)"), both);
    for bad in [
        "",
        "Host(",
        "Host(`a",
        "Host(`a`) &&",
        "Host(`a`) Host(`b`)",
        "Host(a)",
    ] {
        assert_eq!(hosts(bad), None, "{bad:?}");
    }
    // A hostile answer costs no more than a glance.
    assert_eq!(hosts(&"(".repeat(8000)), None);
    assert_eq!(hosts(&"!".repeat(8000)), None);
    let wide = "(Host(`a`) || Host(`b`)) && ".repeat(200) + "Path(`/`)";
    assert_eq!(hosts(&wide), None);
}

#[test]
fn a_redirect_to_https_gives_way_to_the_app() {
    let answer = r#"{"routers":{
        "a@docker":{"rule":"Host(`tv.example.com`)","service":"tv","middlewares":["s"],"status":"enabled"},
        "b@docker":{"rule":"Host(`tv.example.com`)","service":"tv","middlewares":["p"],"status":"enabled","tls":{}},
        "c@docker":{"rule":"Host(`t.example.com`)","service":"api@internal","status":"enabled"},
        "d@docker":{"rule":"Host(`e.example.com`) && Path(`/x`)","service":"tv","status":"enabled"}},
      "services":{"tv@docker":{"loadBalancer":{"servers":[{"url":"http://tv:1"}]}}},
      "middlewares":{"s@docker":{"redirectScheme":{"scheme":"https"}},"p@docker":{"plugin":{"x":{}}}}}"#;
    let file = read(answer.as_bytes(), "x:1").unwrap();
    let sites: Vec<_> = file
        .sites
        .iter()
        .map(|site| (site.address.as_str(), site.to.as_deref(), site.sign_in))
        .collect();
    assert_eq!(
        sites,
        [
            ("t.example.com", None, SignIn::None),
            ("tv.example.com", Some("tv:1"), SignIn::Unknown),
        ]
    );
    assert_eq!(whys(&file), [("d@docker e.example.com", Why::OnlyAPart)]);
}

#[test]
fn what_is_left_out_is_named_once() {
    let answer =
        r#"{"routers":{"a@f":{"rule":"Host(`127.0.0.1`) && (Path(`/x`) || Path(`/y`))"}}}"#;
    let file = read(answer.as_bytes(), "x:1").unwrap();
    assert_eq!(whys(&file), [("a@f 127.0.0.1", Why::NotAName)]);
}

#[test]
fn names_that_go_in_circles_end() {
    let answer = r#"{"routers":{"a@f":{"rule":"Host(`a.example.com`)","service":"s","middlewares":["m"]}},
      "services":{"s@f":{"weighted":{"services":[{"name":"s"}]}}},
      "middlewares":{"m@f":{"chain":{"middlewares":["m"]}}}}"#;
    let file = read(answer.as_bytes(), "x:1").unwrap();
    assert!(file.sites.is_empty());
    assert_eq!(whys(&file), [("a@f a.example.com", Why::NotWorking)]);
}

#[test]
fn another_answer_is_not_traefik() {
    for body in ["", "<html>", "{}", "[]", r#"{"routers":[]}"#] {
        assert_eq!(
            read(body.as_bytes(), "x:1").unwrap_err(),
            NotTraefik,
            "{body}"
        );
    }
}

#[tokio::test]
async fn an_address_it_may_not_ask_is_refused_before_anything_is_sent() {
    for typed in [
        "",
        "traefik:8080",
        "http://a:b@traefik:8080",
        "file:///etc/passwd",
    ] {
        let said = ask(typed, "", "", "x:1").await.unwrap_err();
        assert_eq!(said, words::TRAEFIK_ADDRESS_BAD, "{typed}");
    }
    let said = ask("http://169.254.169.254", "", "", "x:1")
        .await
        .unwrap_err();
    assert!(said.contains("does not read from this address"), "{said}");
}
