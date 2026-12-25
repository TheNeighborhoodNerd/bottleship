use super::*;

fn machine_allowing(words: &[&str]) -> Machine {
    Machine {
        id: "m1".into(),
        name: "media".into(),
        paired: true,
        hostname: "media".into(),
        version: "1".into(),
        os: "linux".into(),
        arch: "x86_64".into(),
        allowed: words.iter().map(|w| (*w).to_string()).collect(),
        made_at: 0,
        paired_at: Some(0),
        last_seen: Some(0),
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: Vec::new(),
    }
}

/// Podman's own default (`root:root 0660`), mounted under Docker's name: never
/// "join the group root", and no guess that it is Docker's.
#[test]
fn a_socket_that_is_roots_alone_never_says_to_join_root() {
    use ghostship_proto::trouble::{
        Id, REFUSED, SocketAccount, SocketFacts, SocketFile, with_facts,
    };
    let ui = Ui::current();
    let id = |id: u32, name: Option<&str>| Id {
        id,
        name: name.map(str::to_string),
    };
    for root in [Some("root"), None] {
        let facts = SocketFacts {
            socket: "/var/run/docker.sock".into(),
            account: Some(SocketAccount {
                user: id(994, Some("ghostship")),
                groups: vec![id(982, None)],
            }),
            file: Some(SocketFile {
                owner: id(0, root),
                group: id(0, root),
                mode: 0o660,
            }),
            running: None,
        };
        let said = |allowed: &[&str]| {
            let mut machine = machine_allowing(allowed);
            machine.containers_problem = Some(with_facts(REFUSED, &facts, " (denied)"));
            containers_notice(&ui, &machine, false, true, true).into_string()
        };
        let page = said(&["containers"]);
        assert!(page.contains("User=0:0") && page.contains("mounted under that name"));
        let powerful = said(&["containers", "unit_control"]);
        assert!(powerful.contains("own group") && !powerful.contains("User=0:0"));
        for page in [page, powerful] {
            assert!(!page.contains("Put that account in"), "{page}");
            assert!(!page.contains("getent group"), "{page}");
        }
    }
}

