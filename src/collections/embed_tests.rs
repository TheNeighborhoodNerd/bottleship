#![allow(clippy::unwrap_used)]
use super::*;
use crate::access::Access;
use crate::collections::{CollectionId, Field};

fn table() -> Collection {
    let field = |key: &str, kind| Field {
        key: key.into(),
        label: key.into(),
        kind,
        options: Vec::new(),
        required: false,
    };
    Collection {
        id: CollectionId::new(1),
        slug: "events".into(),
        name: "Events".into(),
        shape: None,
        currency: "$".into(),
        access: Access::Everyone,
        editors: Access::Admins,
        version: 1,
        made_at: 0,
        fields: vec![
            field("name", FieldKind::Text),
            field("start", FieldKind::Date),
            field("cost", FieldKind::Money),
        ],
    }
}

#[test]
fn words_and_attributes_read_the_same_way() {
    let line = Spec::from_words("chart bar label=name value=cost bogus x=y");
    assert_eq!((line.view, line.shape), (View::Chart, Shape::Bar));
    assert_eq!(line.label.as_deref(), Some("name"));
    assert_eq!(line.value.as_deref(), Some("cost"));
    let tag = Spec::from_attributes(&[
        ("table".into(), "events".into()),
        ("view".into(), "calendar".into()),
        ("from".into(), "start".into()),
        ("onclick".into(), "alert(1)".into()),
    ]);
    assert_eq!(
        (tag.view, tag.from.as_deref()),
        (View::Calendar, Some("start"))
    );
    assert_eq!(Spec::from_words("").view, View::List);
    // The end of an event: three names for it, and it must be a date field too.
    for words in [
        "calendar until=start",
        "calendar end=start",
        "calendar to=start",
    ] {
        assert_eq!(
            Spec::from_words(words).until.as_deref(),
            Some("start"),
            "{words}"
        );
    }
    assert_eq!(
        Spec::from_words("calendar until=cost").problem(&table()),
        Some(Problem::NoSuchField)
    );
    assert_ne!(
        Spec::from_words("calendar until=start").key(),
        Spec::from_words("calendar").key()
    );
    // Options are checked against the table.
    assert_eq!(tag.problem(&table()), None);
    assert_eq!(
        Spec::from_words("calendar from=cost").problem(&table()),
        Some(Problem::NoSuchField)
    );
    assert_eq!(
        Spec::from_words("chart value=name").problem(&table()),
        Some(Problem::NoSuchField)
    );
}

static TABLE: std::sync::LazyLock<Collection> = std::sync::LazyLock::new(table);

fn draw_with(html: &str, found: fn(&str) -> Found<'static>) -> String {
    fill_tags(html, &found, &|found, spec| match found {
        Found::Open(collection, rows) => {
            format!("[{} {} {}]", collection.slug, spec.view.key(), rows.len())
        }
        Found::Closed | Found::Missing => EMPTY.to_string(),
    })
}

fn open(_: &str) -> Found<'static> {
    Found::Open(&TABLE, &[])
}

#[test]
fn the_tag_is_replaced_and_the_rest_comes_through_byte_for_byte() {
    let page = "<!DOCTYPE html>\n<html><body  class='a'>\n<h1>Hi &amp; bye</h1>\n<bottleship-block table=\"events\" view=\"calendar\"></bottleship-block>\n<p>after</p></body></html>\n";
    let out = draw_with(page, open);
    assert_eq!(
        out,
        "<!DOCTYPE html>\n<html><body  class='a'>\n<h1>Hi &amp; bye</h1>\n[events calendar 0]\n<p>after</p></body></html>\n"
    );
    // No tags: unchanged.
    assert_eq!(draw_with("<p>x</p>", open), "<p>x</p>");
    // A self-closing or unclosed tag, upper case and single quotes.
    assert_eq!(
        draw_with("a<BOTTLESHIP-BLOCK TABLE='events'/>b", open),
        "a[events list 0]b"
    );
}

#[test]
fn a_table_not_open_to_everyone_is_an_empty_element() {
    let out = draw_with(
        "<bottleship-block table=\"secret\" view=\"list\"></bottleship-block>",
        |_| Found::Closed,
    );
    assert_eq!(out, EMPTY);
    let out = draw_with(
        "<bottleship-block table=\"nope\"></bottleship-block>",
        |_| Found::Missing,
    );
    assert_eq!(out, EMPTY);
    // No table named at all.
    assert_eq!(draw_with("<bottleship-block view=\"list\">", open), EMPTY);
}

#[test]
fn a_tag_in_a_comment_script_or_style_is_left_alone() {
    let page = "<!-- <bottleship-block table=\"events\"> --><script>var s = '<bottleship-block table=\"events\">';</script><style>/* <bottleship-block table=\"events\"> */</style><SCRIPT>x</SCRIPT><bottleship-block table=\"events\">";
    let out = draw_with(page, open);
    assert_eq!(out.matches("[events list 0]").count(), 1, "{out}");
    assert!(out.starts_with("<!-- <bottleship-block"), "{out}");
    assert!(out.contains("<script>var s = '<bottleship-block"), "{out}");
}

