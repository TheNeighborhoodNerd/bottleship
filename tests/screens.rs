//! Roadmap step 3 "done when": a sample screen works by keyboard alone and
//! with a screen reader, with large text and reduced motion, and its text is
//! ready for translation.
//!
//! A test can't listen to a screen reader, so these check the things screen
//! readers and keyboards rely on, in the page Bottleship really sends.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use bottleship::auth::{Auth, SecretKey};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tower::ServiceExt;

struct Answer {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: String,
}

async fn fetch_from(address: &str, path: &str) -> Answer {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::with_data_dir(dir.path().to_path_buf());
    let db = bottleship::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    let app: Router = router(AppState {
        backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
        mail: bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            std::sync::Arc::new(bottleship::mail::Mailbox::default()),
        ),
        jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
        plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits: bottleship::visits::Visits::new(),
        updates: bottleship::updates::Updates::new(db.clone()),
        icons: bottleship::icons::Icons::new(db.clone()),
        caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
        events: bottleship::events::Events::new(db.clone()),
        library: None,
        db: db.clone(),
        auth,
        home_networks: Vec::new().into(),
    });

    let mut request = Request::get(path).body(Body::empty()).unwrap();
    let peer: SocketAddr = address.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));

    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    Answer {
        status,
        headers,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

async fn fetch(path: &str) -> Answer {
    fetch_from("192.168.1.20:50000", path).await
}

const SAMPLE: &str = "/building-blocks";
const WITH_PROBLEMS: &str = "/building-blocks?check=1&site_name=+&description=";
const ALL_GOOD: &str = "/building-blocks?check=1&site_name=My+lab&colours=dark";

// Small helpers for reading the page. Bottleship writes its own HTML in one
// consistent style (double quotes, no spaces around `=`), so plain text
// search is enough.

/// Every opening tag called `name`, such as all `<input ...>` tags.
fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let opening = format!("<{name}");
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find(&opening) {
        let after = &rest[start + opening.len()..];
        if after.starts_with([' ', '>', '/']) {
            let end = after.find('>').unwrap();
            found.push(&rest[start..start + opening.len() + end + 1]);
        }
        rest = &rest[start + opening.len()..];
    }
    found
}