#[test]
fn a_refused_socket_says_what_ghostship_found_and_what_to_do() {
    use ghostship_proto::trouble::{
        EARLIER, Id, REFUSED, SocketAccount, SocketFacts, SocketFile, with_facts,
    };
    let ui = Ui::current();
    let mut machine = machine_allowing(&["containers"]);
    let id = |id: u32, name: Option<&str>| Id {
        id,
        name: name.map(str::to_string),
    };
    let mut facts = SocketFacts {
        socket: "/run/podman/podman.sock".into(),
        account: Some(SocketAccount {
            user: id(1000, Some("ghostship")),
            groups: vec![id(1000, Some("ghostship"))],
        }),
        file: Some(SocketFile {
            owner: id(0, Some("root")),
            group: id(998, Some("podman")),
            mode: 0o660,
        }),
        running: None,
    };
    let said = |facts: &SocketFacts, machine: &mut Machine| {
        machine.containers_problem = Some(with_facts(
            REFUSED,
            facts,
            " (the container list couldn't be read: denied)",
        ));
        containers_notice(&ui, machine, false, true, true).into_string()
    };
    // The reason, the three facts, the one fix, and the allow list kept apart.
    let page = said(&facts, &mut machine);
    assert_eq!(page.matches(REFUSED).count(), 1);
    for wanted in [
        "/run/podman/podman.sock",
        "ghostship (user 1000), in the group ghostship",
        "user root, group podman, mode srw-rw----",
        "Only root and the group podman may open it",
        "Put that account in the group podman",
        "are a separate list",
        words::CONTAINERS_PROBLEM_DETAIL,
    ] {
        assert!(page.contains(wanted), "{wanted} in {page}");
    }
    assert!(!page.contains("getent group"));
    assert!(!page.contains("docker.sock"));
    // A group with no name here: the way to find it on the host.
    if let Some(file) = facts.file.as_mut() {
        file.group.name = None;
    }
    let nameless = said(&facts, &mut machine);
    assert!(nameless.contains("Only root and the group 998 may open it"));
    assert!(nameless.contains("getent group 998"));
    // Where the bits let the account in, something else is the cause.
    if let Some(account) = facts.account.as_mut() {
        account.groups.push(id(998, None));
    }
    assert!(said(&facts, &mut machine).contains("something else is stopping it"));
    // Not readable: "unknown", no table and no guessing.
    facts.file = None;
    let unknown = said(&facts, &mut machine);
    assert!(unknown.contains("Its owner and mode: unknown"));
    assert!(!unknown.contains("<table") && !unknown.contains("Put that account"));
    // The path is escaped like anything else the host sent.
    facts.socket = "<b>/x".into();
    let escaped = said(&facts, &mut machine);
    assert!(escaped.contains("&lt;b&gt;/x") && !escaped.contains("<b>/x"));
    // The way it is really kept: a full-length problem is taken apart, the
    // sentence in one column and the facts in the other, and the table
    // still shows (#549, the database limits the sentence to 300).
    let facts_back = SocketFacts {
        socket: "/run/podman/podman.sock".into(),
        account: Some(SocketAccount {
            user: id(1000, Some("ghostship")),
            groups: vec![id(1000, Some("ghostship"))],
        }),
        file: Some(SocketFile {
            owner: id(0, Some("root")),
            group: id(998, Some("podman")),
            mode: 0o660,
        }),
        running: None,
    };
    let long = with_facts(
        REFUSED,
        &facts_back,
        " (the container list couldn't be read: Permission denied (os error 13))",
    );
    assert!(long.chars().count() > 300);
    let (sentence, json) = ghostship_proto::trouble::separate(&long);
    assert!(sentence.chars().count() <= 300);
    machine.containers_problem = Some(sentence);
    machine.containers_problem_facts = json;
    let kept = containers_notice(&ui, &machine, false, true, true).into_string();
    assert!(kept.contains("<table") && kept.contains("srw-rw----"));
    assert!(kept.contains("Only root and the group podman may open it"));
    assert!(!kept.contains("[socket"));
    // A password-only admin: the sentence and the one fix, none of the facts, from either column.
    let plain = containers_notice(&ui, &machine, false, false, true).into_string();
    assert!(plain.contains(REFUSED) && plain.contains(words::CONTAINERS_PROBLEM_DETAIL));
    for hidden in [
        "<table",
        "/run/podman/podman.sock",
        "srw-rw----",
        "ghostship (user 1000)",
        "podman",
    ] {
        assert!(
            !plain.contains(hidden),
            "{hidden} shown without the second step: {plain}"
        );
    }
    machine.containers_problem_facts = None;
    // The same when the facts still ride inside the sentence (an older row).
    machine.containers_problem = Some(long.clone());
    let inline = containers_notice(&ui, &machine, false, false, true).into_string();
    assert!(
        !inline.contains("<table")
            && !inline.contains("/run/podman/podman.sock")
            && !inline.contains("[socket")
    );
    let inline_two = containers_notice(&ui, &machine, false, true, true).into_string();
    assert!(inline_two.contains("<table"));
    // Wording from an older Ghostship (no facts): the reason and the fold, as before.
    machine.containers_problem = Some(format!("{} (it said no)", EARLIER[0]));
    let older = containers_notice(&ui, &machine, false, true, true).into_string();
    assert!(older.contains(EARLIER[0]) && !older.contains("<table"));
}

/// The page says how old the message is, and only what Ghostship could tell
/// (#623); the way to the whole file is for who may open that page.
#[test]
fn a_socket_problem_says_when_it_was_found_and_links_the_whole_file() {
    use ghostship_proto::trouble::{NO_SOCKET, REFUSED, Running, TOO_SLOW, with_running};
    let ui = Ui::current();
    let mut machine = machine_allowing(&["containers", "console"]);
    let running = |changed, reload| Running {
        started: 100,
        found: 200,
        changed,
        reload,
    };
    let said = |machine: &mut Machine, reason: &str, running: Running, connected: bool| {
        machine.containers_problem = Some(with_running(reason, "/run/s", running));
        containers_notice(&ui, machine, false, true, connected).into_string()
    };
    for reason in [NO_SOCKET, REFUSED] {
        let page = said(&mut machine, reason, running(None, None), true);
        assert!(
            page.contains("hasn't restarted since this was found"),
            "{page}"
        );
        assert!(!page.contains("file was changed"), "{page}");
        assert!(
            page.contains("/admin/machines/file?id=m1&amp;word=console"),
            "{page}"
        );
        let page = said(&mut machine, reason, running(Some(300), Some(false)), true);
        assert!(page.contains("started before that") && !page.contains("daemon-reload, then"));
        // Systemd couldn't be asked: the step is named, not claimed missing.
        let page = said(&mut machine, reason, running(Some(300), None), true);
        assert!(page.contains("run systemctl daemon-reload, then restart"));
        assert!(!page.contains(words::PROBLEM_RELOAD), "{page}");
        let page = said(&mut machine, reason, running(Some(300), Some(true)), true);
        assert!(page.contains(words::PROBLEM_RELOAD) && !page.contains("started before that"));
        // Not connected: only that it may be old, nothing about a restart.
        let page = said(&mut machine, reason, running(Some(300), Some(true)), false);
        assert!(page.contains("may be out of date: Ghostship isn't connected"));
        assert!(!page.contains(words::PROBLEM_RELOAD) && !page.contains("hasn't restarted"));
        for (locked, two_step) in [(true, true), (false, false)] {
            let page = containers_notice(&ui, &machine, locked, two_step, true).into_string();
            assert!(!page.contains("/admin/machines/file"), "{page}");
        }
    }
    // A slow engine isn't put right in Ghostship's file.
    machine.containers_problem = Some(TOO_SLOW.into());
    let page = containers_notice(&ui, &machine, false, true, true).into_string();
    assert!(!page.contains("/admin/machines/file") && !page.contains("hasn't restarted"));
}

