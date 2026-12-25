//! Edge warnings (step 28, `s49`): requests that tried to get around the
//! owner's Caddy, on the Settings overview (only those not yet seen) and in
//! full on the Caddy page. Calm words, no countdowns: Bottleship already
//! refused them.

use maud::{Markup, html};

use crate::caddy::edge::{EdgeEvent, EdgeKind};
use crate::caddy::self_test::{Check, Line, Report, Verdict};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin::look_line;
use crate::web::pages::common::ADMIN_CADDY;
use crate::web::pages::common::{
    ADMIN_CADDY_EDGE_PLACE, ADMIN_CADDY_EDGE_SEEN, ADMIN_CADDY_FRONT_PROXY, ADMIN_CADDY_SELF_TEST,
    ADMIN_CADDY_SELF_TEST_PLACE, answer, is_owner, owner_only, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{Ui, labelled_value, secondary_button, submit_button};
use crate::web::{Posted, now};

fn words(kind: EdgeKind) -> (Text, Text) {
    match kind {
        EdgeKind::NotThroughCaddy => (Text::EdgeNotThroughCaddy, Text::EdgeNotThroughCaddyAdvice),
        EdgeKind::KeyFromOutside => (Text::EdgeKeyFromOutside, Text::EdgeKeyFromOutsideAdvice),
        EdgeKind::BrokenHeaders => (Text::EdgeBrokenHeaders, Text::EdgeBrokenHeadersAdvice),
        EdgeKind::ProxyBeforeCaddy => {
            (Text::EdgeProxyBeforeCaddy, Text::EdgeProxyBeforeCaddyAdvice)
        }
        EdgeKind::ProxyAtHome => (Text::EdgeProxyAtHome, Text::EdgeProxyAtHomeAdvice),
        EdgeKind::OutsideAtHome => (Text::EdgeOutsideAtHome, Text::EdgeOutsideAtHomeAdvice),
        EdgeKind::PublicNameAtHome => {
            (Text::EdgePublicNameAtHome, Text::EdgePublicNameAtHomeAdvice)
        }
    }
}

fn one(ui: &Ui, event: &EdgeEvent, advice: bool) -> Markup {
    let (said, what_to_do) = words(event.kind);
    let last = crate::web::clock::Moment::in_zone(event.last_at, &ui.time_zone);
    let first = crate::web::clock::Moment::in_zone(event.first_at, &ui.time_zone);
    html! {
        li.edge-event {
            p { strong { (ui.t(said)) } }
            (labelled_value(ui, Text::EdgeFromLabel, &event.address))
            (labelled_value(ui, Text::EdgeLastLabel, &last.shown))
            @if event.count > 1 {
                (labelled_value(ui, Text::EdgeFirstLabel, &first.shown))
            }
            (labelled_value(ui, Text::EdgeTimesLabel, &event.count.to_string()))
            @if event.seen {
                p.hint { (ui.t(Text::EdgeSeenBadge)) }
            }
            @if advice {
                p { (ui.t(what_to_do)) }
            }
        }
    }
}

fn mark_seen_form(ui: &Ui) -> Markup {
    html! {
        form method="post" action=(ADMIN_CADDY_EDGE_SEEN) {
            (secondary_button(ui, Text::EdgeMarkSeenButton, None))
        }
    }
}

/// The Settings overview's line: how many addresses have warnings not yet
/// seen, and where to read them. Nothing when there are none.
pub fn overview_line(ui: &Ui, events: &[EdgeEvent], can_mark_seen: bool) -> Option<Markup> {
    let addresses: std::collections::HashSet<&str> = events
        .iter()
        .filter(|event| !event.seen)
        .map(|event| event.address.as_str())
        .collect();
    let count = i64::try_from(addresses.len()).unwrap_or(i64::MAX);
    (!addresses.is_empty()).then(|| {
        look_line(
            ui,
            Some("edge-notice"),
            html! { (ui.t(Text::EdgeNoticeHeading { count })) (' ') (ui.t(Text::EdgeNoticeIntro)) },
            html! {
                a href=(ADMIN_CADDY_EDGE_PLACE) { (ui.t(Text::EdgeSeeAllLink)) }
                @if can_mark_seen { (mark_seen_form(ui)) }
            },
            None,
        )
    })
}

/// The Caddy page's section: every warning kept, and the "proxy in front
/// on purpose" switch.
pub fn caddy_section(
    ui: &Ui,
    events: &[EdgeEvent],
    front_proxy_expected: bool,
    can_change: bool,
) -> Markup {
    crate::web::ui::section(
        ui,
        "edge-heading",
        Text::EdgeSectionHeading,
        Some(html! { (ui.t(Text::EdgeSectionIntro)) }),
        html! {
            @if events.is_empty() {
                p { (ui.t(Text::EdgeNoneYet)) }
            } @else {
                ul.edge-events {
                    @for event in events {
                        (one(ui, event, true))
                    }
                }
                @if can_change && events.iter().any(|event| !event.seen) {
                    (mark_seen_form(ui))
                }
            }
            @if can_change {
                form method="post" action=(ADMIN_CADDY_FRONT_PROXY) {
                    div.choice {
                        input type="checkbox" id="front_proxy" name="front_proxy" value="1"
                            aria-describedby="front_proxy-hint" checked[front_proxy_expected];
                        label for="front_proxy" { (ui.t(Text::EdgeFrontProxyLabel)) }
                    }
                    p.hint #front_proxy-hint { (ui.t(Text::EdgeFrontProxyHint)) }
                    (submit_button(ui, Text::EdgeFrontProxySave))
                }
            }
        },
    )
}

/// `POST /admin/caddy/edge-seen`.
pub async fn mark_seen(
    who: crate::auth::TwoStepAdminSession,
    posted: Posted,
) -> axum::response::Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let context = posted.context;
    match context
        .state
        .caddy
        .mark_edge_seen(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(ADMIN_CADDY_EDGE_PLACE),
    }
}