/// The value of `attribute` in one tag.
fn attribute<'a>(tag: &'a str, attribute: &str) -> Option<&'a str> {
    let key = format!(" {attribute}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

fn has_attribute(tag: &str, attribute: &str) -> bool {
    tag.contains(&format!(" {attribute}=\"")) || tag.contains(&format!(" {attribute}>"))
}

fn ids(html: &str) -> Vec<&str> {
    ["a", "div", "h2", "input", "main", "p", "span", "ul"]
        .iter()
        .flat_map(|name| tags(html, name))
        .filter_map(|tag| attribute(tag, "id"))
        .collect()
}

fn title(html: &str) -> &str {
    let start = html.find("<title>").unwrap() + "<title>".len();
    let end = html.find("</title>").unwrap();
    &html[start..end]
}

#[tokio::test]
async fn the_sample_page_opens() {
    for path in [SAMPLE, WITH_PROBLEMS, ALL_GOOD] {
        let answer = fetch(path).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert_eq!(
            answer.headers["content-type"], "text/html; charset=utf-8",
            "{path}"
        );
        assert!(answer.body.starts_with("<!DOCTYPE html>"), "{path}");
    }
}

#[tokio::test]
async fn the_page_says_its_language_and_direction() {
    let page = fetch(SAMPLE).await.body;
    let html = tags(&page, "html")[0];
    assert_eq!(attribute(html, "lang"), Some("en"));
    assert_eq!(attribute(html, "dir"), Some("ltr"));
}

#[tokio::test]
async fn the_page_has_one_main_heading_and_a_title() {
    let page = fetch(SAMPLE).await.body;
    assert_eq!(tags(&page, "h1").len(), 1);
    assert_eq!(title(&page), "Building blocks – Bottleship");
}

#[tokio::test]
async fn the_title_announces_problems_first() {
    let page = fetch(WITH_PROBLEMS).await.body;
    assert_eq!(title(&page), "Error: Building blocks – Bottleship");

    let page = fetch(ALL_GOOD).await.body;
    assert_eq!(title(&page), "Building blocks – Bottleship");
}

#[tokio::test]
async fn the_first_thing_a_keyboard_reaches_skips_to_the_content() {
    let page = fetch(SAMPLE).await.body;
    let first_link = tags(&page, "a")[0];
    let first_field = page.find("<input").unwrap();
    assert!(page.find(first_link).unwrap() < first_field);
    assert_eq!(attribute(first_link, "href"), Some("#main"));

    let main = tags(&page, "main")[0];
    assert_eq!(attribute(main, "id"), Some("main"));
    // Without this, some browsers move the view but not keyboard focus.
    assert_eq!(attribute(main, "tabindex"), Some("-1"));
}

#[tokio::test]
async fn every_field_has_a_label() {
    for path in [SAMPLE, WITH_PROBLEMS] {
        let page = fetch(path).await.body;
        let labels: Vec<&str> = tags(&page, "label")
            .into_iter()
            .filter_map(|label| attribute(label, "for"))
            .collect();
        let fields: Vec<&str> = tags(&page, "input")
            .into_iter()
            .filter(|input| attribute(input, "type") != Some("hidden"))
            .collect();
        assert!(
            fields.len() >= 5,
            "{path}: the sample shows every kind of field"
        );
        for field in fields {
            let id = attribute(field, "id").unwrap();
            assert_eq!(
                labels.iter().filter(|label| **label == id).count(),
                1,
                "{path}: {id} needs exactly one label"
            );
        }
    }
}

#[tokio::test]
async fn choices_are_grouped_under_a_question() {
    let page = fetch(SAMPLE).await.body;
    let fieldset = page.find("<fieldset").unwrap();
    let legend = page.find("<legend").unwrap();
    let first_radio = page.find("type=\"radio\"").unwrap();
    assert!(fieldset < legend && legend < first_radio);
    assert_eq!(tags(&page, "legend").len(), 1);
}

#[tokio::test]
async fn hints_and_problems_are_read_out_with_their_field() {
    let page = fetch(WITH_PROBLEMS).await.body;
    let known = ids(&page);
    let site_name = tags(&page, "input")
        .into_iter()
        .find(|input| attribute(input, "id") == Some("site_name"))
        .unwrap();

    assert_eq!(
        attribute(site_name, "aria-describedby"),
        Some("site_name-hint site_name-problem")
    );
    assert_eq!(attribute(site_name, "aria-invalid"), Some("true"));
    for input in tags(&page, "input") {
        if let Some(described_by) = attribute(input, "aria-describedby") {
            for id in described_by.split(' ') {
                assert!(known.contains(&id), "{id} is described but missing");
            }
        }
    }
    // The problem is said in words, not only by a red border.
    assert!(page.contains("Error: </span>Enter a site name"));
}

#[tokio::test]
async fn fields_without_problems_are_not_marked_invalid() {
    let page = fetch(SAMPLE).await.body;
    assert!(!page.contains("aria-invalid"));
    assert!(!page.contains("There is a problem"));
}

#[tokio::test]
async fn the_problem_list_links_to_each_field() {
    let page = fetch(WITH_PROBLEMS).await.body;
    let list = page.find("There is a problem").unwrap();
    let heading = page.find("<h1").unwrap();
    assert!(list < heading, "the list comes before everything else");

    let known = ids(&page);
    let links: Vec<&str> = tags(&page, "a")
        .into_iter()
        .filter_map(|link| attribute(link, "href"))
        .filter(|href| href.starts_with('#') && *href != "#main")
        .collect();
    assert_eq!(links, vec!["#site_name"]);
    for link in links {
        assert!(known.contains(&&link[1..]));
    }
}

#[tokio::test]
async fn what_was_typed_is_kept_when_there_are_problems() {
    let path = format!(
        "/building-blocks?check=1&site_name=My+lab&colours=dark&description={}",
        "x".repeat(161)
    );
    let page = fetch(&path).await.body;
    assert!(page.contains("value=\"My lab\""));
    assert!(page.contains("Short description must be 160 characters or fewer"));
    assert!(page.contains("value=\"dark\" checked"));
}

#[tokio::test]
async fn length_counts_letters_not_bytes() {
    // 60 accented letters take 120 bytes but are within the limit.
    let path = format!("/building-blocks?check=1&site_name={}", "%C3%A9".repeat(60));
    let page = fetch(&path).await.body;
    assert!(!page.contains("There is a problem"));
}

#[tokio::test]
async fn a_finished_form_says_so_in_words() {
    let page = fetch(ALL_GOOD).await.body;
    assert!(page.contains("Done:</strong> Your answers look fine."));
    assert!(page.contains("value=\"dark\" checked"));
}

#[tokio::test]
async fn typed_text_is_shown_never_run() {
    let path = "/building-blocks?check=1&site_name=%22%3E%3Cscript%3Ealert(1)%3C/script%3E";
    let page = fetch(path).await.body;
    assert!(!without_shell_script(&page).contains("<script"));
    assert!(page.contains("value=\"&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;\""));
}

#[tokio::test]
async fn an_unknown_choice_falls_back_to_the_default() {
    let page = fetch("/building-blocks?colours=%22onfocus%3D").await.body;
    assert!(page.contains("value=\"device\" checked"));
}

#[tokio::test]
async fn pages_have_no_scripts_and_no_inline_styles() {
    for path in [SAMPLE, WITH_PROBLEMS, ALL_GOOD] {
        let page = fetch(path).await.body;
        assert!(!without_shell_script(&page).contains("<script"), "{path}");
        assert!(!page.contains("<style"), "{path}");
        assert!(!page.contains(" style=\""), "{path}");
        assert!(!page.contains(" onclick="), "{path}");
    }
}

#[tokio::test]
async fn zooming_is_never_blocked() {
    let page = fetch(SAMPLE).await.body;
    let viewport = tags(&page, "meta")
        .into_iter()
        .find(|meta| attribute(meta, "name") == Some("viewport"))
        .unwrap();
    let content = attribute(viewport, "content").unwrap();
    assert!(!content.contains("user-scalable"));
    assert!(!content.contains("maximum-scale"));
}

#[tokio::test]
async fn the_browser_validation_popups_are_off() {
    // They are hard to hear with a screen reader and can't be translated
    // with the page; Bottleship's own problem list replaces them.
    let page = fetch(SAMPLE).await.body;
    assert!(has_attribute(tags(&page, "form")[0], "novalidate"));
}

#[tokio::test]
async fn every_answer_carries_the_browser_safety_rules() {
    let page = fetch(SAMPLE).await;
    let refused = fetch_from("203.0.113.9:50000", SAMPLE).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    for answer in [page, refused] {
        let policy = answer.headers["content-security-policy"].to_str().unwrap();
        assert!(policy.starts_with("default-src 'none';"));
        assert!(policy.contains("frame-ancestors 'none'"));
        // Only Bottleship's own script files: nothing from elsewhere, nothing
        // written into a page, no `eval`.
        assert!(policy.contains("script-src 'self';"));
        for loose in ["unsafe-inline", "unsafe-eval", "http:", "https:", "*"] {
            assert!(!policy.contains(loose), "{loose}");
        }
        assert_eq!(answer.headers["x-content-type-options"], "nosniff");
        assert_eq!(answer.headers["x-frame-options"], "DENY");
        assert_eq!(answer.headers["referrer-policy"], "same-origin");
    }
}

#[tokio::test]
async fn every_page_links_the_theme_and_the_theme_is_served() {
    let page = fetch("/setup").await;
    assert!(page.body.contains("/static/theme.css?v=1"), "{}", page.body);
    // No custom CSS uploaded, so none is linked.
    assert!(!page.body.contains("/static/custom.css"));
    for theme in bottleship::theme::builtin::all() {
        let answer = fetch(&format!("/static/theme.css?name={}", theme.key)).await;
        assert_eq!(answer.status, StatusCode::OK);
        assert_eq!(answer.headers["content-type"], "text/css; charset=utf-8");
        assert!(answer.body.contains("--background:"), "{}", theme.key);
    }
}

#[tokio::test]
async fn the_stylesheet_is_served() {
    let answer = fetch("/static/bottleship.css").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.headers["content-type"], "text/css; charset=utf-8");
    assert!(answer.body.contains(":focus-visible"));
}

