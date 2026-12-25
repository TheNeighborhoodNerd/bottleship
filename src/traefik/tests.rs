#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use serde_json::{Value, json};

use super::super::apply::{Outcome, ready};
use super::super::settings::{PASS_PRIORITY, build, mark_in};
use super::super::words;
use super::*;
use crate::caddy::GatedApp;

fn facts() -> settings::Facts {
    settings::Facts {
        domain: "example.com".into(),
        websites: vec!["blog.example.com".into()],
        apps: vec![GatedApp {
            comment_name: "Jellyfin {{ env }}".into(),
            address: "tv.example.com".into(),
            upstream: "jellyfin:8096".into(),
        }],
        upstream: "bottleship:8585".into(),
        key: "abc123".into(),
        id: "0a1b2c3d".into(),
        resolver: Some("home".into()),
    }
}

fn p(name: &str) -> String {
    [&facts().prefix(), name].concat()
}

/// Traefik as it answers with Bottleship's file taken, and these routers of
/// others beside it. Shaped as 3.3.7 and 3.8.3 answered (2026-12-23).
fn running(others: Value, change: impl FnOnce(&mut Value)) -> Running {
    let entries: Vec<Entry> = serde_json::from_value(json!([
        {"name": "web", "address": ":80", "forwardedHeaders": {}, "http": {}},
        {"name": "websecure", "address": ":443", "forwardedHeaders": {}, "http": {"tls": {}}},
        {"name": "dns", "address": ":53/udp", "forwardedHeaders": {}, "http": {}},
    ]))
    .unwrap();
    let mut running = Running {
        version: "3.8.3".into(),
        entries,
        raw: Raw::default(),
        open: true,
    };
    let built = build(&facts(), &running.entries()).unwrap();
    let mut raw = json!({"routers": {
        "api@internal": {"service": "api@internal", "rule": "PathPrefix(`/api`)",
            "priority": i64::MAX - 1, "status": "enabled", "using": ["traefik"]},
    }, "middlewares": {
        format!("{}@file", built.mark): {"headers": {}},
        p("key@file"): {"headers": {"customRequestHeaders": {"X-Bottleship-Proxy-Key": "abc123"}}},
        p("gate@file"): {"forwardAuth": {"address": built.gate,
            "authResponseHeaders": ["X-Bottleship-User", "Cookie"]}},
    }});
    for wanted in &built.routers {
        let middlewares: Vec<String> = wanted
            .middlewares
            .iter()
            .map(|one| format!("{one}@file"))
            .collect();
        let router = |using: &[&str]| {
            json!({
                "rule": wanted.rule, "service": wanted.service,
                "priority": wanted.priority, "status": "enabled",
                "middlewares": middlewares, "using": using,
            })
        };
        raw["routers"][format!("{}@file", wanted.name)] = router(&["web"]);
        // The entry point has tls of its own, so it gets a copy.
        if wanted.entries.iter().any(|entry| entry == "websecure") {
            raw["routers"][format!("websecure-{}@file", wanted.name)] = router(&["websecure"]);
        }
    }
    if let Value::Object(others) = others {
        for (name, router) in others {
            raw["routers"][name] = router;
        }
    }
    change(&mut raw);
    running.raw = serde_json::from_value(raw).unwrap();
    running
}

fn same(_: &mut Value) {}

