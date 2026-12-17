use super::*;
use crate::web::form::FormAnswers;

fn event(action: &str, name: &str) -> EngineEvent {
    EngineEvent {
        at_ns: 1_765_000_000 * NS,
        kind: EventKind::Container,
        action: action.into(),
        name: name.into(),
        image: "nginx:1".into(),
    }
}

#[test]
fn the_address_picks_kind_and_search() {
    let shown = Shown::from_query(&FormAnswers::parse("kind=image&q=Pull"));
    assert_eq!(shown.kind, Some(EventKind::Image));
    assert_eq!(shown.search, "pull");
    let all = Shown::from_query(&FormAnswers::parse("kind=other"));
    assert_eq!(all.kind, None);
    assert!(shown.fits(&event("pull", "x")));
    assert!(!shown.fits(&event("start", "web")));
}

#[test]
fn events_page_fits_pages() {
    // The page and the script get the same words, as text.
    let json = event_json(&event("die", "<web>"));
    assert_eq!(json["name"], "<web>");
    assert_eq!(json["kind"], words::EVENTS_CONTAINER);
    assert_eq!(json["time"].as_str().map(str::len), Some(19));
    let page = row(&event("die", "<web>")).into_string();
    assert!(page.contains("&lt;web&gt;"));
}

#[test]
fn events_need_their_word() {
    assert_eq!(ghostship_proto::events::WORD, "events");
    assert!(ghostship_proto::ALLOW_WORDS.contains(&"events"));
}