/// Whether the host's own code is set up is said before the ticks (#622).
#[test]
fn the_ticks_say_first_when_the_hosts_own_code_is_missing() {
    let ui = Ui::current();
    let machine = machine_allowing(&["containers"]);
    let form = |passkey: &HostPasskey, ready| {
        allow_form(&ui, &machine, None, None, passkey, ready, None).into_string()
    };
    let missing = form(&HostPasskey::No, Some(false));
    let said = missing.find(words::HOST_CODE_NOT_YET).unwrap_or(usize::MAX);
    assert!(
        said < missing.find("allow-containers").unwrap_or(0),
        "{missing}"
    );
    for (_, command) in words::QR_COMMANDS {
        assert!(missing.contains(command), "{missing}");
    }
    // A passkey the host knows needs no code; an older Ghostship can't say.
    for page in [
        form(&HostPasskey::Ready, Some(false)),
        form(&HostPasskey::No, Some(true)),
        form(&HostPasskey::No, None),
    ] {
        assert!(!page.contains(words::HOST_CODE_NOT_YET), "{page}");
        assert!(page.contains("/admin/machines/codes"), "{page}");
    }
    assert!(form(&HostPasskey::No, Some(true)).contains(words::HOST_CODE_READY));
    assert!(!form(&HostPasskey::No, None).contains(words::HOST_CODE_READY));
}

/// What only looks is ticked with the host's code where the host says it
/// can, and only in its file elsewhere; the powerful ones never move (#628).
#[test]
fn the_hosts_code_changes_only_what_the_host_can_do() {
    let can = ["system_logs".to_string()];
    assert!(code_changes("system_logs", Some(&can)));
    assert!(!code_changes("sweep", Some(&can)));
    // An older Ghostship, or one that isn't connected.
    assert!(!code_changes("system_logs", None));
    assert!(code_changes("stats", None));
    let all: Vec<String> = ghostship_proto::ALLOW_WORDS
        .iter()
        .map(|word| (*word).to_string())
        .collect();
    for word in ghostship_proto::HOST_ONLY_WORDS {
        assert!(!code_changes(word, Some(&all)), "{word}");
    }
    for word in ghostship_proto::CODE_ONLY_WORDS {
        assert!(code_changes(word, Some(&all)), "{word}");
    }
}

/// "Add a host" starts on "Only look", and no ready-made choice has a word
/// only the host can set or one that needs more on the host (#629).
#[test]
fn the_ready_made_choices_tick_nothing_powerful() {
    let page = add_allow(&words::FIRST_ALLOW).into_string();
    let picked = |page: &str, id: &str| {
        page.split("<input")
            .any(|input| input.contains(&format!("id=\"{id}\"")) && input.contains("checked"))
    };
    assert!(picked(&page, "choice-look") && !picked(&page, "choice-each"));
    assert!(page.contains("allow-choice\" hidden"), "{page}");
    for word in words::CARE_ALLOW {
        assert!(!ghostship_proto::HOST_ONLY_WORDS.contains(&word), "{word}");
        assert!(
            is_editable(word) && words::allow_needs(word).is_none(),
            "{word}"
        );
        assert!(!picked(&page, &format!("new-{word}")), "{word}");
    }
    let care = [&words::FIRST_ALLOW[..], &words::CARE_ALLOW[..]].concat();
    assert!(picked(&add_allow(&care).into_string(), "choice-care"));
    assert!(picked(&add_allow(&["stats"]).into_string(), "choice-each"));
}