#[test]
fn every_app_is_behind_the_sign_in_on_every_entry_point() {
    let running = running(json!({}), same);
    let entries = running.entries();
    assert_eq!(entries.all, ["web", "websecure"]);
    assert_eq!(entries.plain, ["web"], "websecure is https only");
    let built = build(&facts(), &entries).unwrap();
    let find = |name: &str| {
        built
            .routers
            .iter()
            .find(|one| one.name == p(name))
            .unwrap()
    };
    let app = find("app-1");
    assert_eq!(app.middlewares, [p("key"), p("gate"), p("unkey")]);
    assert_eq!(app.entries, ["web", "websecure"]);
    let pass = find("app-1-pass");
    assert!(pass.priority > app.priority);
    // The most Traefik takes from anyone.
    assert_eq!(pass.priority, PASS_PRIORITY);
    assert_eq!(PASS_PRIORITY, 9_223_372_036_854_774_807);
    let http = find("app-1-http");
    assert_eq!(
        (http.priority, http.entries.as_slice()),
        (app.priority, &["web".to_string()][..])
    );
    assert_eq!(http.middlewares, [p("https")]);
    // An app's name never reaches the file: Traefik runs it as a template.
    assert!(!built.text.contains("{{"), "{}", built.text);
    assert!(
        built.text.contains("certResolver: \"home\""),
        "{}",
        built.text
    );
}

#[test]
fn the_mark_stands_for_the_whole_text() {
    let entries = running(json!({}), same).entries();
    let one = build(&facts(), &entries).unwrap();
    assert_eq!(mark_in(&one.text), Some(one.mark.clone()));
    let mut other = facts();
    other.key = "abc124".into();
    assert_ne!(build(&other, &entries).unwrap().mark, one.mark);
    assert_eq!(build(&facts(), &entries).unwrap(), one);
    assert_eq!(mark_in("http: {}"), None);
    let mut bad = facts();
    bad.resolver = Some("a\nb".into());
    assert_eq!(build(&bad, &entries), None);
}

#[test]
fn it_is_only_taken_when_all_of_it_is_there() {
    let built = build(&facts(), &running(json!({}), same).entries()).unwrap();
    assert_eq!(running(json!({}), same).took(&built, "abc123"), Ok(()));
    let changes: [(&str, Value); 9] = [
        ("/routers/PREapp-1@file/status", json!("disabled")),
        ("/routers/PREapp-1@file/middlewares", json!([p("key@file")])),
        ("/routers/PREapp-1@file/priority", json!(30)),
        ("/routers/PREapp-1@file/using", json!([])),
        (
            "/routers/websecure-PREapp-1@file/middlewares",
            json!([p("key@file")]),
        ),
        ("/routers/websecure-PREapp-1@file/priority", json!(30)),
        ("/routers/websecure-PREapp-1@file/using", json!([])),
        (
            "/middlewares/PREgate@file/forwardAuth/address",
            json!("http://elsewhere/"),
        ),
        (
            "/middlewares/PREgate@file/forwardAuth/authResponseHeaders",
            json!([]),
        ),
    ];
    for (place, value) in changes {
        let changed = running(json!({}), |raw| {
            *raw.pointer_mut(&place.replace("PRE", &facts().prefix()))
                .unwrap() = value
        });
        assert!(changed.took(&built, "abc123").is_err(), "{place}");
    }
    for copy in ["", "websecure-"] {
        let gone = running(json!({}), |raw| {
            let routers = raw["routers"].as_object_mut().unwrap();
            let name = [copy, &p("app-1@file")].concat();
            assert!(routers.remove(&name).is_some());
        });
        assert_eq!(gone.took(&built, "abc123"), Err(vec![p("app-1")]));
    }
    assert!(running(json!({}), same).took(&built, "another").is_err());
}

