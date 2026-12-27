use super::*;
use crate::machines::limits::Limits;

#[test]
fn a_hosts_state_stands_once_in_its_column_or_else_beside_its_name() {
    let machine = Machine {
        id: "m1".into(),
        name: "media".into(),
        paired: true,
        hostname: "media".into(),
        version: "1".into(),
        os: "linux".into(),
        arch: "x86_64".into(),
        allowed: Vec::new(),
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
    };
    let page = |column: Column| {
        let row = Row {
            machine: &machine,
            reading: None,
            state: State::Offline,
            limits: Limits::standard(),
            services: None,
        };
        let view = View {
            cols: Some(vec![column.key().to_string()]),
            ..View::default()
        };
        machines_table(vec![row], &view, |_| String::new(), false, html! {}, None).into_string()
    };
    // The dot's title and the filter say the words too, so look for the two places.
    let cell = format!("<td>{}</td>", words::STATE_OFFLINE);
    let beside = format!("<span class=\"hint\">{}</span>", words::STATE_OFFLINE);

    let shown = page(Column::State);
    assert_eq!(shown.matches(&cell).count(), 1, "{shown}");
    assert!(!shown.contains(&beside), "{shown}");

    let hidden = page(Column::Cpu);
    assert_eq!(hidden.matches(&beside).count(), 1, "{hidden}");
    assert!(!hidden.contains(&cell), "{hidden}");
}
