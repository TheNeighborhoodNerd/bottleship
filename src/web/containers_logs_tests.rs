use super::*;

fn pick(word: &str) -> Pick {
    let (machine, name) = word.split_once('~').unwrap_or_default();
    Pick {
        machine: machine.to_string(),
        name: name.to_string(),
    }
}

fn asked(host: Option<&str>) -> Asked {
    Asked {
        host: host.map(str::to_string),
        panes: Vec::new(),
        stack: None,
        level: "",
        ask: LogsAsk::parse(&Default::default()),
    }
}

#[test]
fn a_pick_is_a_host_and_a_container() {
    assert_eq!(Pick::parse("machine-1~web"), Some(pick("machine-1~web")));
    let one = pick("machine-1~web");
    assert_eq!(
        (one.machine.as_str(), one.name.as_str()),
        ("machine-1", "web")
    );
    assert_eq!(one.word(), "machine-1~web");
    for bad in ["", "web", "~web", "machine-1~"] {
        assert_eq!(Pick::parse(bad), None, "{bad}");
    }
}

fn with_panes(host: Option<&str>, words: &[&str]) -> Asked {
    let mut asked = asked(host);
    asked.panes = words.iter().map(|word| pick(word)).collect();
    asked
}

#[test]
fn an_address_names_up_to_four_logs_once_each() {
    let words = |panes: Vec<Pick>| panes.iter().map(Pick::word).collect::<Vec<_>>();
    assert_eq!(words(panes_asked("", "m1~web", "")), ["m1~web"]);
    assert_eq!(
        words(panes_asked("", "m1~web", "m1~db,m2~cache")),
        ["m1~web", "m1~db", "m2~cache"]
    );
    // An old address's pin was drawn first, the open one second.
    assert_eq!(
        words(panes_asked("m2~db", "m1~web", "")),
        ["m2~db", "m1~web"]
    );
    // Twice is once; five is four; nonsense is left out.
    assert_eq!(
        words(panes_asked("", "m1~a", "m1~a,m1~b,nonsense,m1~c,m1~d,m1~e")),
        ["m1~a", "m1~b", "m1~c", "m1~d"]
    );
    assert!(panes_asked("", "", "").is_empty());
}

#[test]
fn links_keep_the_host_the_logs_and_the_level() {
    let mut asked = with_panes(Some("m1"), &["m1~web", "m2~db"]);
    assert!(
        asked
            .link(&[], None)
            .starts_with("/containers/logs?host=m1")
    );
    asked.level = "error";
    let both = asked.link(&asked.panes, None);
    for part in ["host=m1", "c=m1~web", "with=m2~db", "level=error"] {
        let part = part.replace('~', &percent_encode("~"));
        assert!(both.contains(&part), "{part} in {both}");
    }
    assert!(!both.contains("pin="), "{both}");
}

#[test]
fn the_base_address_has_the_logs_and_level_but_none_of_the_choices() {
    let mut asked = with_panes(Some("m1"), &["m1~web", "m2~db"]);
    asked.level = "warn";
    asked.ask.search = "disk".to_string();
    let base = asked.base(&asked.panes, None);
    for part in ["host=m1", "level=warn"] {
        assert!(base.contains(part), "{part} in {base}");
    }
    assert!(!base.contains("search="), "{base}");
    assert!(!base.contains("window="), "{base}");
    // Never an address with nothing after the question mark: the chart and the
    // window steps add `&…` to it.
    let none = with_panes(None, &[]);
    assert!(none.base(&[], None).contains("?set=1"));
}

#[test]
fn a_name_takes_the_last_place_and_a_plus_adds_beside() {
    let asked = with_panes(None, &["m1~a", "m1~b"]);
    let word = |panes: Vec<Pick>| panes.iter().map(Pick::word).collect::<Vec<_>>();
    // A click replaces the last log; one already there changes nothing.
    assert_eq!(word(asked.showing(&pick("m1~c"))), ["m1~a", "m1~c"]);
    assert_eq!(word(asked.showing(&pick("m1~a"))), ["m1~a", "m1~b"]);
    // The plus adds beside, up to four, then takes the last place.
    assert_eq!(word(asked.beside(&pick("m1~c"))), ["m1~a", "m1~b", "m1~c"]);
    let full = with_panes(None, &["m1~a", "m1~b", "m1~c", "m1~d"]);
    assert_eq!(
        word(full.beside(&pick("m1~e"))),
        ["m1~a", "m1~b", "m1~c", "m1~e"]
    );
    assert_eq!(word(full.beside(&pick("m1~b"))).len(), 4);
    // Closing one leaves the rest in order.
    assert_eq!(word(full.without(&pick("m1~b"))), ["m1~a", "m1~c", "m1~d"]);
    // After a stack read as one, a name shows alone.
    let mut stacked = with_panes(None, &["m1~a", "m1~b"]);
    stacked.stack = Some(pick("m1~shop"));
    assert_eq!(word(stacked.showing(&pick("m1~c"))), ["m1~c"]);
}

