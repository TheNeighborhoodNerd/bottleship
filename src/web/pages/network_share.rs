//! Links to the network map for someone without an account (0.0.6): the
//! admin's cards under the map, and the page a link opens. That page is drawn
//! here, without a script, from [`Dot`]s that hold only what a guest may
//! see, and has no links into the rest of Bottleship.

use axum::http::header::REFERRER_POLICY;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{
    AdminSession, AuthError, Exposure, MAX_PASSWORD_BYTES, TwoStepAdminSession, limits,
};
use crate::integrations::devices::Kind;
use crate::network::share::{self, Found, Share, bits, words};
use crate::network::{self, Listed};
use crate::web::assets::SPRITE_PATH;
use crate::web::clock::Moment;
use crate::web::pages::admin_network::{announced_text, log};
use crate::web::pages::common::{
    ADMIN_NETWORK_MAP, ADMIN_NETWORK_SHARE_REMOVE, ADMIN_NETWORK_SHARES, SHARED_MAP, answer,
    redirect, server_error, site_url, with_status,
};
use crate::web::pages::email_links::full_link;
use crate::web::pages::network_map::{GRAPH_MAX_DEVICES, Tree, is_online, kind_icon, tree};
use crate::web::pages::two_factor::wait_text;
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::{Ui, bare_page, hidden_field};
use crate::web::{Context, Posted, now};

const MADE: &str = "link-made";
const REMOVED: &str = "link-removed";
const REFUSED: &str = "link-refused";

/// What came of making or removing one.
pub fn notice(word: &str) -> Markup {
    let (said, bad) = match word {
        MADE => (words::NOTICE_MADE, false),
        REMOVED => (words::NOTICE_REMOVED, false),
        REFUSED => (words::NOTICE_REFUSED, true),
        _ => return html! {},
    };
    html! { p.notice.notice-important[bad] role="status" { (said) } }
}

fn back(notice: &str) -> Response {
    redirect(&[ADMIN_NETWORK_MAP, "?notice=", notice].concat())
}

/// What the cards show.
pub struct Cards {
    shares: Vec<Share>,
    /// The address of the shared map, without a link's secret.
    site: String,
    at_home: bool,
    /// Something was just made, removed or refused.
    open: bool,
}

impl Cards {
    pub fn any(&self) -> bool {
        !self.shares.is_empty()
    }
}

pub async fn read(context: &Context, at: i64) -> Result<Cards, AuthError> {
    let sealer = context.state.auth.map_share_sealer();
    let shares = context
        .state
        .db
        .read(move |db| share::list(db, &sealer, at))
        .await
        .map_err(AuthError::Db)?;
    let at_home = context.state.auth.exposure().await? != Exposure::Online;
    // Bottleship's own configured address when it is known, else the one
    // this page was opened at.
    let site = match full_link(&context.state, SHARED_MAP).await {
        Some(link) => link,
        None => {
            let host = context
                .host
                .as_deref()
                .map(|host| host.rsplit_once(':').map_or(host, |(name, _)| name))
                .unwrap_or_default();
            [
                site_url(context, host).await.trim_end_matches('/'),
                SHARED_MAP,
            ]
            .concat()
        }
    };
    Ok(Cards {
        shares,
        site,
        at_home,
        open: matches!(
            context.query.get("notice"),
            Some(word) if [MADE, REMOVED, REFUSED].contains(&word)
        ),
    })
}

