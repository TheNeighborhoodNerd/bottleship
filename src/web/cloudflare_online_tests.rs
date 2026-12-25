#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn arrived(visitor: &str, status: u16) -> Option<Seen> {
    Some(Seen {
        domain: "example.com".into(),
        at: 1,
        outcome: Outcome::Arrived {
            visitor: visitor.parse().unwrap(),
            through_cloudflare: true,
            shared: false,
            status,
        },
    })
}

/// Everything done and seen.
fn all() -> Facts {
    let mut facts = Facts {
        domain: Some("example.com".into()),
        mode: Some(Mode::Tunnel),
        caddy_address: "https://caddy:443".into(),
        sent: true,
        agreed: true,
        token: true,
        zone: Some("example.com".into()),
        made: true,
        connected: Some(Ok(true)),
        expected: true,
        online: true,
        admins: 1,
        ..Facts::default()
    };
    take_look(&mut facts, arrived("198.51.100.7", 200), &[]);
    facts
}

fn drawn(facts: &Facts, open: Option<usize>, owner: bool) -> String {
    steps(&Ui::current(), facts, owner, open, None).into_string()
}

#[test]
fn a_step_is_only_done_when_bottleship_saw_it() {
    type Undo = fn(&mut Facts);
    assert_eq!(all().at(), 7);
    let undone: [(usize, Undo); 16] = [
        (1, |f| f.domain = None),
        (1, |f| f.home_name = true),
        (2, |f| f.mode = Some(Mode::Direct)),
        // The address changed, and Caddy has the old one.
        (2, |f| f.sent = false),
        (2, |f| f.agreed = false),
        (3, |f| f.token = false),
        (3, |f| f.zone = None),
        (3, |f| f.made = false),
        (3, |f| f.problem = Some("Cloudflare said: no".into())),
        (4, |f| f.connected = None),
        (4, |f| f.connected = Some(Ok(false))),
        (4, |f| f.connected = Some(Err(CfError::Odd))),
        (5, |f| f.seen = None),
        (5, |f| f.expected = false),
        (6, |f| f.online = false),
        (6, |f| take_look(f, arrived("198.51.100.7", 502), &[])),
    ];
    for (step, undo) in undone {
        let mut facts = all();
        undo(&mut facts);
        assert_eq!(facts.at(), step, "{facts:?}");
        let html = drawn(&facts, None, true);
        assert_eq!(html.matches(">Now<").count(), 1, "{html}");
        assert_eq!(html.matches(">Done<").count(), step - 1, "{html}");
        assert_eq!(html.matches(">Later<").count(), 6 - step, "{html}");
    }
}

#[test]
fn a_visitor_with_a_home_address_is_the_tunnel_and_is_offered_as_seen() {
    let mut facts = all();
    facts.online = false;
    take_look(&mut facts, arrived("172.20.0.5", 403), &[]);
    assert_eq!(facts.at(), 5);
    let html = drawn(&facts, None, true);
    assert!(html.contains("<code>172.20.0.5</code>"), "{html}");
    assert!(
        html.contains("name=\"address\" value=\"172.20.0.5\""),
        "{html}"
    );
    // One that didn't pass Cloudflare is never offered.
    facts.seen = Some(Outcome::Arrived {
        visitor: "172.20.0.5".parse().unwrap(),
        through_cloudflare: false,
        shared: false,
        status: 403,
    });
    let html = drawn(&facts, None, true);
    assert_eq!(facts.at(), 5);
    assert!(!html.contains("name=\"address\""), "{html}");
}

#[test]
fn going_online_is_not_offered_while_an_admin_lacks_two_factor() {
    let mut facts = all();
    facts.online = false;
    assert!(drawn(&facts, None, true).contains(ADMIN_CLOUDFLARE_ONLINE_GO));
    facts.missing = vec!["Lee".into()];
    let html = drawn(&facts, None, true);
    assert!(!html.contains(ADMIN_CLOUDFLARE_ONLINE_GO), "{html}");
    assert!(html.contains("<strong>Lee</strong>"), "{html}");
}

