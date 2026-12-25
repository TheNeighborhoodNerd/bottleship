//! Settings → Cloudflare, "Go online with Cloudflare" (#632): the six steps
//! that used to be spread over the Cloudflare page, the Proxy page and
//! Cloudflare's own site, on one page.
//!
//! A step is only ticked from something Bottleship saw itself: Caddy took its
//! settings, Cloudflare holds the tunnel and the record, `cloudflared` is
//! connected, and a visit made from outside came back through all of it
//! ([`crate::caddy::outside`]). Nothing is remembered as "done".
//!
//! Every change here is the Admin's alone, as on the two pages it brings
//! together (#177, #209).

use std::net::IpAddr;

use axum::response::Response;
use maud::{Markup, html};

use super::admin_caddy::refused_by_caddy;
use super::admin_cloudflare::log;
use super::common::{
    ADMIN_CADDY, ADMIN_CADDY_OFFLINE, ADMIN_CLOUDFLARE, ADMIN_CLOUDFLARE_ONLINE,
    ADMIN_CLOUDFLARE_ONLINE_ADDRESS, ADMIN_CLOUDFLARE_ONLINE_GO, ADMIN_CLOUDFLARE_ONLINE_TOKEN,
    ADMIN_CLOUDFLARE_ONLINE_TRUST, ADMIN_CLOUDFLARE_ONLINE_WAY, ADMIN_CLOUDFLARE_TUNNEL_SHOW,
    answer, is_owner, owner_only, redirect, server_error,
};
use crate::auth::{AdminSession, AuthError, Exposure, TwoStepAdminSession};
use crate::caddy::outside::{Outcome, Seen};
use crate::caddy::{DomainRefused, SendOutcome};
use crate::cloudflare::{self, Api, CfError, Mode, words};
use crate::web::confirm::{Confirmed, HighRisk};
use crate::web::text::Text;
use crate::web::ui::{PageHead, Ui, gated, hidden_field, page, page_head, two_factor_gate};
use crate::web::{Context, Posted, now};

/// What Bottleship found out for the page.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    /// The address chosen, whatever kind it is.
    pub domain: Option<String>,
    /// It only works on a home network.
    pub home_name: bool,
    pub mode: Option<Mode>,
    pub caddy_address: String,
    /// Caddy took Bottleship's settings for this address.
    pub sent: bool,
    /// The Admin agreed to publish the address.
    pub agreed: bool,
    pub token: bool,
    pub zone: Option<String>,
    /// Why Cloudflare didn't do as asked, last time.
    pub problem: Option<String>,
    /// Someone else's record is at the address.
    pub taken: bool,
    /// Cloudflare holds the tunnel, and the address's record points at it.
    pub made: bool,
    /// `cloudflared` is connected, as Cloudflare sees it now.
    pub connected: Option<Result<bool, CfError>>,
    pub seen: Option<Outcome>,
    /// The visitor's address in `seen` is one of the home network's: it is
    /// the tunnel's own, and everyone would share it.
    pub seen_at_home: bool,
    /// And that address isn't the tunnel's alone: it is never trusted.
    pub shared: bool,
    /// A proxy in front of Caddy is known to be there on purpose.
    pub expected: bool,
    pub online: bool,
    /// How many admins there are, and who still needs two-factor.
    pub admins: usize,
    pub missing: Vec<String>,
}

impl Facts {
    /// What each step can show for itself, whatever the ones before say.
    fn holds(&self) -> [bool; 6] {
        let through = matches!(
            self.seen,
            Some(Outcome::Arrived {
                through_cloudflare: true,
                ..
            })
        );
        let good = matches!(
            self.seen,
            Some(Outcome::Arrived { status, .. }) if (200..400).contains(&status)
        );
        [
            self.domain.is_some() && !self.home_name,
            self.mode == Some(Mode::Tunnel) && self.sent && self.agreed,
            self.token && self.zone.is_some() && self.made && self.problem.is_none(),
            self.connected == Some(Ok(true)),
            through && !self.seen_at_home && self.expected,
            self.online && good,
        ]
    }

    /// The step to do now, counted from 1; 7 when all are done. Later steps
    /// never show as done before it: they rest on it.
    pub(crate) fn at(&self) -> usize {
        self.holds()
            .iter()
            .position(|holds| !holds)
            .map_or(7, |place| place + 1)
    }
}