/// `POST /admin/caddy/front-proxy`.
pub async fn save_front_proxy(
    who: crate::auth::TwoStepAdminSession,
    Confirmed(posted): Confirmed,
) -> axum::response::Response {
    // The proxy is the Admin's front door: changing it is the Admin's
    // (#209).
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_CADDY);
    }
    let Posted { context, answers } = posted;
    let on = answer(&answers, "front_proxy") == "1";
    match context
        .state
        .caddy
        .set_front_proxy_expected(&who, on, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(ADMIN_CADDY_EDGE_PLACE),
    }
}

fn line_words(line: &Line) -> Text {
    match (line.check, line.verdict) {
        (_, Verdict::NoAnswer) => Text::SelfTestNoAnswer,
        (_, Verdict::CaddyUnreachable) => Text::SelfTestCaddyUnreachable,
        (Check::ThroughCaddy, Verdict::Passed) => Text::SelfTestThroughCaddyPassed,
        (Check::ThroughCaddy, Verdict::NeverArrived) => Text::SelfTestThroughCaddyNever,
        (Check::ThroughCaddy, _) => Text::SelfTestThroughCaddyForged,
        (Check::AppShut, Verdict::Passed) => Text::SelfTestAppShutPassed,
        (Check::AppShut, _) => Text::SelfTestAppOpen,
        (Check::Answers, _) => Text::SelfTestAnswersPassed,
        (Check::CaddySetup, Verdict::Passed) => Text::SelfTestSetupPassed,
        (Check::CaddySetup, _) => Text::SelfTestSetupChanged,
        (Check::TraefikSetup, Verdict::Passed) => Text::SelfTestTraefikPassed,
        (Check::TraefikSetup, Verdict::OtherRouter) => Text::SelfTestTraefikOther,
        (Check::TraefikSetup, Verdict::BelievesVisitors) => Text::SelfTestTraefikBelieves,
        (Check::TraefikSetup, Verdict::TraefikUnreachable) => Text::SelfTestTraefikUnreachable,
        (Check::TraefikSetup, _) => Text::SelfTestTraefikChanged,
    }
}