#[test]
fn the_stylesheet_respects_the_visitors_settings() {
    let css = include_str!("../static/bottleship.css");
    // Reduced motion, dark mode and high-contrast modes are all handled.
    assert!(css.contains("@media (prefers-reduced-motion: reduce)"));
    // Dark mode lives in a two-sided theme's colours (see `theme.rs`);
    // Default is always dark.
    assert!(
        bottleship::web::theme::palette_css(bottleship::theme::builtin::get("paper").unwrap())
            .contains("@media (prefers-color-scheme: dark)")
    );
    assert!(
        bottleship::web::theme::palette_css(bottleship::theme::builtin::standard())
            .contains("color-scheme: dark;")
    );
    assert!(css.contains("@media (forced-colors: active)"));
    // Text sizes follow the browser's setting: no fixed pixel font sizes.
    for line in css.lines().filter(|line| line.contains("font-size")) {
        assert!(!line.contains("px"), "fixed text size: {line}");
    }
    // Focus is never hidden, except on `main`, which only the skip link
    // focuses and which would otherwise draw a ring round the whole page,
    // and the What's new window's title (#491), which only its script
    // focuses, so a screen reader starts there.
    let hidden: Vec<&str> = css
        .split('}')
        .filter(|rule| rule.contains("outline: none") || rule.contains("outline: 0;"))
        .map(|rule| {
            rule.rsplit("*/")
                .next()
                .unwrap_or("")
                .split('{')
                .next()
                .unwrap_or("")
                .trim()
        })
        .collect();
    assert_eq!(
        hidden,
        vec![
            "main:focus,\nmain:focus-visible",
            ".whats-new #whats-new-title:focus,\n.whats-new #whats-new-title:focus-visible"
        ]
    );
}