/// Finds everything out. Cloudflare is only asked about the tunnel once there
/// is one, and the address only opened from outside once it can answer.
async fn find_out(context: &Context) -> Result<Facts, AuthError> {
    let state = &context.state;
    let settings = state.caddy.settings().await?;
    let gate = state.caddy.gate_settings().await?;
    let name = settings.domain.clone().unwrap_or_default();
    let (stored, agreed, made) = state
        .db
        .read(move |db| {
            let stored = cloudflare::load(db)?;
            let agreed = cloudflare::approved(db)?.contains(&name);
            let made = cloudflare::tunnel_made(db, &stored, &name)?;
            Ok((stored, agreed, made))
        })
        .await
        .map_err(AuthError::Db)?;
    let domain = settings.domain.clone();
    let mut facts = Facts {
        home_name: domain
            .as_deref()
            .is_some_and(|domain| crate::net::is_local_name(domain, &[])),
        mode: Some(stored.mode),
        caddy_address: stored.caddy_address.clone(),
        sent: settings.sent,
        agreed,
        token: stored.token.is_some(),
        zone: stored.zone_name.clone(),
        problem: domain
            .as_deref()
            .and_then(|domain| stored.trouble_with(domain)),
        taken: domain
            .as_ref()
            .is_some_and(|domain| stored.left_alone.contains(domain)),
        made,
        expected: gate.front_proxy_expected,
        online: state.auth.exposure().await? == Exposure::Online,
        domain,
        ..Facts::default()
    };
    if let Some(domain) = &facts.domain {
        (facts.admins, facts.missing) = state.auth.without_two_factor(domain).await?;
    }
    if facts.at() < 4 {
        return Ok(facts);
    }
    let token = stored
        .token
        .as_deref()
        .and_then(|sealed| state.auth.cloudflare_sealer().open("token", sealed));
    facts.connected = Some(match (&stored.account_id, &stored.tunnel_id) {
        (Some(account), Some(tunnel)) => match token.as_deref().and_then(Api::cloudflare) {
            Some(api) => api.tunnel_connected(account, tunnel).await,
            None => Err(CfError::Token),
        },
        _ => Err(CfError::Gone),
    });
    if facts.at() < 5 {
        return Ok(facts);
    }
    if let Some(domain) = facts.domain.clone() {
        let seen = state.caddy.seen_from_outside(&domain, now()).await;
        take_look(&mut facts, seen, &state.home_networks);
    }
    Ok(facts)
}

fn take_look(facts: &mut Facts, seen: Option<Seen>, home: &[crate::net::Network]) {
    facts.seen = seen.map(|seen| seen.outcome);
    facts.shared = matches!(facts.seen, Some(Outcome::Arrived { shared: true, .. }));
    facts.seen_at_home = matches!(
        facts.seen,
        Some(Outcome::Arrived { visitor, .. }) if crate::net::is_home_address(visitor, home)
    );
}

/// What went wrong with a form, shown in its own step.
struct Trouble {
    step: usize,
    words: String,
    detail: Option<String>,
    /// Caddy is what has to be looked at.
    caddy: bool,
}

impl Trouble {
    fn new(step: usize, words: impl Into<String>) -> Self {
        Self {
            step,
            words: words.into(),
            detail: None,
            caddy: false,
        }
    }
}

/// `GET /admin/cloudflare/online`. `?step=` opens a step that is done.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let open = context
        .query
        .get("step")
        .and_then(|step| step.parse::<usize>().ok());
    let owner_only = context.query.get("notice") == Some("owner_only");
    let trouble = match context.query.get("notice") {
        Some("not_yet") => Some(Trouble::new(0, words::NOT_YET)),
        Some("use_steps") => Some(Trouble::new(0, words::USE_STEPS)),
        _ => None,
    };
    render(&context, open, trouble, owner_only).await
}

