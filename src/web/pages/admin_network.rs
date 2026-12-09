//! Settings → Network (step 44): the devices on the home network, from the
//! routers and controllers Bottleship is connected to. Admins only: names
//! and addresses are household members' data. An admin names a device, puts
//! it in a place, marks it known, or forgets it.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, record_admin_change};
use crate::integrations::devices::Kind;
use crate::network::{self, Listed, NameSource};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_CONNECTIONS, ADMIN_NETWORK, ADMIN_NETWORK_DEVICE, ADMIN_NETWORK_FORGET,
    ADMIN_NETWORK_GONE, ADMIN_NETWORK_MAP, ADMIN_NETWORK_WAKE, ADMIN_UPTIME_NEW, answer, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, hidden_field, notice,
    page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

pub(crate) fn kind_text(kind: Kind) -> Text {
    match kind {
        Kind::Router => Text::NetworkKindRouter,
        Kind::Switch => Text::NetworkKindSwitch,
        Kind::AccessPoint => Text::NetworkKindAccessPoint,
        Kind::Wired => Text::NetworkKindWired,
        Kind::Wireless => Text::NetworkKindWireless,
    }
}

pub(crate) fn when(ui: &Ui, at: i64) -> Markup {
    let moment = Moment::in_zone(at, &ui.time_zone);
    html! { time datetime=(moment.machine) { (moment.shown) } }
}

/// `GET /admin/network`: the devices to name, place or forget. The map
/// is its own page ([`super::network_map`]).
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let answered = context
        .query
        .get("answer")
        .and_then(crate::machines::take_answer);
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::NetworkSavedNotice)),
        Some("forgotten") => Some((NoticeKind::Done, Text::NetworkForgottenNotice)),
        Some("gone") => Some((NoticeKind::Done, Text::NetworkGoneSavedNotice)),
        _ => None,
    };
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                network::list(db, None)?,
                network::sources(db)?,
                network::full(db)?,
                network::gone_days(db)?,
            ))
        })
        .await;
    let (devices, sources, full, gone_days) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(found) => found,
    };
    let ui = Ui::current();
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::NetworkTitle), crate::web::ui::PageHead::lead(ui.t(Text::NetworkIntro)).more(ui.t(Text::NetworkIntroMore))))
        @if let Some((ok, said)) = &answered {
            p.notice.(if *ok { "notice-done" } else { "notice-important" }) role="status" { (said) }
        }
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if full {
            (notice(&ui, NoticeKind::Important, Text::NetworkFullNotice))
        }
        (crate::web::ui::section(&ui, "network-sources", Text::NetworkSourcesHeading, None, html! {
        @if sources.is_empty() {
            p {
                (ui.t(Text::NetworkNoSources)) (' ')
                a href=(ADMIN_CONNECTIONS) { (ui.t(Text::AdminConnectionsLink)) }
            }
        } @else {
            ul {
                @for source in &sources {
                    li {
                        strong { (source.name) } (':') (' ')
                        @match (&source.problem, source.last_look) {
                            (Some(problem), _) => { (ui.t(problem.text())) }
                            (None, Some(at)) => { (ui.t(Text::NetworkSourceLooked)) (' ') (when(&ui, at)) }
                            (None, None) => { (ui.t(Text::NetworkSourceNotYet)) }
                        }
                    }
                }
            }
        }
        }))
        (crate::web::ui::section(&ui, "network-gone", Text::NetworkGoneHeading, None, html! {
        form method="post" action=(ADMIN_NETWORK_GONE) {
            div.field {
                label.label for="gone-days" { (ui.t(Text::NetworkGoneLabel)) }
                p.hint #gone-days-hint { (ui.t(Text::NetworkGoneHint)) }
                input.text-input type="text" #gone-days name="days" inputmode="numeric" pattern="[0-9]{1,2}" maxlength="2" aria-describedby="gone-days-hint" value=(gone_days);
            }
            (submit_button(&ui, Text::NetworkGoneSave))
        }
        }))
        (crate::web::ui::section(&ui, "network-devices", Text::NetworkDevicesHeading, None, html! {
        @if devices.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::NetworkNoDevices, Text::NetworkNoDevicesHow, Some("#network-sources")))
        } @else {
            p { a href=(ADMIN_NETWORK_MAP) { (ui.t(Text::NetworkOpenMapLink)) } }
            p.hint { (ui.t(Text::NetworkPrivateAddressHint)) }
            div.table-wrap tabindex="0" role="region" aria-label=(ui.t(Text::NetworkDevicesHeading)) {
                table {
                    thead { tr {
                        th scope="col" { (ui.t(Text::NetworkColName)) }
                        th scope="col" { (ui.t(Text::NetworkColAddresses)) }
                        th scope="col" { (ui.t(Text::NetworkColKind)) }
                        th scope="col" { (ui.t(Text::NetworkMaker)) }
                        th scope="col" { (ui.t(Text::NetworkColUplink)) }
                        th scope="col" { (ui.t(Text::NetworkColPlace)) }
                        th scope="col" { (ui.t(Text::NetworkColLastSeen)) }
                    } }
                    tbody {
                        @for device in &devices {
                            (row(&ui, device, &devices))
                        }
                    }
                }
            }
        }
        }))
    };
    page(&ui, Text::NetworkTitle, false, main)
}