/// The Caddy page's self-test section.
pub fn self_test_section(
    ui: &Ui,
    report: Option<&Report>,
    online: bool,
    can_change: bool,
) -> Markup {
    crate::web::ui::section(
        ui,
        "self-test-heading",
        Text::SelfTestHeading,
        Some(html! { (ui.t(Text::SelfTestIntro)) }),
        html! {
            @match report {
                None => p { (ui.t(Text::SelfTestNever)) },
                Some(report) => {
                    @let when = crate::web::clock::Moment::in_zone(report.at, &ui.time_zone);
                    (labelled_value(ui, Text::SelfTestLastRun, &when.shown))
                    @if report.failed() {
                        p { strong { (ui.t(Text::SelfTestSomeFailed)) } }
                    } @else {
                        p { (ui.t(Text::SelfTestAllPassed)) }
                    }
                    ul.self-tests {
                        @for line in &report.lines {
                            li class=(if line.verdict == Verdict::Passed { "self-test-passed" } else { "self-test-failed" }) {
                                p {
                                    strong {
                                        @if line.subject.is_empty() {
                                            (ui.t(Text::SelfTestCaddySetupLabel))
                                        } @else {
                                            (line.subject)
                                        }
                                    }
                                }
                                p { (ui.t(line_words(line))) }
                                @if !line.detail.is_empty() {
                                    (labelled_value(ui, Text::SelfTestDetailLabel, &line.detail))
                                }
                            }
                        }
                    }
                }
            }
            @if can_change {
                @if online {
                    form method="post" action=(ADMIN_CADDY_SELF_TEST) {
                        (secondary_button(ui, Text::SelfTestRunButton, None))
                    }
                } @else {
                    p.hint { (ui.t(Text::SelfTestNotOnline)) }
                }
            }
        },
    )
}

/// The Caddy or Traefik page's own notice while the last self-test failed.
pub fn self_test_notice(ui: &Ui, report: Option<&Report>) -> Markup {
    html! {
        @if report.is_some_and(Report::failed) {
            section.notice.notice-important #self-test-notice aria-labelledby="self-test-notice-heading" {
                h2 #self-test-notice-heading { (ui.t(Text::SelfTestOverviewHeading)) }
                p { (ui.t(Text::SelfTestOverviewIntro)) }
                p { a href=(ADMIN_CADDY_SELF_TEST_PLACE) { (ui.t(Text::SelfTestSeeDetails)) } }
            }
        }
    }
}

/// The Settings overview's notice when the last self-test failed.
pub fn self_test_line(ui: &Ui, report: Option<&Report>) -> Option<Markup> {
    report.is_some_and(Report::failed).then(|| {
        look_line(
            ui,
            Some("self-test-notice"),
            html! { (ui.t(Text::SelfTestOverviewHeading)) },
            html! { a href=(ADMIN_CADDY_SELF_TEST_PLACE) { (ui.t(Text::SelfTestSeeDetails)) } },
            Some(html! { p { (ui.t(Text::SelfTestOverviewIntro)) } }),
        )
    })
}

/// The Settings overview's line when every visitor seems to come from one
/// container gateway (#497). Only shown in home-network mode.
pub fn masked_addresses_line(ui: &Ui, masked: bool) -> Option<Markup> {
    masked.then(|| {
        look_line(
            ui,
            Some("masked-notice"),
            html! { (ui.t(Text::MaskedAddressesHeading)) },
            html! {},
            Some(html! { p { (ui.t(Text::MaskedAddressesBody)) } }),
        )
    })
}

/// `POST /admin/caddy/self-test`: "Check now".
pub async fn run_self_test(
    _who: crate::auth::TwoStepAdminSession,
    posted: Posted,
) -> axum::response::Response {
    match super::admin_traefik::test(&posted.context.state).await {
        Err(error) => server_error(error),
        Ok(()) => redirect(ADMIN_CADDY_SELF_TEST_PLACE),
    }
}

/// `GET /.bottleship/self-test/<code>`: the self-test's own request,
/// arriving. Anything else gets "not found".
pub async fn probe(context: crate::web::Context) -> axum::response::Response {
    use axum::response::IntoResponse;
    let here = Ui::current().here;
    let code = here
        .split('?')
        .next()
        .and_then(|path| path.strip_prefix(crate::caddy::self_test::PROBE_PREFIX))
        .unwrap_or("");
    if context
        .state
        .caddy
        .probe_arrived(code, context.from, context.scheme, now())
    {
        axum::http::StatusCode::NO_CONTENT.into_response()
    } else {
        axum::http::StatusCode::NOT_FOUND.into_response()
    }
}