async fn render(
    context: &Context,
    open: Option<usize>,
    trouble: Option<Trouble>,
    refused: bool,
) -> Response {
    let facts = match find_out(context).await {
        Err(error) => return server_error(error),
        Ok(facts) => facts,
    };
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    let can_change = super::common::two_step(context);
    let ui = Ui::current();
    // A form that went wrong shows what is wrong until the person acts: the
    // page then doesn't redraw itself.
    let live = trouble.is_none() && open.is_none() && facts.at() < 7;
    let main = html! {
        (page_head(&ui, words::TITLE, PageHead::lead(words::LEAD)))
        @if ui.traefik { p.notice.notice-important { (crate::traefik::words::CLOUDFLARE) } }
        @if refused { (crate::web::ui::notice(&ui, crate::web::ui::NoticeKind::Important, Text::OwnerOnlyNotice)) }
        @if !owner {
            p.hint { (ui.t(Text::OwnerOnlyHint)) }
        } @else if !can_change {
            (two_factor_gate(&ui, Text::CloudflareNeedsTwoStep))
        }
        (gated(&ui, can_change || !owner, steps(&ui, &facts, owner, open, trouble.as_ref())))
        @if live {
            div hidden { (super::machines_tabs::live_controls_from(Some(ADMIN_CLOUDFLARE_ONLINE))) }
        }
    };
    page(&ui, Text::CloudflareOnlineTitle, trouble.is_some(), main)
}

/// The six steps. `data-live` lets the page tick them by itself.
fn steps(
    ui: &Ui,
    facts: &Facts,
    owner: bool,
    open: Option<usize>,
    trouble: Option<&Trouble>,
) -> Markup {
    let at = facts.at();
    let domain = facts.domain.as_deref().unwrap_or_default();
    html! {
        div.online-steps data-live="online-steps" {
            @if at == 7 {
                div.notice.notice-done { p { strong { (words::BANNER) } (' ') (words::answers(domain)) } }
            } @else if facts.online {
                (important(ui, words::BROKEN, None))
            }
            @if let Some(trouble) = trouble.filter(|trouble| trouble.step == 0) {
                (important(ui, &trouble.words, None))
            }
            @for (place, name) in words::STEPS.iter().enumerate() {
                @let step = place + 1;
                @let done = step < at;
                @let wrong = trouble.filter(|trouble| trouble.step == step);
                @let opened = step == at || (done && open == Some(step)) || wrong.is_some();
                section.card.part.host-steps[opened].online-later[step > at && wrong.is_none()] {
                    h2 {
                        (name) (' ')
                        @if done { span.state-pill.state-up { (words::DONE) } }
                        @else if step == at { span.state-pill.state-warn { (words::NOW) } }
                        @else { span.state-pill.state-quiet { (words::LATER) } }
                    }
                    @if done {
                        p {
                            (done_line(step, facts))
                            @if owner && !opened {
                                (' ')
                                a href={ (ADMIN_CLOUDFLARE_ONLINE) "?step=" (step) } aria-label=(words::change(name)) { (words::CHANGE) }
                            }
                        }
                    }
                    @if let Some(wrong) = wrong {
                        (important(ui, &wrong.words, wrong.detail.as_deref()))
                        @if wrong.caddy { p { a href=(ADMIN_CADDY) { (words::CADDY_PAGE) } } }
                    }
                    @if opened && owner {
                        @match step {
                            1 => (address_step(facts)),
                            2 => (way_step(facts)),
                            3 => (token_step(ui, facts)),
                            4 => (tunnel_step(ui, facts)),
                            5 => (apart_step(ui, facts)),
                            _ => (online_step(ui, facts)),
                        }
                    }
                }
            }
        }
    }
}

fn done_line(step: usize, facts: &Facts) -> String {
    let domain = facts.domain.clone().unwrap_or_default();
    match step {
        1 => domain,
        2 => words::WAY_DONE.to_string(),
        3 => words::token_done(facts.zone.as_deref().unwrap_or(&domain)),
        4 => words::TUNNEL_DONE.to_string(),
        5 => words::APART_DONE.to_string(),
        _ => words::online_done(&domain),
    }
}

fn important(ui: &Ui, said: &str, detail: Option<&str>) -> Markup {
    html! {
        div.notice.notice-important role="alert" {
            p { strong.notice-label { (ui.t(Text::NoticeImportant)) } (' ') (said) }
            @if let Some(detail) = detail { pre.config-text { code { (detail) } } }
        }
    }
}

/// A box with its label and hint.
fn field(name: &str, label: &str, hint: &str, value: &str, secret: bool) -> Markup {
    let hint_id = [name, "-hint"].concat();
    html! {
        div.field {
            label.label for=(name) { (label) }
            p.hint id=(hint_id) { (hint) }
            input.text-input id=(name) name=(name) value=(value) type=(if secret { "password" } else { "text" })
                aria-describedby=(hint_id) autocomplete="off" autocapitalize="none" spellcheck="false";
        }
    }
}