/// Screens name their words with `Text`, so words typed straight into a
/// screen would never be translated. This looks for quoted text in the
/// screens folder that reads like a phrase: anything with a capital letter
/// or a space. Attribute values (`"site_name"`, `"radio"`, `"/path"`) pass.
/// #463 (2026-12-03): the names on screen are Site (everything at one
/// domain), Page (anything read at the site's address) and Subdomain (an app
/// or uploaded HTML on its own address). "Website" is no longer one of them,
/// so it may not come back in the words Bottleship shows. Names in the code
/// (`Text::SubdomainKindWebsite`, routes) are outside the quotes and fine; the
/// tagline "The Website in a Bottle" is the brand, not a name for anything.
#[test]
fn screens_never_say_website() {
    let text = include_str!("../src/web/text.rs");
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        for words in quoted {
            if words.to_lowercase().contains("website") && words != "The Website in a Bottle" {
                found.push(format!("src/web/text.rs:{}: {words}", number + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "say Site, Page or Subdomain (#463):\n{}",
        found.join("\n")
    );
}

#[test]
fn screens_contain_no_words_typed_straight_in() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/web/pages");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        for (number, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for quoted in code.split('"').skip(1).step_by(2) {
                let looks_like_words =
                    quoted.contains(' ') || quoted.chars().any(char::is_uppercase);
                if looks_like_words {
                    found.push(format!("{}:{}: \"{quoted}\"", path.display(), number + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "use a Text instead:\n{}",
        found.join("\n")
    );
}

/// Bottleship's own script tag (`static/shell.js`, which only makes the top
/// bar's buttons instant). It is the one script a page may carry, so tests
/// that look for scripts written by a visitor take exactly this out first.
/// Any other `<script` still fails them.
fn without_shell_script(html: &str) -> String {
    html.replacen("<script src=\"/static/shell.js\" defer></script>", "", 1)
}
