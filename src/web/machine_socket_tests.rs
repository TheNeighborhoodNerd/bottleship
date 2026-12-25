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
    };
    let said = |facts: &SocketFacts, machine: &mut Machine| {
        machine.containers_problem = Some(with_facts(
            REFUSED,
            facts,
            " (the container list couldn't be read: denied)",
        ));
        containers_notice(&ui, machine, false, true).into_string()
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
    let kept = containers_notice(&ui, &machine, false, true).into_string();
    assert!(kept.contains("<table") && kept.contains("srw-rw----"));
    assert!(kept.contains("Only root and the group podman may open it"));
    assert!(!kept.contains("[socket"));
    // A password-only admin: the sentence and the one fix, none of the facts, from either column.
    let plain = containers_notice(&ui, &machine, false, false).into_string();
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
    let inline = containers_notice(&ui, &machine, false, false).into_string();
    assert!(
        !inline.contains("<table")
            && !inline.contains("/run/podman/podman.sock")
            && !inline.contains("[socket")
    );
    let inline_two = containers_notice(&ui, &machine, false, true).into_string();
    assert!(inline_two.contains("<table"));
    // Wording from an older Ghostship (no facts): the reason and the fold, as before.
    machine.containers_problem = Some(format!("{} (it said no)", EARLIER[0]));
    let older = containers_notice(&ui, &machine, false, true).into_string();
    assert!(older.contains(EARLIER[0]) && !older.contains("<table"));
}