fn button(words: &str) -> Markup {
    html! { div.host-steps-buttons { button.button type="submit" { (words) } } }
}

/// Bottleship is waiting for something it looks for by itself.
fn waiting(pill: &str) -> Markup {
    html! {
        // `data-live-fast`: the page looks every two seconds meanwhile.
        p role="status" data-live-fast {
            span.state-pill.state-quiet { (pill) } (' ')
            a href=(ADMIN_CLOUDFLARE_ONLINE) { (words::LOOK_NOW) }
        }
    }
}

fn address_step(facts: &Facts) -> Markup {
    html! {
        @if facts.home_name { p { (words::ADDRESS_HOME) } }
        form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_ADDRESS) novalidate {
            (field("domain", words::ADDRESS, words::ADDRESS_HINT, if facts.home_name { "" } else { facts.domain.as_deref().unwrap_or_default() }, false))
            (button(words::ADDRESS_SAVE))
        }
    }
}

/// The way out of being online, for a step that can't be changed there.
fn back_home() -> Markup {
    html! {
        form method="post" action=(ADMIN_CADDY_OFFLINE) {
            div.host-steps-buttons { button.button.button-secondary type="submit" { (words::ONLINE_BACK) } }
        }
        p.hint { (words::ONLINE_BACK_HINT) }
    }
}

fn way_step(facts: &Facts) -> Markup {
    if facts.online {
        return html! { p { (words::WAY_ONLINE) } (back_home()) };
    }
    html! {
        p { (words::WAY) }
        @if let Some(note) = facts.mode.and_then(words::mode_note) { p { (note) } }
        form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_WAY) novalidate {
            // Exactly the address shown is agreed to; other names wait on the
            // Cloudflare page.
            (hidden_field("name", facts.domain.as_deref().unwrap_or_default()))
            details.field-fold {
                summary {
                    span.fold-title { (words::CADDY_FOLD) } (' ')
                    span.fold-sum { (facts.caddy_address) }
                }
                (field("caddy", words::CADDY_LABEL, words::CADDY_HINT, &facts.caddy_address, false))
            }
            (button(words::WAY_USE))
        }
        p.hint { (words::WAY_SEES) (' ') (words::WAY_DOES) }
        p.hint { a href=(ADMIN_CLOUDFLARE) { (words::WAY_DIRECT) } }
    }
}

fn token_step(ui: &Ui, facts: &Facts) -> Markup {
    let domain = facts.domain.as_deref().unwrap_or_default();
    let stuck = facts.problem.is_some() || facts.taken;
    html! {
        @if facts.taken {
            (important(ui, &words::taken(domain), None))
        } @else if let Some(problem) = &facts.problem {
            (important(ui, problem, None))
        }
        @if facts.token && !facts.made && !stuck {
            p { (words::MAKING) }
            (waiting(words::MAKING_PILL))
        } @else {
            @if facts.token && stuck {
                form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_TOKEN) {
                    (hidden_field("again", "1"))
                    (button(words::TOKEN_AGAIN))
                }
            }
            p { (words::FORM_INTRO) }
            ol {
                @for line in words::form_steps(facts.zone.as_deref().unwrap_or(domain)) {
                    li {
                        @for (said, pressed) in line {
                            @if pressed { strong { (said) } } @else { (said) }
                        }
                    }
                }
            }
            div.host-steps-buttons {
                a.button href=(words::FORM_ADDRESS) target="_blank" rel="noreferrer" { (words::FORM_OPEN) }
            }
            form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_TOKEN) novalidate {
                (field("token", words::TOKEN, words::TOKEN_HINT, "", true))
                (button(words::TOKEN_SAVE))
            }
        }
    }
}

fn tunnel_step(ui: &Ui, facts: &Facts) -> Markup {
    html! {
        @if let Some(Err(error)) = &facts.connected { (important(ui, &error.words(), None)) }
        p { (words::TUNNEL) }
        form method="post" action=(ADMIN_CLOUDFLARE_TUNNEL_SHOW) { (button(words::TUNNEL_SHOW)) }
        p.hint { (words::TUNNEL_CERTIFICATE) }
        @if facts.connected != Some(Ok(true)) {
            p.hint { (words::TUNNEL_LOOKS) }
            (waiting(words::TUNNEL_PILL))
        }
    }
}