pub(crate) fn row(ui: &Ui, device: &Listed, all: &[Listed]) -> Markup {
    // What it connects through, for those who can't see the map.
    let uplink = device.uplink.as_deref().map(|mac| {
        all.iter()
            .find(|other| other.mac == mac)
            .and_then(Listed::shown_name)
            .unwrap_or(mac)
            .to_string()
    });
    let link = [ADMIN_NETWORK_DEVICE, "?mac=", &device.mac].concat();
    html! {
        tr {
            th scope="row" {
                a href=(link) {
                    @match device.shown_name() {
                        Some(name) => { bdi { (name) } }
                        None => { (ui.t(Text::NetworkUnnamed)) }
                    }
                }
                @if !device.known {
                    (' ') strong { (ui.t(Text::NetworkNewMark)) }
                }
                @if device.name.is_none() && let Some(by) = &device.reported_by {
                    br;
                    small {
                        @match by {
                            NameSource::Source(source) => { bdi { (source) } }
                            NameSource::Container(_) => { (ui.t(Text::NetworkNameShortContainer)) }
                            NameSource::Mdns(_) => { (ui.t(Text::NetworkNameShortMdns)) }
                            NameSource::Ptr(_) => { (ui.t(Text::NetworkNameShortPtr)) }
                        }
                    }
                }
                br;
                code { (device.mac) }
            }
            td {
                @for (index, ip) in device.ips.iter().enumerate() {
                    @if index > 0 { br; }
                    code { (ip) }
                }
            }
            td { @if let Some(kind) = device.kind { (ui.t(kind_text(kind))) } }
            td {
                @if device.private_address() {
                    (ui.t(Text::NetworkMakerPrivateShort))
                } @else if let Some(maker) = &device.maker {
                    bdi { (maker) }
                }
            }
            td { @if let Some(uplink) = &uplink { bdi { (uplink) } } }
            td { @if let Some(place) = &device.place { bdi { (place) } } }
            td { (when(ui, device.last_seen)) }
        }
    }
}

/// `GET /admin/network/device?mac=…`.
pub async fn device(_who: AdminSession, context: Context) -> Response {
    let mac = context.query.get("mac").unwrap_or("").to_string();
    render_device(&context, &mac, &[], None).await
}