/// The cards on the Map tab.
pub fn cards(ui: &Ui, cards: &Cards, at: i64) -> Markup {
    html! {
        details.net-share open[cards.open] {
            summary.button.button-secondary { (icon("link")) (' ') (words::SHARE) }
            div.net-share-two {
                section.card.net-share-card {
                    h2 { (words::MAKE_TITLE) }
                    form.sys-form method="post" action=(ADMIN_NETWORK_SHARES) autocomplete="off" {
                        label.sys-wide {
                            span { (words::NAME) }
                            input.text-input type="text" name="name" required maxlength=(share::MOST_NAME);
                        }
                        label {
                            span { (words::WORKS_FOR) }
                            select.text-input name="days" {
                                @for days in share::DAYS {
                                    option value=(days) selected[days == share::USUAL_DAYS] { (words::days(days)) }
                                }
                            }
                        }
                        label {
                            span { (words::PASSWORD) }
                            input.text-input type="password" name="password" autocomplete="new-password"
                                minlength=(share::LEAST_PASSWORD);
                        }
                        label.sys-wide.sys-check { input type="checkbox" name="names" value="1" checked; (' ') (words::NAMES) }
                        label.sys-wide.sys-check { input type="checkbox" name="online" value="1"; (' ') (words::ONLINE) }
                        p.sys-wide { button.button type="submit" { (words::MAKE) } }
                    }
                    p.hint { (words::NEVER) }
                    @if cards.at_home { p.hint { (words::AT_HOME) } }
                }
                section.card.net-share-card {
                    h2 { (words::LINKS) }
                    @if cards.shares.is_empty() {
                        p { (words::NONE) }
                    } @else {
                        (links(ui, cards, at))
                    }
                }
            }
        }
    }
}