fn apart_step(ui: &Ui, facts: &Facts) -> Markup {
    html! {
        @match &facts.seen {
            Some(Outcome::Arrived { through_cloudflare: false, .. }) => {
                (important(ui, words::NOT_CLOUDFLARE, None))
            }
            Some(Outcome::Arrived { visitor, .. }) if facts.seen_at_home && facts.shared => {
                (important(ui, words::APART_SHARED, None))
                p { (words::APART_SEEN) (' ') code { (visitor) } "." }
                p { (words::APART_SHARED_DO) }
                p { a href={ (ADMIN_CLOUDFLARE_ONLINE) "?step=2" } { (words::APART_SHARED_LINK) } }
            }
            Some(Outcome::Arrived { visitor, .. }) if facts.seen_at_home => {
                p { (words::APART) }
                p { (words::APART_SEEN) (' ') code { (visitor) } "." }
                form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_TRUST) {
                    (hidden_field("address", &visitor.to_string()))
                    (button(words::APART_TRUST))
                }
                p.hint { (words::APART_ALSO) (' ') (words::APART_AGAIN) }
            }
            Some(Outcome::Arrived { .. }) if !facts.expected => {
                p { (words::APART_ALREADY) }
                form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_TRUST) { (button(words::APART_EXPECT)) }
            }
            Some(Outcome::Arrived { .. }) => {
                p.hint { a href={ (ADMIN_CADDY) "?tab=more" } { (words::APART_OFF) } }
            }
            other => {
                p { (words::APART) }
                @match other {
                    Some(seen) => p { (not_there(seen, &facts.caddy_address)) },
                    None => p { (words::APART_LOOKING) },
                }
                (waiting(words::APART_PILL))
            }
        }
    }
}

/// Why a look from outside didn't come back as it should.
fn not_there(seen: &Outcome, caddy_address: &str) -> String {
    match seen {
        Outcome::NoName => words::NO_NAME.to_string(),
        Outcome::NoAnswer(why) => words::no_answer(why),
        Outcome::NeverArrived(status) => words::never_arrived(*status, caddy_address),
        Outcome::Arrived { status, .. } => words::bad_answer(*status),
    }
}

fn online_step(ui: &Ui, facts: &Facts) -> Markup {
    let domain = facts.domain.as_deref().unwrap_or_default();
    html! {
        @if facts.online {
            @if let Some(seen) = facts.seen.as_ref().filter(|_| facts.at() == 6) {
                (important(ui, &not_there(seen, &facts.caddy_address), None))
            }
            (back_home())
        } @else {
            p {
                (words::ONLINE) (' ') (words::ONLINE_NEEDS) (' ')
                @if facts.missing.is_empty() {
                    strong { (if facts.admins > 1 { words::ONLINE_ALL } else { words::ONLINE_YOU }) } "."
                } @else {
                    (words::ONLINE_MISSING) (' ') strong { (words::names(&facts.missing)) } "."
                }
            }
            @if facts.missing.is_empty() {
                form method="post" action=(ADMIN_CLOUDFLARE_ONLINE_GO) { (button(words::ONLINE_GO)) }
            }
            p.hint { (words::online_then(domain)) }
        }
    }
}

// ----- the forms -----------------------------------------------------------

async fn wrong(context: &Context, trouble: Trouble) -> Response {
    render(context, None, Some(trouble), false).await
}

/// Back to the steps, where the next one is open.
fn on() -> Response {
    redirect(ADMIN_CLOUDFLARE_ONLINE)
}

/// `POST /admin/cloudflare/online/address`: step 1.
pub async fn save_address(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE_ONLINE);
    }
    let typed = answer(&answers, "domain");
    // Caddy would take a home name too, but no tunnel serves one.
    let checked = match crate::caddy::check_domain(typed) {
        Err(refused) => Err(refused),
        Ok(domain) => {
            match context
                .state
                .caddy
                .set_domain(&who, &domain, context.from, now())
                .await
            {
                Err(error) => return server_error(error),
                Ok(saved) => saved,
            }
        }
    };
    context.state.caddy.forget_outside_look();
    let said = match checked {
        Ok(_) => return on(),
        Err(DomainRefused::NotAName(_)) => words::ADDRESS_BAD,
        Err(DomainRefused::HomeName) => words::ADDRESS_HOME_TYPED,
        Err(DomainRefused::WhileOnline) => words::ADDRESS_ONLINE,
        Err(DomainRefused::WebsiteHasIt) => {
            let trouble = Trouble {
                caddy: true,
                ..Trouble::new(1, words::ADDRESS_USED)
            };
            return wrong(&context, trouble).await;
        }
    };
    wrong(&context, Trouble::new(1, said)).await
}