async fn render_device(
    context: &Context,
    mac: &str,
    problems: &[Problem],
    typed: Option<(&str, &str)>,
) -> Response {
    let Some(mac) = crate::integrations::devices::mac(mac) else {
        return redirect(ADMIN_NETWORK);
    };
    let only = mac.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                network::list(db, Some(&only))?,
                network::ports::of(db, &only, now())?,
                network::ports::wakers(db, &only)?,
                network::ports::checkers(db)?,
            ))
        })
        .await;
    let (device, ports, wakers) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok((found, ports, wakers, checkers)) => match found.into_iter().next() {
            Some(device) => {
                // The machines' latest service checks, for next time (each
                // answers from what it has, at most once a minute). This is
                // a GET, so it must stay two-step only: a plain admin
                // session (or a link someone was sent) never makes machines
                // work (audit 2026-11-30, #390).
                if matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_))) {
                    let hub = crate::machines::Hub::new(context.state.db.clone());
                    for machine in checkers {
                        if network::ports::may_ask(&machine, now()) {
                            hub.send(&machine, network::ports::request(now()).1);
                        }
                    }
                }
                (device, ports, wakers)
            }
            // Gone (or never known): any answer is shown on the list instead.
            None => {
                return match context.query.get("answer").filter(|token| {
                    token.len() <= 100
                        && token
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                }) {
                    Some(token) => redirect(&[ADMIN_NETWORK, "?answer=", token].concat()),
                    None => redirect(ADMIN_NETWORK),
                };
            }
        },
    };
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let woke = context
        .query
        .get("answer")
        .and_then(crate::machines::take_answer);
    let ui = Ui::current();
    let (name, place) = typed.unwrap_or((
        device.name.as_deref().unwrap_or(""),
        device.place.as_deref().unwrap_or(""),
    ));
    let problem_for = |field: &str| {
        problems
            .iter()
            .find(|problem| problem.field == field)
            .map(|problem| problem.text)
    };
    let suggest = network::ports::suggest_address(&device.ips);
    let main = html! {
        (problem_list(&ui, problems))
        @if let Some((ok, said)) = &woke {
            p.notice.(if *ok { "notice-done" } else { "notice-important" }) role="status" { (said) }
        }
        p { a href=(ADMIN_NETWORK) { (ui.t(Text::NetworkBack)) } }
        h1 {
            @match device.shown_name() {
                Some(shown) => { bdi { (shown) } }
                None => { (ui.t(Text::NetworkUnnamed)) }
            }
        }
        dl {
            dt { (ui.t(Text::NetworkHardwareAddress)) }
            dd { code { (device.mac) } }
            @if let Some(reported) = &device.reported {
                dt { (ui.t(Text::NetworkReportedName)) }
                dd { bdi { (reported) } }
            }
            @if let Some(by) = &device.reported_by {
                dt { (ui.t(Text::NetworkNameFromLabel)) }
                dd {
                    @match by {
                        NameSource::Source(source) => { bdi { (source) } }
                        NameSource::Container(machine) => { (ui.t(Text::NetworkNameFromContainer)) (' ') bdi { (machine) } }
                        NameSource::Mdns(machine) => { (ui.t(Text::NetworkNameFromMdns)) (' ') bdi { (machine) } }
                        NameSource::Ptr(machine) => { (ui.t(Text::NetworkNameFromPtr)) (' ') bdi { (machine) } }
                    }
                }
            }
            @if !device.ips.is_empty() {
                dt { (ui.t(Text::NetworkColAddresses)) }
                dd { @for ip in &device.ips { code { (ip) } (' ') } }
            }
            @if let Some(kind) = device.kind {
                dt { (ui.t(Text::NetworkColKind)) }
                dd { (ui.t(kind_text(kind))) }
            }
            @if device.private_address() {
                dt { (ui.t(Text::NetworkMaker)) }
                dd { (ui.t(Text::NetworkMakerPrivate)) }
            } @else if let Some(maker) = &device.maker {
                dt { (ui.t(Text::NetworkMaker)) }
                dd { bdi { (maker) } }
                dt { (ui.t(Text::NetworkMakerFromLabel)) }
                dd {
                    @match &device.maker_by {
                        Some(source) => { bdi { (source) } }
                        None => { (ui.t(Text::NetworkMakerFromList)) }
                    }
                }
            }
            @if let Some(signal) = device.signal {
                dt { (ui.t(Text::NetworkSignal)) }
                dd { (signal) (' ') (ui.t(Text::NetworkDbm)) }
            }
            dt { (ui.t(Text::NetworkSeenBy)) }
            dd {
                @for (index, source) in device.sources.iter().enumerate() {
                    @if index > 0 { (',') (' ') }
                    (source)
                }
            }
            @if !ports.is_empty() {
                dt { (ui.t(Text::NetworkAnswersOn)) }
                dd {
                    @for port in &ports {
                        (network::ports::port_name(*port).unwrap_or_default()) (' ') code { (port) }
                        @if let Some(ip) = suggest {
                            (' ') a href=(uptime_link(ip, *port, device.shown_name())) { (ui.t(Text::NetworkSuggestUptime)) }
                            @if let Some(kind) = network::ports::app_kind(*port) {
                                (' ') a href=(app_link(kind, ip, *port, device.shown_name())) { (ui.t(Text::NetworkSuggestApp)) }
                            }
                        }
                        br;
                    }
                    small { (ui.t(Text::NetworkAnswersOnHint)) }
                }
            }
            dt { (ui.t(Text::NetworkFirstSeen)) }
            dd { (when(&ui, device.first_seen)) }
            dt { (ui.t(Text::NetworkColLastSeen)) }
            dd { (when(&ui, device.last_seen)) }
        }
        form method="post" action=(ADMIN_NETWORK_DEVICE) novalidate {
            (hidden_field("mac", &device.mac))
            (text_field(&ui, &TextField {
                name: "name",
                label: Text::NetworkNameLabel,
                hint: Some(Text::NetworkNameHint),
                value: name,
                problem: problem_for("name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(&ui, &TextField {
                name: "place",
                label: Text::NetworkPlaceLabel,
                hint: Some(Text::NetworkPlaceHint),
                value: place,
                problem: problem_for("place"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (checkboxes(&ui, "known", Text::NetworkKnownLegend, &[Checkbox {
                value: "1".to_string(),
                label: ui.t(Text::NetworkKnownLabel).into_owned(),
                checked: device.known,
            }], Text::NoGroupsToChoose))
            (submit_button(&ui, Text::NetworkSaveButton))
        }
        @if !wakers.is_empty() {
            (crate::web::ui::section(&ui, "network-wake", Text::NetworkWakeHeading, Some(html! { (ui.t(Text::NetworkWakeHint)) }), html! {
            @if two_step {
                form method="post" action=(ADMIN_NETWORK_WAKE) {
                    (hidden_field("mac", &device.mac))
                    p {
                        label for="wake-machine" { (ui.t(Text::NetworkWakeMachine)) }
                        select.text-input id="wake-machine" name="machine" {
                            @for (id, name) in &wakers {
                                option value=(id) { (name) }
                            }
                        }
                    }
                    (secondary_button(&ui, Text::NetworkWakeButton, None))
                }
            } @else {
                p { (ui.t(Text::NetworkWakeNeedsTwoStep)) }
            }
            }))
        }
        (crate::web::ui::section(&ui, "network-forget", Text::NetworkForgetHeading, Some(html! { (ui.t(Text::NetworkForgetHint)) }), html! {
        form method="post" action=(ADMIN_NETWORK_FORGET) {
            (hidden_field("mac", &device.mac))
            (secondary_button(&ui, Text::NetworkForgetButton, None))
        }
        }))
    };
    page(&ui, Text::NetworkTitle, !problems.is_empty(), main)
}

fn log(
    db: &rusqlite::Connection,
    admin: &AdminSession,
    at: i64,
    from: std::net::IpAddr,
    words: &str,
) -> rusqlite::Result<()> {
    record_admin_change(
        db,
        at,
        admin,
        Event::SettingChanged,
        network::LOG_SUBJECT,
        Some(("", words)),
        from,
    )?;
    crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
        network::co_admin_words(co_admin, words)
    })?;
    Ok(())
}

/// `POST /admin/network/device`: the admin's name, place and "known".
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(mac) = crate::integrations::devices::mac(answer(&answers, "mac")) else {
        return redirect(ADMIN_NETWORK);
    };
    let name = answer(&answers, "name").to_string();
    let place = answer(&answers, "place").to_string();
    let known = answers.all("known").any(|value| value == "1");
    let mut problems = Vec::new();
    if name.trim().chars().count() > network::MAX_NAME_CHARS {
        problems.push(Problem {
            field: "name",
            text: Text::NetworkNameTooLong,
        });
    }
    if place.trim().chars().count() > network::MAX_PLACE_CHARS {
        problems.push(Problem {
            field: "place",
            text: Text::NetworkPlaceTooLong,
        });
    }
    if !problems.is_empty() {
        return render_device(&context, &mac, &problems, Some((&name, &place))).await;
    }
    let (from, at) = (context.from, now());
    let target = mac.clone();
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let saved = network::save(&db, &target, name.trim(), place.trim(), known)?;
            if saved {
                log(&db, &who, at, from, &network::saved_log(&target))?;
            }
            db.commit()?;
            Ok(saved)
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_NETWORK, "?notice=saved"].concat()),
        Ok(false) => redirect(ADMIN_NETWORK),
    }
}