fn links(ui: &Ui, cards: &Cards, at: i64) -> Markup {
    html! {
        div.table-wrap {
            table.net-share-links {
                thead {
                    tr {
                        th scope="col" { (words::COL_NAME) }
                        th scope="col" { (words::COL_STOPS) }
                        th scope="col" { (words::COL_OPENED) }
                        td {}
                    }
                }
                tbody {
                    @for one in &cards.shares {
                        @let id = format!("map-link-{}", one.id);
                        @let stops = Moment::in_zone(one.expires_at, &ui.time_zone);
                        tr {
                            th scope="row" {
                                (one.name)
                                @if one.has_password { br; span.hint { (words::HAS_PASSWORD) } }
                            }
                            td { time datetime=(stops.machine) title=(stops.shown) { (words::stops_in(one.expires_at - at)) } }
                            td { (words::times(one.opened)) }
                            td.row-actions {
                                @if let Some(code) = &one.code {
                                    span #(id) hidden { (cards.site) "?code=" (code) }
                                    button.button.button-secondary type="button" data-copy=(id)
                                        data-copied=(ui.t(Text::CopiedNotice)) hidden {
                                        (ui.t(Text::CopyButton))
                                        span.visually-hidden { (' ') (one.name) }
                                    }
                                }
                                form method="post" action=(ADMIN_NETWORK_SHARE_REMOVE) {
                                    (hidden_field("id", &one.id.to_string()))
                                    button.button.button-danger type="submit" {
                                        (words::REMOVE)
                                        span.visually-hidden { (' ') (one.name) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `POST /admin/network/shares`: makes a link.
pub async fn make(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let typed = answer(&answers, "password").to_string();
    let length = typed.chars().count();
    if (length != 0 && length < share::LEAST_PASSWORD) || typed.len() > MAX_PASSWORD_BYTES {
        return back(REFUSED);
    }
    let password = if length == 0 {
        None
    } else {
        match hashed(&context, typed).await {
            Err(error) => return server_error(error),
            Ok(hash) => Some(hash),
        }
    };
    let ask = share::Ask {
        name: answer(&answers, "name").to_string(),
        days: answer(&answers, "days").parse().unwrap_or(0),
        password,
        names: answer(&answers, "names") == "1",
        online: answer(&answers, "online") == "1",
    };
    let sealer = context.state.auth.map_share_sealer();
    let (from, at) = (context.from, now());
    let made = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let made = match share::make(&db, &sealer, at, &ask) {
                Ok(made) => made,
                Err(error) => return Ok(Err(error)),
            };
            if made && let Some(name) = share::clean_name(&ask.name) {
                log(
                    &db,
                    &who.as_admin(),
                    at,
                    from,
                    &words::made_log(&name, ask.days),
                )?;
            }
            db.commit()?;
            Ok(Ok(made))
        })
        .await;
    match made {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Err(error)) => server_error(error),
        Ok(Ok(made)) => back(if made { MADE } else { REFUSED }),
    }
}

/// `POST /admin/network/shares/remove`: it stops working at once.
pub async fn remove(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").trim().parse::<i64>().unwrap_or(0);
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            if let Some(name) = share::remove(&db, id)? {
                log(&db, &who, at, from, &words::removed_log(&name))?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(()) => back(REMOVED),
    }
}

async fn hashed(context: &Context, password: String) -> Result<String, AuthError> {
    let _place = context.state.auth.hashing_gate().hold().await?;
    tokio::task::spawn_blocking(move || crate::auth::hash_password(&password))
        .await
        .map_err(|_| AuthError::Interrupted)?
        .map_err(AuthError::from)
}

// ---- what a guest sees

/// The address holds the link's secret: never sent on to another site.
/// `strict-origin`, as for invites, so the page's own form still says where
/// it came from.
fn private(status: StatusCode, mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("strict-origin"));
    with_status(status, response)
}

fn guest_page(ui: &Ui, title: &str, body: Markup) -> Response {
    bare_page(
        ui,
        title,
        "shared-map",
        html! { main #main.shared-map-main { (body) } },
    )
}

/// The same for a link that never was, has stopped or was removed.
fn gone() -> Response {
    private(
        StatusCode::NOT_FOUND,
        guest_page(
            &Ui::current(),
            words::GONE_TITLE,
            html! {
                h1 { (words::GONE_TITLE) }
                p.lead { (words::GONE_BODY) }
            },
        ),
    )
}

fn ask_password(code: &str, problem: Option<Markup>) -> Response {
    let status = if problem.is_some() {
        StatusCode::FORBIDDEN
    } else {
        StatusCode::OK
    };
    private(
        status,
        guest_page(
            &Ui::current(),
            words::ASK_TITLE,
            html! {
                h1 { (words::ASK_TITLE) }
                p.lead { (words::ASK_BODY) }
                @if let Some(problem) = &problem {
                    p.notice.notice-important role="alert" { (problem) }
                }
                form method="post" action=(SHARED_MAP) {
                    (hidden_field("code", code))
                    label.shared-map-ask {
                        span { (words::ASK_PASSWORD) }
                        input.text-input type="password" name="password" required autocomplete="off";
                    }
                    button.button type="submit" { (words::ASK_OPEN) }
                }
            },
        ),
    )
}

async fn found(context: &Context, code: &str) -> Result<Option<Found>, AuthError> {
    let (code, at) = (code.to_string(), now());
    context
        .state
        .db
        .read(move |db| share::find(db, &code, at))
        .await
        .map_err(AuthError::Db)
}

/// `GET /shared/map?code=…`: anyone with the link.
pub async fn show(context: Context) -> Response {
    let code = context.query.get("code").unwrap_or_default().to_string();
    match found(&context, &code).await {
        Err(error) => server_error(error),
        Ok(None) => gone(),
        Ok(Some(link)) if link.password.is_some() => ask_password(&code, None),
        Ok(Some(link)) => map(&context, link).await,
    }
}

/// `POST /shared/map`: the link's password. Nothing is kept in the browser,
/// so opening the link again asks again.
pub async fn unlock(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let code = answer(&answers, "code").to_string();
    let link = match found(&context, &code).await {
        Err(error) => return server_error(error),
        Ok(None) => return gone(),
        Ok(Some(link)) => link,
    };
    let Some(hash) = link.password.clone() else {
        return map(&context, link).await;
    };
    // Counted before the slow check, on counts of their own: wrong tries
    // here never stop anyone signing in.
    let subjects = [
        (
            format!("map-share-{}", limits::address_subject(context.from)),
            limits::limits().per_address,
        ),
        (
            format!("map-share-link-{}", link.id),
            limits::limits().per_account,
        ),
    ];
    let at = now();
    let charged = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            for (subject, limit) in &subjects {
                if let Some(wait) = limits::wait_needed(&db, subject, *limit, at)? {
                    return Ok(Err(wait));
                }
            }
            let rows = subjects
                .iter()
                .map(|(subject, _)| limits::charge(&db, subject, None, at))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            db.commit()?;
            Ok(Ok(rows))
        })
        .await;
    let rows = match charged {
        Err(error) => return server_error(AuthError::Db(error)),
        Ok(Err(wait)) => {
            let ui = Ui::current();
            return with_status(
                StatusCode::TOO_MANY_REQUESTS,
                ask_password(&code, Some(html! { (ui.t(wait_text(wait))) })),
            );
        }
        Ok(Ok(rows)) => rows,
    };
    let typed = answer(&answers, "password").to_string();
    let place = match context.state.auth.hashing_gate().hold().await {
        Err(error) => return server_error(error),
        Ok(place) => place,
    };
    let right =
        tokio::task::spawn_blocking(move || crate::auth::password_matches(&hash, &typed)).await;
    drop(place);
    match right {
        Err(_) => server_error(AuthError::Interrupted),
        Ok(false) => ask_password(&code, Some(html! { (words::ASK_WRONG) })),
        Ok(true) => {
            let refunded = context
                .state
                .db
                .call(move |db| rows.into_iter().try_for_each(|row| limits::refund(db, row)))
                .await;
            match refunded {
                Err(error) => server_error(AuthError::Db(error)),
                Ok(()) => map(&context, link).await,
            }
        }
    }
}

async fn map(context: &Context, link: Found) -> Response {
    let id = link.id;
    let read = context
        .state
        .db
        .call(move |db| {
            share::count_opened(db, id)?;
            network::list(db, None)
        })
        .await;
    let devices = match read {
        Err(error) => return server_error(AuthError::Db(error)),
        Ok(devices) => devices,
    };
    let ui = Ui::current();
    let stops = Moment::in_zone(link.expires_at, &ui.time_zone);
    let top = dots(&ui, &devices, &tree(&devices), &link, now());
    let body = html! {
        header.page-head {
            h1 { (words::GUEST_TITLE) }
            p.lead { (words::GUEST_LEAD) (' ') (words::guest_stops(&stops.shown)) }
        }
        @if devices.is_empty() {
            p { (words::GUEST_EMPTY) }
        } @else {
            section.card.shared-map-card tabindex="0" aria-label=(words::GUEST_DRAWN) { (drawn(&top)) }
            details { summary { (words::GUEST_LIST) } ul { (listed(&top)) } }
        }
    };
    private(StatusCode::OK, guest_page(&ui, words::GUEST_TITLE, body))
}

/// One place on the map, with all a guest may know of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Dot {
    label: String,
    icon: &'static str,
    /// Only ever set when the link shows who is online.
    offline: bool,
    /// Gear and the internet; what is only connected isn't.
    gear: bool,
    below: Vec<Dot>,
}

/// The kinds a device may say it is that don't name a maker or a service.
const PLAIN_KINDS: [&str; 4] = ["printer", "scanner", "speaker", "computer"];

fn kind_name(ui: &Ui, device: &Listed) -> String {
    let said = device
        .announced
        .iter()
        .filter(|word| PLAIN_KINDS.contains(&word.as_str()))
        .find_map(|word| announced_text(word));
    let known = match device.kind {
        Some(Kind::Router) => Some(Text::NetworkKindRouter),
        Some(Kind::Switch) => Some(Text::NetworkKindSwitch),
        Some(Kind::AccessPoint) => Some(Text::NetworkKindAccessPoint),
        Some(Kind::Wired | Kind::Wireless) | None => said,
    };
    known.map_or_else(|| words::DEVICE.to_string(), |text| ui.t(text).to_string())
}

fn dots(ui: &Ui, devices: &[Listed], tree: &Tree<'_>, link: &Found, at: i64) -> Dot {
    struct Look<'a> {
        ui: &'a Ui,
        tree: &'a Tree<'a>,
        link: &'a Found,
        at: i64,
    }
    impl Look<'_> {
        fn one(&self, device: &Listed, gear: bool, below: Vec<Dot>) -> Dot {
            let name = self.link.names.then(|| share::guest_name(device)).flatten();
            Dot {
                label: name.unwrap_or_else(|| kind_name(self.ui, device)),
                icon: kind_icon(device.kind),
                offline: self.link.online && !is_online(device, self.at),
                gear,
                below,
            }
        }
        fn gear(&self, device: &Listed, depth: usize, room: &mut usize) -> Dot {
            let mac = device.mac.as_str();
            let mut below = Vec::new();
            if depth < 10 {
                for under in self.tree.under.get(mac).into_iter().flatten() {
                    below.push(self.gear(under, depth + 1, room));
                }
            }
            below.extend(self.some(self.tree.on.get(mac).into_iter().flatten().copied(), room));
            self.one(device, true, below)
        }
        fn some<'d>(
            &self,
            devices: impl Iterator<Item = &'d Listed>,
            room: &mut usize,
        ) -> Vec<Dot> {
            let shown: Vec<Dot> = devices
                .take(*room)
                .map(|device| self.one(device, false, Vec::new()))
                .collect();
            *room -= shown.len();
            shown
        }
    }
    let look = Look { ui, tree, link, at };
    let gear = tree.roots.len() + tree.under.values().map(Vec::len).sum::<usize>();
    let mut room = GRAPH_MAX_DEVICES.min(devices.len()).saturating_sub(gear);
    let mut below: Vec<Dot> = tree
        .roots
        .iter()
        .map(|root| look.gear(root, 0, &mut room))
        .collect();
    let loose = look.some(tree.loose.iter().copied(), &mut room);
    if !loose.is_empty() {
        below.push(Dot {
            label: ui.t(Text::NetworkPlaceUnknown).to_string(),
            icon: "info",
            offline: false,
            gear: true,
            below: loose,
        });
    }
    Dot {
        label: ui.t(Text::NetworkInternet).to_string(),
        icon: "globe",
        offline: false,
        gear: true,
        below,
    }
}

fn listed(dot: &Dot) -> Markup {
    html! {
        li {
            bdi { (dot.label) }
            @if dot.offline { (' ') "(" (words::OFFLINE) ")" }
            @if !dot.below.is_empty() {
                ul { @for below in &dot.below { (listed(below)) } }
            }
        }
    }
}

// ---- the drawing

/// The width of one place, and the height of one row of them.
const WIDE: usize = 130;
const HIGH: usize = 120;
/// More devices than this on one piece of gear stand in rows, in a box.
const MOST_SIDE_BY_SIDE: usize = 5;
/// The most letters of a name under its picture; the list has all of them.
const MOST_LETTERS: usize = 17;

/// How many devices stand side by side in a box of `count`.
fn columns(count: usize) -> usize {
    (MOST_SIDE_BY_SIDE..12)
        .find(|wide| wide * wide >= count * 2)
        .unwrap_or(12)
}

/// Gear below a dot, and the devices on it when they stand in a box.
fn split(dot: &Dot) -> (Vec<&Dot>, Vec<&Dot>) {
    let (gear, plain): (Vec<&Dot>, Vec<&Dot>) = dot.below.iter().partition(|below| below.gear);
    if plain.len() > MOST_SIDE_BY_SIDE {
        (gear, plain)
    } else {
        (dot.below.iter().collect(), Vec::new())
    }
}

fn width(dot: &Dot) -> usize {
    let (single, boxed) = split(dot);
    inner(&single, &boxed).max(WIDE)
}

fn height(dot: &Dot) -> usize {
    let (single, boxed) = split(dot);
    let below = single.iter().map(|below| height(below)).max().unwrap_or(0);
    HIGH + below.max(boxed.len().div_ceil(columns(boxed.len())) * HIGH)
}

fn short(label: &str) -> String {
    if label.chars().count() <= MOST_LETTERS {
        return label.to_string();
    }
    label
        .chars()
        .take(MOST_LETTERS - 1)
        .chain(['\u{2026}'])
        .collect()
}

fn picture(dot: &Dot, x: usize, y: usize) -> Markup {
    let sprite = [SPRITE_PATH, "#", dot.icon].concat();
    html! {
        g.shared-map-dot.shared-map-off[dot.offline] {
            title { (dot.label) }
            circle cx=(x) cy=(y) r="22" {}
            svg x=(x - 11) y=(y - 11) width="22" height="22" { use href=(sprite) {} }
            text x=(x) y=(y + 42) text-anchor="middle" { (short(&dot.label)) }
            @if dot.offline {
                text.shared-map-state x=(x) y=(y + 58) text-anchor="middle" { (words::OFFLINE) }
            }
        }
    }
}

/// A line from the place at `from` down to the top of the one at `to`.
fn line(from: (usize, usize), to: (usize, usize)) -> Markup {
    let (start, end) = (from.1 + 50, to.1);
    let half = usize::midpoint(start, end);
    let path = bits::curve((from.0, start), half, (to.0, end));
    html! { path.shared-map-line d=(path) {} }
}

/// A dot with all below it, in the strip that starts at `left`.
fn branch(dot: &Dot, left: usize, y: usize) -> Markup {
    let x = left + width(dot) / 2;
    let (single, boxed) = split(dot);
    let mut at = left + (width(dot) - inner(&single, &boxed)) / 2;
    let mut placed = Vec::new();
    for below in single {
        placed.push((below, at));
        at += width(below);
    }
    html! {
        @for (below, start) in placed {
            (line((x, y), (start + width(below) / 2, y + HIGH - 22)))
            (branch(below, start, y + HIGH))
        }
        @if !boxed.is_empty() {
            @let wide = columns(boxed.len());
            @let rows = boxed.len().div_ceil(wide);
            @let start = at + WIDE / 2;
            (line((x, y), (start + wide * WIDE / 2, y + HIGH - 34)))
            rect.shared-map-box x=(start) y=(y + HIGH - 34) width=(wide * WIDE) height=(rows * HIGH - 10) rx="12" {}
            @for (n, one) in boxed.iter().enumerate() {
                (picture(one, start + (n % wide) * WIDE + WIDE / 2, y + HIGH + (n / wide) * HIGH))
            }
        }
        (picture(dot, x, y))
    }
}

/// How wide what stands below a dot is together.
fn inner(single: &[&Dot], boxed: &[&Dot]) -> usize {
    let boxed = if boxed.is_empty() {
        0
    } else {
        (columns(boxed.len()) + 1) * WIDE
    };
    single.iter().map(|below| width(below)).sum::<usize>() + boxed
}

fn drawn(top: &Dot) -> Markup {
    let (wide, high) = (width(top), height(top));
    let view = bits::view(wide, high);
    html! {
        svg.shared-map-svg width=(wide) height=(high) viewBox=(view) aria-hidden="true" {
            (branch(top, 0, 40))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn plain(label: &str) -> Dot {
        Dot {
            label: label.to_string(),
            icon: "monitor",
            offline: false,
            gear: false,
            below: Vec::new(),
        }
    }

    #[test]
    fn many_devices_on_one_switch_stand_in_rows() {
        let few = Dot {
            gear: true,
            below: vec![plain("a"); 5],
            ..plain("switch")
        };
        assert_eq!((width(&few), height(&few)), (5 * WIDE, 2 * HIGH));
        let many = Dot {
            below: vec![plain("a"); 40],
            ..few
        };
        // Nine by five in a box, with half a place free on both sides.
        assert_eq!((width(&many), height(&many)), (10 * WIDE, 6 * HIGH));
        assert_eq!(drawn(&many).into_string().matches("<circle").count(), 41);
    }

    #[test]
    fn a_long_name_is_cut_in_the_drawing_and_whole_in_the_list() {
        let one = plain(bits::LONG_NAME);
        assert_eq!(short(&one.label), bits::LONG_NAME_CUT);
        assert!(listed(&one).into_string().contains(&one.label));
    }
}