#[test]
fn an_entry_points_own_middlewares_come_first() {
    let built = build(&facts(), &running(json!({}), same).entries()).unwrap();
    let copies: Vec<String> = built
        .routers
        .iter()
        .filter(|one| one.entries.iter().any(|entry| entry == "websecure"))
        .map(|one| format!("websecure-{}@file", one.name))
        .collect();
    // As Traefik shows it with this one on the entry point.
    let limited = |change: fn(&mut Vec<Value>)| {
        let mut running = running(json!({}), |raw| {
            for copy in &copies {
                let all = raw["routers"][copy]["middlewares"].as_array_mut().unwrap();
                all.insert(0, json!("limit@docker"));
                if copy.ends_with("app-1@file") {
                    change(all);
                }
            }
        });
        running.entries[1].http.middlewares = vec!["limit@docker".into()];
        running
    };
    let took = |change| limited(change).took(&built, "abc123");
    assert_eq!(took(|_| ()), Ok(()));
    assert!(limited(|_| ()).ungated(&facts().prefix()).is_empty());
    let wrong = Err(vec![p("app-1")]);
    // Another one before Bottleship's, or not the entry point's.
    assert_eq!(took(|all| all.insert(1, json!("mine@docker"))), wrong);
    assert_eq!(took(|all| all.insert(0, json!("mine@docker"))), wrong);
    assert_eq!(took(|all| drop(all.remove(0))), wrong);
    // Without the sign-in check.
    let open = limited(|all| drop(all.remove(2)));
    assert_eq!(open.took(&built, "abc123"), wrong);
    let found = open.ungated(&facts().prefix());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].router.as_str(), found[0].name.as_str()),
        (
            ["websecure-", &p("app-1@file")].concat().as_str(),
            "tv.example.com"
        )
    );
}

fn other(rule: &str, priority: i64, on: &str) -> Value {
    json!({"mine@docker": {"rule": rule, "priority": priority, "status": "enabled", "using": [on]}})
}

#[test]
fn another_router_for_an_app_is_a_rival_wherever_it_is() {
    let names = facts().names();
    let rivals = |others: Value| running(others, same).rivals(&facts().prefix(), &names);
    let app = |name: &str| {
        vec![Rival {
            router: "mine@docker".into(),
            name: name.into(),
            whose: Whose::Other,
        }]
    };
    for (rule, priority, on) in [
        ("Host(`tv.example.com`)", 22, "web"),
        ("Host(`TV.example.com`) && PathPrefix(`/`)", 1, "websecure"),
        (
            "Host(`a.example.org`) || Host(`tv.example.com`)",
            i64::MAX - 1001,
            "web",
        ),
    ] {
        assert_eq!(
            rivals(other(rule, priority, on)),
            app("tv.example.com"),
            "{rule}"
        );
    }
    // For any name: only when Bottleship's don't beat it.
    let any = "HostRegexp(`^.+$`)";
    assert_eq!(rivals(other(any, 30, "web")), []);
    assert_eq!(rivals(other(any, super::PRIORITY, "web")), app("*"));
    assert_eq!(rivals(other(any, 30, "added-later")), app("*"));
    // Someone else's name, with whatever priority.
    assert_eq!(
        rivals(other("Host(`other.example.com`)", super::PRIORITY, "web")),
        []
    );
    // Without the file, one for any name would answer too.
    let catch_all = running(other(any, 30, "web"), same);
    assert_eq!(catch_all.without_ours(&facts().prefix(), &names), app("*"));
    // But not one to Traefik's own API: that opens no app.
    let mut api = other("PathPrefix(`/api`)", 30, "web");
    for router in api.as_object_mut().unwrap().values_mut() {
        router["service"] = json!("api@internal");
    }
    let api = running(api, same);
    assert_eq!(api.without_ours(&facts().prefix(), &names), []);
}

#[test]
fn nothing_is_written_while_visitors_could_make_up_an_address() {
    let mut open = running(json!({}), same);
    assert!(ready(&open, &facts()).is_ok());
    open.entries[0].forwarded_headers.insecure = true;
    let Err(Outcome::Believes(found)) = ready(&open, &facts()) else {
        panic!("an entry point that believes everyone");
    };
    assert_eq!(
        found[0].setting,
        "entryPoints.web.forwardedHeaders.insecure"
    );
    open.entries[0].forwarded_headers = Trusts {
        insecure: false,
        trusted_ips: vec!["0.0.0.0/0".into()],
    };
    assert_eq!(
        open.believes()[0].setting,
        "entryPoints.web.forwardedHeaders.trustedIPs"
    );
    open.entries[0].forwarded_headers.trusted_ips = vec!["10.0.0.5".into()];
    assert_eq!(open.believes(), []);
}