#[test]
fn only_the_first_twenty_tags_are_drawn() {
    let page = "<bottleship-block table=\"events\"></bottleship-block>".repeat(25);
    let out = draw_with(&page, open);
    assert_eq!(out.matches("[events list 0]").count(), MOST_TAGS);
    assert_eq!(out.matches(EMPTY).count(), 5);
    assert_eq!(tag_slugs(&page), ["events"]);
}

#[test]
fn a_tag_that_never_closes_is_left_as_text() {
    let page = "<p>a</p><bottleship-block table=\"events\" view=\"list";
    assert_eq!(draw_with(page, open), page);
}

#[test]
fn the_lines_to_paste_match_what_the_table_can_show() {
    let lines = copy_lines(&table());
    let views: Vec<View> = lines.iter().map(|(view, _, _)| *view).collect();
    assert_eq!(
        views,
        [View::List, View::Cards, View::Calendar, View::Chart]
    );
    assert_eq!(lines[0].1, "{{block events}}");
    assert_eq!(lines[2].1, "{{block events calendar}}");
    assert_eq!(
        lines[1].2,
        "<bottleship-block table=\"events\" view=\"cards\"></bottleship-block>"
    );
    // What it gives back reads as the same view.
    assert_eq!(Spec::from_words("calendar").view, View::Calendar);
    let mut no_dates = table();
    no_dates
        .fields
        .retain(|field| field.kind != FieldKind::Date);
    assert!(
        copy_lines(&no_dates)
            .iter()
            .all(|(view, _, _)| *view != View::Calendar)
    );
}

#[test]
fn the_site_stylesheet_has_the_embed_rules() {
    let site = include_str!("../../static/bottleship.css");
    assert!(site.contains(include_str!("../../static/embed.css")));
}

#[test]
fn a_page_full_of_scripts_is_read_in_a_blink() {
    // The biggest page that is filled in is 2 MB. Reading past each script
    // must not copy the rest of the page every time.
    let mut html = "<script></script>".repeat(120_000);
    html.push_str("<bottleship-block table=\"events\" view=\"list\"></bottleship-block>");
    let started = std::time::Instant::now();
    let found = tag_slugs(&html);
    assert_eq!(found, vec!["events".to_string()]);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_page_of_tags_without_an_end_is_read_in_a_blink() {
    // 2 MB of `<bottleship-block ` with no `>` anywhere: each start used to be
    // read to the end of the page, over and over. A good tag after it is lost
    // (a page like that has no good tags), but reading it twice per request
    // takes no time.
    let mut html = "<bottleship-block ".repeat(110_000);
    html.push_str("<bottleship-block table=\"events\" view=\"list\"></bottleship-block>");
    let started = std::time::Instant::now();
    let found = tag_slugs(&html);
    let out = draw_with(&html, open);
    assert!(found.is_empty(), "{found:?}");
    assert!(out == html, "the page comes through as it was");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_tag_with_a_long_quoted_value_and_no_end_is_no_tag() {
    // The quote opens and never closes on a page of other quotes: each start
    // must not look to the end of the page for its closing quote.
    let mut html = String::new();
    for _ in 0..30_000 {
        html.push_str("<bottleship-block a=\"");
    }
    html.push_str("\"><bottleship-block table=\"events\"></bottleship-block>");
    let started = std::time::Instant::now();
    let _ = tag_slugs(&html);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn a_tag_longer_than_the_most_is_no_tag_but_the_next_one_is() {
    let long = format!(
        "<bottleship-block table=\"events\" x=\"{}\"></bottleship-block>",
        "a".repeat(LONGEST_TAG)
    );
    let page = format!("{long}<bottleship-block table=\"events\"></bottleship-block>");
    let out = draw_with(&page, open);
    assert_eq!(out.matches("[events list 0]").count(), 1, "{}", out.len());
    assert!(out.starts_with("<bottleship-block table=\"events\" x=\"aaa"));
}

#[test]
fn a_page_may_only_grow_so_far_through_the_tables_drawn_into_it() {
    let page = "<bottleship-block table=\"events\"></bottleship-block>".repeat(MOST_TAGS);
    let big = |found: &Found, _: &Spec| match found {
        Found::Open(..) => "x".repeat(MOST_DRAWN_BYTES / 4),
        _ => EMPTY.to_string(),
    };
    let out = fill_tags(&page, &open, &big);
    // Five tables reach the limit; the rest are empty elements.
    let drawn = out.matches('x').count() / (MOST_DRAWN_BYTES / 4);
    assert_eq!(drawn, 5, "{drawn}");
    assert_eq!(out.matches(EMPTY).count(), MOST_TAGS - 5);
}