#[test]
fn only_the_admin_gets_forms_and_a_done_step_opens_on_change() {
    let html = drawn(&all(), None, true);
    assert!(!html.contains("<form"), "{html}");
    assert_eq!(html.matches("?step=").count(), 6, "{html}");
    assert!(drawn(&all(), Some(3), true).contains(ADMIN_CLOUDFLARE_ONLINE_TOKEN));
    let html = drawn(&all(), Some(3), false);
    assert!(
        !html.contains("<form") && !html.contains("?step="),
        "{html}"
    );
}

#[test]
fn the_link_to_cloudflare_asks_for_dns_only_and_holds_nothing_of_ours() {
    let mut facts = all();
    facts.token = false;
    let html = drawn(&facts, None, true);
    assert!(
        html.contains(&words::FORM_ADDRESS.replace('&', "&amp;")),
        "{html}"
    );
    assert_eq!(words::FORM_ADDRESS.matches("%22key%22").count(), 1);
    assert!(words::FORM_ADDRESS.contains("%22key%22%3A%22dns%22%2C%22type%22%3A%22edit%22"));
    assert!(!words::FORM_ADDRESS.contains("example.com"));
}

#[test]
fn the_commands_find_caddys_network_or_use_the_computers_own() {
    let podman = words::podman_commands("eyJhIjoiYiJ9", "https://caddy:443");
    assert!(podman.contains("podman inspect caddy --format"), "{podman}");
    assert!(podman.contains("Network=$NET\n"), "{podman}");
    assert!(podman.contains("{{range $n, $_ := .NetworkSettings.Networks}}{{println $n}}{{end}}"));
    let docker = words::docker_commands("eyJhIjoiYiJ9", "https://proxy:443");
    assert!(docker.contains("docker inspect proxy --format"), "{docker}");
    for itself in ["https://127.0.0.1:443", "https://localhost:443"] {
        let text = words::docker_commands("eyJhIjoiYiJ9", itself);
        assert!(text.starts_with("NET=host\n"), "{text}");
        assert!(!text.contains("inspect"), "{text}");
    }
}

#[test]
fn an_address_others_share_is_never_offered() {
    let mut facts = all();
    facts.online = false;
    let mut seen = arrived("172.20.0.1", 403);
    if let Some(Seen {
        outcome: Outcome::Arrived { shared, .. },
        ..
    }) = &mut seen
    {
        *shared = true;
    }
    take_look(&mut facts, seen, &[]);
    assert_eq!(facts.at(), 5);
    let html = drawn(&facts, None, true);
    assert!(html.contains(words::APART_SHARED_LINK), "{html}");
    assert!(!html.contains(ADMIN_CLOUDFLARE_ONLINE_TRUST), "{html}");
}

#[test]
fn how_visitors_come_in_is_not_changed_while_online() {
    let mut facts = all();
    // Done, and opened to change it.
    let html = drawn(&facts, Some(2), true);
    assert!(!html.contains(ADMIN_CLOUDFLARE_ONLINE_WAY), "{html}");
    assert!(html.contains(ADMIN_CADDY_OFFLINE), "{html}");
    // Online with ports open at home.
    facts.mode = Some(Mode::Direct);
    let html = drawn(&facts, None, true);
    assert!(!html.contains(ADMIN_CLOUDFLARE_ONLINE_WAY), "{html}");
    assert!(html.contains(ADMIN_CADDY_OFFLINE), "{html}");
    facts.online = false;
    assert!(drawn(&facts, None, true).contains(ADMIN_CLOUDFLARE_ONLINE_WAY));
}

#[test]
fn the_commands_only_replace_a_container_of_our_own() {
    let docker = words::docker_commands("eyJhIjoiYiJ9", "https://caddy:443");
    assert!(
        docker.contains("docker rm -f bottleship-cloudflared "),
        "{docker}"
    );
    assert!(!docker.contains(" cloudflared "), "{docker}");
    let podman = words::podman_commands("eyJhIjoiYiJ9", "https://caddy:443");
    assert!(
        podman.contains("/bottleship-cloudflared.container"),
        "{podman}"
    );
    assert!(!podman.contains("/cloudflared.container"), "{podman}");
}