#[test]
fn an_api_anyone_can_read_through_a_router_is_refused() {
    let shown = |middlewares: Value| {
        running(
            json!({"dash@docker": {"rule": "Host(`traefik.example.com`)", "service": "api@internal",
                "status": "enabled", "middlewares": middlewares, "using": ["websecure"]}}),
            |raw| raw["middlewares"]["login@docker"] = json!({"basicAuth": {"users": ["x"]}}),
        )
    };
    assert_eq!(
        shown(json!([])).readers(),
        Readers::Router("dash@docker".into())
    );
    assert!(matches!(
        ready(&shown(json!([])), &facts()),
        Err(Outcome::KeyShown(_))
    ));
    assert_eq!(shown(json!(["login"])).readers(), Readers::Port);
    let mut asked = shown(json!([]));
    asked.open = false;
    assert_eq!(asked.readers(), Readers::Asked);
}

#[test]
fn the_pasted_settings_are_someone_elses() {
    let pasted = json!({"bottleship-tv@file": {"rule": "Host(`tv.example.com`)", "priority": 22,
        "status": "enabled", "middlewares": ["bottleship-gate@file"], "using": ["web"]}});
    let running = running(pasted, same);
    let rivals = running.rivals(&facts().prefix(), &facts().names());
    assert_eq!(rivals.len(), 1);
    assert_eq!(rivals[0].whose, Whose::Pasted);
    // Their file may have the very name of Bottleship's: it has no mark.
    let text = crate::caddy::other_proxies::traefik(&crate::caddy::other_proxies::Facts {
        domain: "example.com",
        websites: &[],
        apps: &facts().apps,
        upstream: "bottleship:8585",
        key: "abc123",
    });
    assert_eq!(mark_in(&text), None);
}

#[test]
fn a_gate_that_no_longer_asks_is_seen() {
    let ungated = |change: fn(&mut Value)| running(json!({}), change).ungated(&facts().prefix());
    let open = vec![Rival {
        router: p("app-1@file"),
        name: "tv.example.com".into(),
        whose: Whose::Ours,
    }];
    assert!(words::is_open(&open[0]).1.starts_with("Something changed"));
    assert_eq!(ungated(same), []);
    // As when another file gives the same name to something else.
    assert_eq!(
        ungated(|raw| raw["middlewares"][p("gate@file")] = json!({"headers": {}})),
        open
    );
    assert_eq!(
        ungated(|raw| raw["routers"][p("app-1@file")]["middlewares"] = json!([])),
        open
    );
}

/// Traefik splits a router over the entry points with settings of their own.
/// Shaped as 3.3.7 and 3.8.3 answered (2026-12-23), as all below.
#[test]
fn copies_of_bottleships_own_routers_are_no_rivals() {
    let names = facts().names();
    let clean = running(json!({}), same);
    let copy = ["websecure-", &p("app-1@file")].concat();
    assert!(clean.raw.routers.contains_key(&copy));
    assert_eq!(clean.rivals(&facts().prefix(), &names), []);
    assert_eq!(clean.without_ours(&facts().prefix(), &names), []);
    assert_eq!(clean.ungated(&facts().prefix()), []);
    assert!(clean.ours_all_work(&facts().prefix()));
    let broken = running(json!({}), |raw| {
        raw["routers"][&copy]["status"] = json!("disabled")
    });
    assert!(!broken.ours_all_work(&facts().prefix()));
}

#[test]
fn a_name_that_only_looks_like_a_copy_is_a_rival() {
    let names = facts().names();
    for (name, on) in [
        // No entry point has this name, it is on another one, or on two.
        (format!("mine-{}", p("app-1@file")), json!(["websecure"])),
        (format!("web-{}", p("app-1@file")), json!(["websecure"])),
        (
            format!("websecure-{}", p("app-1@file")),
            json!(["web", "websecure"]),
        ),
        // Not from a file, or no name that Bottleship gives.
        (
            format!("websecure-{}", p("app-1@docker")),
            json!(["websecure"]),
        ),
        (
            format!("websecure-{}", p("app-x@file")),
            json!(["websecure"]),
        ),
        (p("app-1-more@file"), json!(["web"])),
    ] {
        let mine = json!({(&name): {"rule": "Host(`tv.example.com`)", "priority": 30,
            "status": "enabled", "using": on}});
        let rivals = running(mine, same).rivals(&facts().prefix(), &names);
        assert_eq!(rivals.len(), 1, "{name}: {rivals:?}");
        assert_eq!(rivals[0].router, name);
    }
}