/// `POST /admin/cloudflare/online/way`: step 2. Caddy first: when it doesn't
/// take the settings, nothing is changed.
pub async fn use_tunnel(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE_ONLINE);
    }
    // Caddy's certificates change here, and the tunnel only takes them once
    // all is done: while online that would shut everyone out.
    match context.state.auth.exposure().await {
        Err(error) => return server_error(error),
        Ok(Exposure::Online) => {
            return redirect(&[ADMIN_CLOUDFLARE_ONLINE, "?step=2"].concat());
        }
        Ok(Exposure::HomeNetworkOnly) => {}
    }
    let caddy_address = answer(&answers, "caddy").trim().to_ascii_lowercase();
    if !cloudflare::caddy_address_ok(&caddy_address) {
        let ui = Ui::current();
        let said = ui.t(Text::CloudflareCaddyBad).into_owned();
        return wrong(&context, Trouble::new(2, said)).await;
    }
    let shown = vec![answer(&answers, "name").to_string()];
    let outcome = match context
        .state
        .caddy
        .set_own_certificate(&who, true, context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(outcome) => outcome,
    };
    if let Some(trouble) = caddy_trouble(2, words::CADDY_FIRST, outcome) {
        return wrong(&context, trouble).await;
    }
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let ipv6 = cloudflare::load(&db)?.ipv6;
            cloudflare::set_mode(&db, Mode::Tunnel, &caddy_address, ipv6)?;
            log(&db, &admin, at, from, cloudflare::mode_log(Mode::Tunnel))?;
            let agreed = cloudflare::approve_names(&db, &shown, at)?;
            if !agreed.is_empty() {
                log(&db, &admin, at, from, &cloudflare::published_log(&agreed))?;
            }
            db.commit()
        })
        .await;
    if let Err(error) = saved {
        return server_error(AuthError::Db(error));
    }
    context.state.caddy.forget_outside_look();
    cloudflare::sync_soon();
    on()
}

/// What to say when Caddy didn't take its settings.
fn caddy_trouble(step: usize, said: &str, outcome: SendOutcome) -> Option<Trouble> {
    let (why, detail) = refused_by_caddy(outcome)?;
    let why = Ui::current().t(why).into_owned();
    Some(Trouble {
        step,
        words: words::and_why(said, &why),
        detail,
        caddy: true,
    })
}

/// `POST /admin/cloudflare/online/token`: step 3. The token is tried first
/// and only kept when it can do all that is needed, so a wrong one never
/// replaces one that works.
pub async fn save_token(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE_ONLINE);
    }
    let state = &context.state;
    let settings = match state.caddy.settings().await {
        Err(error) => return server_error(error),
        Ok(settings) => settings,
    };
    let Some(domain) = settings.domain else {
        return on();
    };
    let sealer = state.auth.cloudflare_sealer();
    let again = answer(&answers, "again") == "1";
    let token = if again {
        match state.db.read(cloudflare::load).await {
            Err(error) => return server_error(AuthError::Db(error)),
            Ok(stored) => stored
                .token
                .as_deref()
                .and_then(|sealed| sealer.open("token", sealed))
                .unwrap_or_default(),
        }
    } else {
        answer(&answers, "token").trim().to_string()
    };
    if token.is_empty() {
        return wrong(&context, Trouble::new(3, words::TOKEN_EMPTY)).await;
    }
    let Some(api) = Api::cloudflare(&token) else {
        return wrong(&context, Trouble::new(3, words::TOKEN_BAD)).await;
    };
    let zone = match api.try_token(&domain).await {
        Err((lacks, why)) => {
            let said = words::token_problem(lacks, &domain, &why);
            return wrong(&context, Trouble::new(3, said)).await;
        }
        Ok(zone) => zone,
    };
    let sealed = if again {
        None
    } else {
        match sealer.seal("token", &token) {
            Ok(sealed) => Some(sealed),
            Err(_) => return server_error(AuthError::Random),
        }
    };
    let (from, at) = (context.from, now());
    let saved = state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            if let Some(sealed) = &sealed {
                cloudflare::set_token(&db, Some(sealed))?;
                log(&db, &admin, at, from, cloudflare::TOKEN_SAVED_LOG)?;
            }
            cloudflare::set_zone(&db, &zone)?;
            cloudflare::forget_troubles(&db)?;
            db.commit()
        })
        .await;
    if let Err(error) = saved {
        return server_error(AuthError::Db(error));
    }
    cloudflare::sync_soon();
    on()
}

