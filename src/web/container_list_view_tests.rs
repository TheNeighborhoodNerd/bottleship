use super::*;

fn machine(features: &[&str], allowed: &[&str]) -> Machine {
    Machine {
        id: "machine-list".into(),
        name: "box".into(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: allowed.iter().map(|word| (*word).to_string()).collect(),
        made_at: 0,
        paired_at: Some(0),
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: features.iter().map(|word| (*word).to_string()).collect(),
    }
}

fn container() -> ghostship_proto::Container {
    ghostship_proto::Container {
        name: "web".into(),
        image: "nginx:1".into(),
        state: "running".into(),
        status: String::new(),
        health: None,
        ports: Vec::new(),
        protected: false,
        labels: Vec::new(),
    }
}

fn words_of(links: &[(&'static str, String)]) -> Vec<&'static str> {
    links.iter().map(|(word, _)| *word).collect()
}

#[test]
fn quick_links_follow_allow_words() {
    let web = container();
    let plain = quick_links(&machine(&[], &["containers"]), &web);
    assert_eq!(words_of(&plain), vec![words::QUICK_DETAILS]);
    let more = quick_links(&machine(&[], &["containers", "stats", "logs"]), &web);
    assert_eq!(
        words_of(&more),
        vec![words::QUICK_DETAILS, words::QUICK_STATS, words::QUICK_LOGS]
    );
    let console = ghostship_proto::terminal::FEATURE_CONSOLE;
    let all = quick_links(
        &machine(&[console], &["containers", "stats", "logs", "console"]),
        &web,
    );
    assert_eq!(words_of(&all).last(), Some(&words::QUICK_CONSOLE));
    // Each goes to that container's own tab.
    assert!(more[2].1.contains("name=web") && more[2].1.contains("tab=logs"));
}

#[test]
fn page_size_kept_in_the_address() {
    let view = View::from_query(&FormAnswers::parse("per=25&page=2"));
    assert_eq!((view.per, view.page), (25, 2));
    assert_eq!(view.query(), "&per=25");
    // An odd size is the usual one, and isn't written.
    let odd = View::from_query(&FormAnswers::parse("per=7"));
    assert_eq!(odd.per, DEFAULT_PER);
    assert_eq!(odd.query(), "");
    // The facts chosen travel too.
    let facts = View::from_query(&FormAnswers::parse(
        "facts=set&fact=image&fact=ports&per=10",
    ));
    assert!(facts.shows(Fact::Image) && !facts.shows(Fact::Status));
    assert_eq!(facts.query(), "&per=10&facts=set&fact=image&fact=ports");
    assert_eq!(
        View::from_query(&FormAnswers::parse(&facts.query()[1..])),
        View { page: 1, ..facts }
    );
}

#[test]
fn pages_stay_in_range() {
    let items: Vec<usize> = (0..23).collect();
    let view = View {
        per: 10,
        page: 9,
        facts: Vec::new(),
    };
    let (shown, page, pages) = view.slice(&items);
    assert_eq!((shown.len(), page, pages), (3, 3, 3));
    let none: Vec<usize> = Vec::new();
    assert_eq!(View::default().slice(&none).2, 1);
}