#[test]
fn a_router_too_many_or_to_another_service_is_not_as_written() {
    let built = build(&facts(), &running(json!({}), same).entries()).unwrap();
    let more = json!({(p("app-9-pass@file")): {"rule": "Host(`tv.example.com`)", "priority": 1,
        "status": "enabled", "using": ["web"]}});
    assert_eq!(
        running(more, same).took(&built, "abc123"),
        Err(vec![p("app-9-pass")])
    );
    for whole in [p("app-1@file"), ["websecure-", &p("app-1@file")].concat()] {
        let elsewhere = running(json!({}), |raw| {
            raw["routers"][&whole]["service"] = json!("another@docker");
        });
        assert_eq!(elsewhere.took(&built, "abc123"), Err(vec![p("app-1")]));
    }
}

#[test]
fn both_entry_points_can_have_settings_of_their_own() {
    let mut both = running(json!({}), |raw| {
        let routers = raw["routers"].as_object_mut().unwrap();
        let on_web: Vec<String> = routers
            .iter()
            .filter(|(_, router)| router["using"] == json!(["web"]))
            .map(|(name, _)| name.clone())
            .collect();
        for name in on_web {
            let mut router = routers.remove(&name).unwrap();
            let all = router["middlewares"].as_array_mut().unwrap();
            all.insert(0, json!("limit@docker"));
            // On one entry point only, it keeps its name.
            let copy = if name.ends_with("-http@file") {
                name
            } else {
                ["web-", &name].concat()
            };
            routers.insert(copy, router);
        }
    });
    both.entries[0].http.middlewares = vec!["limit@docker".into()];
    let built = build(&facts(), &both.entries()).unwrap();
    assert_eq!(both.took(&built, "abc123"), Ok(()));
    assert_eq!(both.rivals(&facts().prefix(), &facts().names()), []);
    both.raw
        .routers
        .remove(&["web-", &p("app-1@file")].concat())
        .unwrap();
    assert_eq!(both.took(&built, "abc123"), Err(vec![p("app-1")]));
}

#[test]
fn an_entry_points_certificates_are_named_in_the_file() {
    // Traefik doesn't use those of the entry point for a router with tls of
    // its own, and Bottleship's have it.
    let mut running = running(
        json!({"mine@docker": {"rule": "Host(`a.example.org`)", "status": "enabled",
            "using": ["web"], "tls": {"certResolver": "most"}}}),
        same,
    );
    assert_eq!(running.usual_resolver().as_deref(), Some("most"));
    running.entries[1].http.tls = Some(Tls {
        cert_resolver: "home".into(),
    });
    assert_eq!(running.usual_resolver().as_deref(), Some("home"));
    assert_eq!(running.resolvers(), ["home", "most"]);
}