/// `POST /admin/cloudflare/online/trust`: step 5. Only the address
/// Bottleship's own visit from outside arrived with, and only if it is the
/// one the page showed.
pub async fn trust(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE_ONLINE);
    }
    let facts = match find_out(&context).await {
        Err(error) => return server_error(error),
        Ok(facts) => facts,
    };
    let caddy = &context.state.caddy;
    let Some(Outcome::Arrived {
        visitor,
        through_cloudflare: true,
        ..
    }) = facts.seen
    else {
        return redirect(&[ADMIN_CLOUDFLARE_ONLINE, "?notice=not_yet"].concat());
    };
    if facts.seen_at_home {
        if answer(&answers, "address").parse::<IpAddr>() != Ok(visitor) {
            return wrong(&context, Trouble::new(5, words::APART_MOVED)).await;
        }
        if facts.shared {
            return on();
        }
        if visitor.is_unspecified() || visitor.is_multicast() {
            return wrong(&context, Trouble::new(5, words::APART_NOT_HOME)).await;
        }
        let outcome = match caddy
            .set_tunnel_peer(&who, Some(visitor), context.from, now(), true)
            .await
        {
            Err(error) => return server_error(error),
            Ok(outcome) => outcome,
        };
        if let Some(trouble) = caddy_trouble(5, words::APART_CHANGED, outcome) {
            return wrong(&context, trouble).await;
        }
    }
    if let Err(error) = caddy
        .set_front_proxy_expected(&who, true, context.from, now())
        .await
    {
        return server_error(error);
    }
    caddy.forget_outside_look();
    on()
}

/// `POST /admin/cloudflare/online/go`: step 6. Only while every step before
/// it holds, seen again now.
pub async fn go_online(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let context = posted.context;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_CLOUDFLARE_ONLINE);
    }
    let state = &context.state;
    state.caddy.forget_outside_look();
    let facts = match find_out(&context).await {
        Err(error) => return server_error(error),
        Ok(facts) => facts,
    };
    let (Some(domain), 6, false) = (facts.domain.clone(), facts.at(), facts.online) else {
        return redirect(&[ADMIN_CLOUDFLARE_ONLINE, "?notice=not_yet"].concat());
    };
    match state
        .auth
        .go_online(&who, &domain, context.from, now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(Err(_missing)) => {
            let ui = Ui::current();
            let said = ui.t(Text::CaddyEveryAdminNeedsTwoFactor).into_owned();
            return wrong(&context, Trouble::new(6, said)).await;
        }
        Ok(Ok(())) => {}
    }
    // This browser may have come straight to Bottleship's port, which no
    // longer answers: everything it needs is on this page.
    state.caddy.forget_outside_look();
    let seen = state.caddy.look_from_outside(&domain, now()).await;
    let good =
        matches!(&seen.outcome, Outcome::Arrived { status, .. } if (200..400).contains(status));
    let ui = Ui::current();
    let address = ["https://", &domain, ADMIN_CLOUDFLARE_ONLINE].concat();
    let main = html! {
        h1 { (words::BANNER) }
        @if good {
            p { (words::WENT_WELL) }
            p { a href=(address) { (address) } }
        } @else {
            (important(&ui, words::WENT_BADLY, None))
            p { (not_there(&seen.outcome, &facts.caddy_address)) }
            p { a href=(address) { (address) } }
            p { (words::WENT_BADLY_DO) }
            pre.config-text tabindex="0" { code { (crate::caddy::OFFLINE_COMMAND) } }
        }
    };
    page(&ui, Text::CloudflareOnlineTitle, false, main)
}

#[cfg(test)]
#[path = "../cloudflare_online_tests.rs"]
mod tests;