#[test]
fn a_changed_look_is_the_browsers_own_and_never_in_a_link() {
    let mut asked = with_panes(None, &["m1~web"]);
    let link = asked.link(&asked.panes, None);
    asked.ask.times = false;
    asked.ask.compact = true;
    assert_eq!(asked.link(&asked.panes, None), link);
    assert!(
        !link.contains("set=1") && !link.contains("times="),
        "{link}"
    );
}

#[test]
fn the_display_menus_looks_are_classes_on_the_lines() {
    let mut asked = with_panes(None, &["m1~web"]);
    assert_eq!(
        list_class(&asked),
        "log-lines log-lines-wrap lr-no-streams",
        "the defaults"
    );
    asked.ask.times = false;
    asked.ask.labels = true;
    asked.ask.highlight = false;
    asked.ask.compact = true;
    asked.ask.size = 2;
    assert_eq!(
        list_class(&asked),
        "log-lines log-lines-wrap log-lines-no-times lr-plain lr-compact lr-size-l"
    );
}

#[test]
fn the_download_asks_for_the_search_and_the_window_on_screen() {
    let mut asked = with_panes(None, &["m1~web"]);
    asked.ask.search = "timeout".to_string();
    asked.ask.window = Some(Window::Hour);
    let address = download_address(&asked, &pick("m1~web"));
    assert!(
        address.starts_with(MACHINES_CONTAINER_LOGS_TXT),
        "{address}"
    );
    for part in ["id=m1", "name=web", "search=timeout", "window=1h"] {
        assert!(address.contains(part), "{part} in {address}");
    }
}

fn labelled(name: &str, group: Option<&str>) -> ghostship_proto::Container {
    ghostship_proto::Container {
        oom_killed: false,
        pod: None,
        protected: false,
        labels: group
            .map(|group| vec![("group".to_string(), group.to_string())])
            .unwrap_or_default(),
        name: name.to_string(),
        image: String::new(),
        state: "running".to_string(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
    }
}

#[test]
fn a_label_group_is_a_group_but_one_named_like_a_project_keeps_the_projects_title() {
    let list = [
        labelled("a", Some("media")),
        labelled("b", Some("media")),
        labelled("c", Some("web")),
        labelled("d", None),
        labelled("e", Some("web")),
    ];
    // "web" is also a compose project here: its containers join it, and it stays a stack.
    let mut stacks = BTreeMap::from([("e".to_string(), "web".to_string())]);
    let groups = add_label_groups(&list, &mut stacks);
    assert_eq!(groups, HashSet::from(["media".to_string()]));
    assert_eq!(stacks.get("a").map(String::as_str), Some("media"));
    assert_eq!(
        stacks.get("c").map(String::as_str),
        Some("web"),
        "joins the project"
    );
    assert!(!stacks.contains_key("d"), "no label, no group");
    // A container already in a project never moves to its label's group.
    let mut stacks = BTreeMap::from([("a".to_string(), "proj".to_string())]);
    add_label_groups(&list, &mut stacks);
    assert_eq!(stacks.get("a").map(String::as_str), Some("proj"));
}

fn line(at: i64) -> ghostship_proto::LogLine {
    ghostship_proto::LogLine {
        at_ns: at,
        error_stream: false,
        text: String::new(),
    }
}

#[test]
fn a_quiet_logs_lines_cut_from_the_view_are_asked_for_not_lost() {
    // The busy log fills the view; the quiet one's four lines are all older than the cut.
    let busy: Vec<_> = (1000..1200).map(line).collect();
    let quiet: Vec<_> = (10..14).map(line).collect();
    let per = vec![busy, quiet];
    let (before, more) = older_marks(&per, Some(1000));
    assert_eq!(
        before,
        vec![1000, 14],
        "asks from after its newest, all of it is older"
    );
    assert_eq!(more, vec![true, true]);
    // Nothing cut: its own oldest, and nothing more when it did not fill a page.
    let (before, more) = older_marks(&per, None);
    assert_eq!(before, vec![1000, 10]);
    assert_eq!(more, vec![true, false]);
    // A log with nothing at all has nothing to ask.
    assert_eq!(older_marks(&[Vec::new()], Some(5)), (vec![0], vec![false]));
}