#[test]
fn what_runs_before_the_sign_in_is_told_or_refused() {
    let with = |name: &str| {
        let mut running = running(json!({}), |raw| {
            let more = json!({
                "limit@file": {"rateLimit": {"average": 100}, "status": "enabled"},
                "safe@file": {"headers": {"customResponseHeaders": {"X-Frame-Options": "DENY"},
                    "customRequestHeaders": {"X-Forwarded-Proto": "https"}}},
                "door@file": {"basicAuth": {"users": ["me:x"]}},
                "lan@file": {"ipAllowList": {"sourceRange": ["10.0.0.0/8"]}},
                "who@file": {"headers": {"customRequestHeaders": {"x-real-ip": "192.168.1.5"}}},
                "other@file": {"forwardAuth": {"address": "http://a", "authResponseHeaders": ["X-Forwarded-For"]}},
                "any@file": {"forwardAuth": {"address": "http://a", "authResponseHeadersRegex": "^X-"}},
                "remote@file": {"forwardAuth": {"address": "http://a", "authResponseHeadersRegex": "^Remote-"}},
                "odd@file": {"forwardAuth": {"address": "http://a", "authResponseHeadersRegex": "("}},
                "cut@file": {"stripPrefix": {"prefixes": ["/x"]}},
                "bouncer@file": {"plugin": {"bouncer": {}}},
                "calm@file": {"chain": {"middlewares": ["limit@file", "safe@file"]}},
                "all@file": {"chain": {"middlewares": ["limit@file", "who@file"]}},
                "round@file": {"chain": {"middlewares": ["round@file"]}},
            });
            for (name, one) in more.as_object().unwrap() {
                raw["middlewares"][name] = one.clone();
            }
        });
        running.entries[1].http.middlewares = vec![name.into()];
        running
    };
    for name in ["limit@file", "safe@file", "calm@file"] {
        assert_eq!(with(name).first(), [], "{name}");
        assert_eq!(with(name).believes(), [], "{name}");
        assert!(ready(&with(name), &facts()).is_ok(), "{name}");
    }
    for (name, asks) in [
        ("door@file", true),
        ("lan@file", true),
        ("remote@file", true),
        ("odd@file", true),
        ("bouncer@file", false),
        ("round@file", false),
        ("gone@file", false),
    ] {
        let first = First {
            entry: "websecure".into(),
            name: name.into(),
            asks,
        };
        assert_eq!(with(name).first(), [first], "{name}");
        assert!(ready(&with(name), &facts()).is_ok(), "{name}");
    }
    for name in ["who@file", "other@file", "any@file", "cut@file", "all@file"] {
        assert_eq!(with(name).first(), [], "{name}");
        let refused = ready(&with(name), &facts());
        let Err(Outcome::Believes(found)) = refused else {
            panic!("{name}: {refused:?}");
        };
        assert_eq!(found[0].by.as_deref(), Some(name));
        assert_eq!(
            found[0].setting,
            format!("entryPoints.websecure.http.middlewares: {name}")
        );
    }
}

#[test]
fn a_tcp_router_that_comes_first_is_a_rival() {
    let names = facts().names();
    let found = |about: Value| {
        let running = running(json!({}), |raw| {
            raw["tcpRouters"] = json!({"raw@file": about})
        });
        let rivals = running.rivals(&facts().prefix(), &names);
        rivals.into_iter().map(|one| one.name).collect::<Vec<_>>()
    };
    // Without tls it answers plain http before any http router (tried).
    for rule in ["HostSNI(`*`)", "ClientIP(`0.0.0.0/0`)"] {
        assert_eq!(
            found(json!({"rule": rule, "status": "enabled", "using": ["web"]})),
            ["*"]
        );
        let tls = json!({"rule": rule, "status": "enabled", "using": ["websecure"], "tls": {"passthrough": true}});
        assert_eq!(found(tls), Vec::<String>::new());
        let elsewhere = json!({"rule": rule, "status": "enabled", "using": ["dns"]});
        assert_eq!(found(elsewhere), Vec::<String>::new());
    }
    let named = json!({"rule": "HostSNI(`tv.example.com`)", "status": "enabled", "using": ["websecure"], "tls": {}});
    assert_eq!(found(named), ["tv.example.com"]);
}

#[test]
fn a_new_key_keeps_the_names() {
    let entries = running(json!({}), same).entries();
    let mut other = facts();
    other.key = "abc124".into();
    let text = build(&other, &entries).unwrap().text;
    assert!(settings::is_ours(&text, &facts().prefix()));
    other.id = "ffffffff".into();
    let text = build(&other, &entries).unwrap().text;
    assert!(
        !settings::is_ours(&text, &facts().prefix()),
        "another Bottleship's"
    );
}