/// `POST /admin/network/forget`.
pub async fn forget(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(mac) = crate::integrations::devices::mac(answer(&answers, "mac")) else {
        return redirect(ADMIN_NETWORK);
    };
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            if network::forget(&db, &mac)? {
                log(&db, &who, at, from, &network::forgot_log(&mac))?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_NETWORK, "?notice=forgotten"].concat()),
    }
}

/// `POST /admin/network/gone` (f153): how many days a known device may be
/// away before it is alerted. Anything but 0 to 90 changes nothing.
pub async fn save_gone(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Ok(days) = answer(&answers, "days").trim().parse::<i64>() else {
        return redirect(ADMIN_NETWORK);
    };
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let saved = network::gone_days(&db)? != days && network::set_gone_days(&db, days)?;
            if saved {
                log(&db, &who, at, from, &network::gone_days_log(days))?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_NETWORK, "?notice=gone"].concat()),
    }
}

/// `POST /admin/network/wake` (step 52, f154): a two-step admin, who
/// confirms it's them, asks a machine that allows `wake` and has seen this
/// device to send it a wake packet. Logged; a Co-Admin's is told to the owner.
pub async fn wake(
    who: crate::auth::TwoStepAdminSession,
    crate::web::confirm::Confirmed(posted): crate::web::confirm::Confirmed,
) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    let Some(mac) = crate::integrations::devices::mac(answer(&answers, "mac")) else {
        return redirect(ADMIN_NETWORK);
    };
    let machine = answer(&answers, "machine").to_string();
    let back = |ok: bool, said: String| {
        let token = crate::machines::keep_answer(ok, said);
        redirect(&[ADMIN_NETWORK_DEVICE, "?mac=", &mac, "&answer=", &token].concat())
    };
    let (lookup_mac, lookup_machine) = (mac.clone(), machine.clone());
    let may = context
        .state
        .db
        .read(move |db| {
            let wakers = network::ports::wakers(db, &lookup_mac)?;
            Ok(wakers.into_iter().find(|(id, _)| *id == lookup_machine))
        })
        .await;
    let name = match may {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(None) => {
            return back(
                false,
                crate::machines::words::WAKE_NOT_FROM_THERE.to_string(),
            );
        }
        Ok(Some((_, name))) => name,
    };
    // The wake and its log entry run on their own, so a browser that goes
    // away can't leave a wake unlogged (as container actions do).
    let db = context.state.db.clone();
    let (from, logged_mac) = (context.from, mac.clone());
    let done = tokio::spawn(async move {
        let came = crate::machines::Hub::new(db.clone())
            .wake(&machine, &logged_mac)
            .await;
        let at = now();
        let what = crate::machines::words::outcome_log(
            &crate::machines::words::wake_log(&logged_mac),
            &came,
        );
        let sent = matches!(came, crate::machines::Answer::Done(_));
        let logged = db
            .call(move |db| {
                crate::auth::record_admin_change(
                    db,
                    at,
                    &admin,
                    Event::SettingChanged,
                    crate::machines::words::LOG_SUBJECT,
                    Some((&name, &what)),
                    from,
                )?;
                crate::auth::tell_admin(db, admin.account_id(), at, |co_admin| {
                    crate::machines::words::co_admin_wake(co_admin, &name, &logged_mac, sent)
                })?;
                Ok(())
            })
            .await;
        if let Err(error) = logged {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
        }
        came
    })
    .await;
    let came = done.unwrap_or(crate::machines::Answer::NoAnswer);
    let (ok, said) = crate::machines::words::answer(&came);
    back(ok, said)
}

/// The host part of an address in a link: IPv6 in brackets.
fn host_text(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => ["[", &v6.to_string(), "]"].concat(),
    }
}

/// Settings → Uptime with a TCP check filled in for this port (#74).
fn uptime_link(ip: std::net::IpAddr, port: u16, name: Option<&str>) -> String {
    use network::ports::query_value;
    [
        ADMIN_UPTIME_NEW,
        "?kind=tcp&host=",
        &query_value(&ip.to_string()),
        "&port=",
        &port.to_string(),
        "&name=",
        &query_value(name.unwrap_or_default()),
        "#checks",
    ]
    .concat()
}

/// Settings → App connections with this app filled in (#74).
fn app_link(kind: &str, ip: std::net::IpAddr, port: u16, name: Option<&str>) -> String {
    use network::ports::query_value;
    [
        ADMIN_CONNECTIONS,
        "?kind=",
        kind,
        "&host=",
        &query_value(&host_text(ip)),
        "&port=",
        &port.to_string(),
        "&name=",
        &query_value(name.unwrap_or_default()),
        "#connection-form",
    ]
    .concat()
}
