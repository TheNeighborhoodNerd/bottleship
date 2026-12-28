//! Settings → Network settings (step 44), and the page of one device on the home
//! network, from the routers and controllers Bottleship is connected to. Admins only: names
//! and addresses are household members' data. An admin names a device, puts
//! it in a place, marks it known, or forgets it.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, record_admin_change};
use crate::integrations::devices::Kind;
use crate::network::{self, NameSource};
use crate::web::clock::Moment;
use crate::web::pages::common::{
    ADMIN_CONNECTIONS, ADMIN_NETWORK, ADMIN_NETWORK_DEVICE, ADMIN_NETWORK_FORGET,
    ADMIN_NETWORK_GONE, ADMIN_NETWORK_HISTORY_DAYS, ADMIN_NETWORK_HISTORY_FORGET,
    ADMIN_NETWORK_MAP, ADMIN_NETWORK_WAKE, ADMIN_UPTIME_NEW, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Checkbox, InputKind, NoticeKind, Problem, TextField, Ui, checkboxes, danger_button,
    hidden_field, notice, page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, PostedList, now};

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

/// What to connect when nothing lists devices yet (#682): each app that does,
/// as a link to its add form. The same words on this page and the map.
pub(crate) fn add_a_source(ui: &Ui, apps: &[(String, String)]) -> Markup {
    let has = |wanted: &str| apps.iter().any(|(key, _)| key == wanted);
    html! {
        (ui.t(Text::NetworkNoSources)) (' ')
        @for (index, (key, name)) in apps.iter().enumerate() {
            @if index > 0 { (',') (' ') }
            a href=([ADMIN_CONNECTIONS, "?kind=", key, "#connection-form"].concat()) { (name) }
        }
        ('.')
        // Two UniFi entries: the console's name says which devices it is for.
        @if has("unifi") && has("unifi-os") {
            (' ') (ui.t(Text::NetworkSourceUnifi))
        }
        (' ') (ui.t(Text::NetworkSourceModem))
    }
}

/// `GET /admin/network`: where the devices come from, what Bottleship says
/// about them and how long it remembers. The devices themselves are on
/// Network in the main menu ([`super::network_map`]).
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let answered = context
        .query
        .get("answer")
        .and_then(crate::machines::take_answer);
    let message = match context.query.get("notice") {
        Some("gone") => Some((NoticeKind::Done, Text::NetworkGoneSavedNotice)),
        Some("history") => Some((NoticeKind::Done, Text::NetworkHistorySavedNotice)),
        Some("history-forgotten") => Some((NoticeKind::Done, Text::NetworkHistoryForgottenNotice)),
        _ => None,
    };
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                network::sources(db)?,
                network::source_apps(db)?,
                network::full(db)?,
                network::gone_days(db)?,
                network::history::days(db)?,
            ))
        })
        .await;
    let (sources, apps, full, gone_days, history_days) = match found {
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
        // The map is a Ghostship page (2026-12-18): no way there until a
        // machine is paired; the sources here still work without one.
        @if ui.shell.ghostship.paired {
            p { a.button.button-secondary href=(ADMIN_NETWORK_MAP) { (ui.t(Text::NetworkOpenMapLink)) } }
        }
        (crate::web::ui::section(&ui, "network-sources", Text::NetworkSourcesHeading, None, html! {
        @if sources.is_empty() {
            p { (add_a_source(&ui, &apps)) }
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
                input.text-input.short-input type="text" #gone-days name="days" inputmode="numeric" pattern="[0-9]{1,2}" maxlength="2" aria-describedby="gone-days-hint" value=(gone_days);
            }
            (submit_button(&ui, Text::NetworkGoneSave))
        }
        }))
        (crate::web::ui::section(&ui, "network-history", Text::NetworkHistoryHeading, None, html! {
        form method="post" action=(ADMIN_NETWORK_HISTORY_DAYS) {
            div.field {
                label.label for="history-days" { (ui.t(Text::NetworkHistoryLabel)) }
                p.hint #history-days-hint { (ui.t(Text::NetworkHistoryHint)) }
                input.text-input.short-input type="text" #history-days name="days" inputmode="numeric" pattern="[0-9]{1,3}" maxlength="3" aria-describedby="history-days-hint" value=(history_days);
            }
            (submit_button(&ui, Text::NetworkHistorySave))
        }
        form method="post" action=(ADMIN_NETWORK_HISTORY_FORGET) {
            (danger_button(&ui, Text::NetworkHistoryForget))
        }
        }))
    };
    page(&ui, Text::NetworkTitle, false, main)
}

/// What a device hangs from and what hangs from it, as the map draws it:
/// each as its link and the name it is shown by.
#[derive(Default)]
struct Connections {
    through: Option<(String, String)>,
    to_it: Vec<(String, String)>,
}

fn connections(devices: &[network::Listed], mac: &str) -> Connections {
    let tree = super::network_map::tree(devices);
    let link = |device: &network::Listed| {
        (
            super::network_map::device_link(device),
            super::network_map::shown_name(device).to_string(),
        )
    };
    let mut found = Connections::default();
    for below in [&tree.under, &tree.on] {
        for (&above, under) in below {
            if above == mac {
                found.to_it.extend(under.iter().map(|device| link(device)));
            } else if under.iter().any(|device| device.mac == mac) {
                found.through = devices.iter().find(|d| d.mac == above).map(link);
            }
        }
    }
    found.to_it.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

/// The device page's "Connections" (#594). In the map's side panel the links
/// open in the panel, with a Back button (`network-panel.js`).
fn connections_section(ui: &Ui, links: &Connections) -> Markup {
    html! {
        section.net-conn {
            h2 { (ui.t(Text::NetworkConnections)) }
            @if let Some((href, name)) = &links.through {
                p { (ui.t(Text::NetworkConnectedThrough)) (' ') a href=(href) { bdi { (name) } } }
            }
            @if !links.to_it.is_empty() {
                p {
                    (ui.t_with(Text::NetworkConnectedToIt, &links.to_it.len().to_string()))
                    @for (href, name) in &links.to_it { (' ') a href=(href) { bdi { (name) } } }
                }
            } @else if links.through.is_none() {
                p { (ui.t(Text::NetworkConnectedNothing)) }
            }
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
    typed: Option<(&str, &str, &str)>,
) -> Response {
    let Some(mac) = crate::integrations::devices::mac(mac) else {
        return redirect(ADMIN_NETWORK);
    };
    let only = mac.clone();
    let only_mac = mac.clone();
    let found = context
        .state
        .db
        .read(move |db| {
            Ok((
                // Everyone, for what this one is connected to (#594).
                network::list(db, None)?,
                network::ports::answers(db, &only, now())?,
                network::ports::wakers(db, &only)?,
                network::ports::checkers(db)?,
                network::ports::ssh_line(db, &only, now())?,
                network::ports::certs(db, &only, now())?,
                network::switches::of_device(db, &only, now())?,
                (
                    network::own::notes(db, &only)?,
                    network::watched::is(db, &only)?,
                    network::watched::known(db, &only)?,
                ),
                network::tags::list(db)?,
                network::tags::memberships(db)?
                    .remove(&only)
                    .unwrap_or_default(),
            ))
        })
        .await;
    let (
        device,
        ports,
        wakers,
        ssh_line,
        certs,
        plugged,
        (kept_notes, watched, offline_known),
        tags,
        ticked,
        links,
    ) = match found {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok((found, ports, wakers, checkers, ssh_line, certs, plugged, notes, tags, ticked)) => {
            let links = connections(&found, &only_mac);
            match found.into_iter().find(|device| device.mac == only_mac) {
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
                    (
                        device, ports, wakers, ssh_line, certs, plugged, notes, tags, ticked, links,
                    )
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
            }
        }
    };
    let two_step = matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)));
    let woke = context
        .query
        .get("answer")
        .and_then(crate::machines::take_answer);
    let ui = Ui::current();
    let (name, place, notes) = typed.unwrap_or((
        device.name.as_deref().unwrap_or(""),
        device.place.as_deref().unwrap_or(""),
        kept_notes.as_deref().unwrap_or(""),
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
        p { a href=(ADMIN_NETWORK_MAP) { (ui.t(Text::NetworkBack)) } }
        h1 {
            @match device.shown_name() {
                Some(shown) => { bdi { (shown) } }
                None => { (ui.t(Text::NetworkUnnamed)) }
            }
        }
        (connections_section(&ui, &links))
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
            @if device.now.network.is_some() || device.now.vlan.is_some() {
                dt { (ui.t(Text::NetworkOnNetwork)) }
                dd { (super::network_map::network_words(&ui, &device.now)) }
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
            @if !device.announced.is_empty() {
                dt { (ui.t(Text::NetworkAnnounced)) }
                dd {
                    ul.kind-pills {
                        @for word in device.announced.iter().filter_map(|word| announced_text(word)) {
                            li { (ui.t(word)) }
                        }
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
                        (port.name) (' ') code { (port.port) }
                        @if port.recognised {
                            (' ') span.port-recognised title=(ui.t(Text::NetworkRecognisedHint)) { (ui.t(Text::NetworkRecognised)) }
                        }
                        @if let Some(ip) = suggest {
                            (' ') a href=(uptime_link(ip, port.port, device.shown_name())) { (ui.t(Text::NetworkSuggestUptime)) }
                            @if let Some(kind) = port.kind {
                                (' ') a href=(app_link(kind, ip, port.port, device.shown_name())) { (ui.t(Text::NetworkSuggestApp)) }
                            }
                        }
                        br;
                    }
                    small { (ui.t(Text::NetworkAnswersOnHint)) }
                }
            }
            @if let Some((switch, port)) = &plugged {
                dt { (ui.t(Text::NetworkPluggedInto)) }
                dd {
                    bdi { (switch) } (',') (' ') (ui.t(Text::NetworkSwitchPort)) (' ') bdi { (port) }
                    br;
                    small { (ui.t(Text::NetworkPluggedHint)) }
                }
            }
            @if !certs.is_empty() {
                dt { (ui.t(Text::NetworkCertificate)) }
                dd {
                    @for cert in &certs {
                        bdi { (cert.subject) }
                        br;
                        small {
                            (ui.t(Text::NetworkCertPort)) (' ') code { (cert.port) }
                            @if !cert.issuer.is_empty() { (',') (' ') (ui.t(Text::NetworkCertIssuedBy)) (' ') bdi { (cert.issuer) } }
                            (',') (' ')
                            @match network::ports::cert_stage(cert.ends, now()) {
                                3 => { (ui.t(Text::NetworkCertEnded)) }
                                0 => { (ui.t(Text::NetworkCertEnds)) }
                                _ => { (ui.t(Text::NetworkCertEndsSoon)) }
                            }
                            (' ') time datetime=(network::ports::day_text(cert.ends)) { (network::ports::day_text(cert.ends)) }
                        }
                        br;
                    }
                    small { (ui.t(Text::NetworkCertHint)) }
                }
            }
            @if let Some(line) = &ssh_line {
                dt { (ui.t(Text::NetworkSshSays)) }
                dd {
                    @if let Some(found) = network::recog::ssh(line) {
                        @if let Some(software) = &found.software { bdi { (software) } }
                        @if let (Some(_), Some(_)) = (&found.software, &found.system) { (' ') (ui.t(Text::NetworkSshOn)) (' ') }
                        @if let Some(system) = &found.system { bdi { (system) } }
                        br;
                    }
                    small { code { (line) } }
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
            div.field.field-has-problem[problem_for("notes").is_some()] {
                label.label for="notes" { (ui.t(Text::NetworkNotesLabel)) }
                p.hint id="notes-hint" { (ui.t(Text::NetworkNotesHint)) }
                @if let Some(problem) = problem_for("notes") {
                    (crate::web::ui::field_problem(&ui, Some("notes-problem"), problem))
                }
                textarea.text-input #notes name="notes" rows="4" aria-describedby="notes-hint"
                    aria-invalid=[problem_for("notes").map(|_| "true")] { (notes) }
            }
            @if !tags.is_empty() {
                fieldset.field {
                    legend.label { (ui.t(Text::MonitorTagsWord)) }
                    div.choices {
                        @for tag in &tags {
                            @let id = ["device-tag-", &tag.id.to_string()].concat();
                            div.choice {
                                input type="checkbox" id=(id) name="tag" value=(tag.id) checked[ticked.contains(&tag.id)];
                                label for=(id) { span class=(crate::web::pages::monitor::tag_class(tag)) { (tag.name) } }
                            }
                        }
                    }
                }
            }
            div.field.field-has-problem[problem_for("new_tag").is_some()] {
                label.label for="new-tag" { (ui.t(Text::MonitorNewTag)) }
                @if let Some(problem) = problem_for("new_tag") {
                    (crate::web::ui::field_problem(&ui, Some("new-tag-problem"), problem))
                }
                input.text-input #new-tag type="text" name="new_tag" maxlength=(crate::uptime::groups::MOST_NAME_CHARS) autocomplete="off";
            }
            div.field {
                label.label for="new-tag-colour" { (ui.t(Text::MonitorTagColour)) }
                select.text-input #new-tag-colour name="new_tag_colour" {
                    @for colour in crate::uptime::groups::COLOURS { option value=(colour) { (colour) } }
                }
            }
            (checkboxes(&ui, "known", Text::NetworkKnownLegend, &[Checkbox {
                value: "1".to_string(),
                label: ui.t(Text::NetworkKnownLabel).into_owned(),
                checked: device.known,
            }], Text::NoGroupsToChoose))
            (checkboxes(&ui, "watched", Text::NetworkWatchedLegend, &[Checkbox {
                value: "1".to_string(),
                label: ui.t(Text::NetworkWatchedLabel).into_owned(),
                checked: watched,
            }], Text::NoGroupsToChoose))
            @match offline_known {
                network::watched::Known::Soon => {}
                network::watched::Known::Late => { p.hint { (ui.t(Text::NetworkWatchedLate)) } }
                network::watched::Known::Never => { p.hint { (ui.t(Text::NetworkWatchedNever)) } }
            }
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

pub(super) fn log(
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
pub async fn save(who: AdminSession, posted: PostedList) -> Response {
    let PostedList { context, answers } = posted;
    let Some(mac) = crate::integrations::devices::mac(answer(&answers, "mac")) else {
        return redirect(ADMIN_NETWORK);
    };
    let ticked: Vec<i64> = answers
        .all("tag")
        .take(usize::try_from(crate::uptime::groups::MOST).unwrap_or(0))
        .filter_map(|id| id.parse().ok())
        .collect();
    let new_tag = answer(&answers, "new_tag").to_string();
    let colour = answer(&answers, "new_tag_colour").to_string();
    let name = answer(&answers, "name").to_string();
    let place = answer(&answers, "place").to_string();
    let known = answers.all("known").any(|value| value == "1");
    let watched = answers.all("watched").any(|value| value == "1");
    let notes = answer(&answers, "notes").to_string();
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
    if network::own::clean_notes(&notes)
        .is_some_and(|notes| notes.chars().count() > network::own::MAX_NOTES_CHARS)
    {
        problems.push(Problem {
            field: "notes",
            text: Text::NetworkNotesTooLong,
        });
    }
    if !problems.is_empty() {
        return render_device(&context, &mac, &problems, Some((&name, &place, &notes))).await;
    }
    let (from, at) = (context.from, now());
    let target = mac.clone();
    let kept = (mac, name.clone(), place.clone(), notes.clone());
    let saved = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            let saved = network::save(&db, &target, name.trim(), place.trim(), known)?;
            if saved {
                network::own::set_notes(&db, &target, &notes)?;
                network::watched::set(&db, &target, watched, at)?;
                // Refused: nothing of this form is saved.
                if network::tags::set(&db, &target, &ticked, &new_tag, &colour)?.is_err() {
                    return Ok(None);
                }
                log(&db, &who, at, from, &network::saved_log(&target))?;
            }
            db.commit()?;
            Ok(Some(saved))
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(Some(true)) => redirect(&[ADMIN_NETWORK_MAP, "?notice=saved"].concat()),
        Ok(Some(false)) => redirect(ADMIN_NETWORK),
        Ok(None) => {
            let problem = [Problem {
                field: "new_tag",
                text: Text::NetworkTagRefused,
            }];
            render_device(
                &context,
                &kept.0,
                &problem,
                Some((&kept.1, &kept.2, &kept.3)),
            )
            .await
        }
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
        Ok(()) => redirect(&[ADMIN_NETWORK_MAP, "?notice=forgotten"].concat()),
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

/// `POST /admin/network/history`: how many days of network history to keep
/// (0 to 365; 0 records nothing). Anything else changes nothing.
pub async fn save_history(who: AdminSession, posted: Posted) -> Response {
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
            let saved =
                network::history::days(&db)? != days && network::history::set_days(&db, days)?;
            if saved {
                log(&db, &who, at, from, &network::history::days_log(days))?;
            }
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_NETWORK, "?notice=history"].concat()),
    }
}

/// `POST /admin/network/history/forget`: asks first, then drops all of it.
pub async fn forget_history(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if answer(&answers, "sure") != "1" {
        let ui = Ui::current();
        let main = html! {
            h1 { (ui.t(Text::NetworkHistoryForget)) }
            (notice(&ui, NoticeKind::Important, Text::NetworkHistoryForgetAsk))
            form method="post" action=(ADMIN_NETWORK_HISTORY_FORGET) {
                (hidden_field("sure", "1"))
                (danger_button(&ui, Text::NetworkHistoryForget))
            }
            p { a href=(ADMIN_NETWORK) { (ui.t(Text::CancelLink)) } }
        };
        return page(&ui, Text::NetworkHistoryForget, false, main);
    }
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let db = db.transaction()?;
            network::history::forget_all(&db)?;
            log(&db, &who, at, from, network::history::FORGOT_LOG)?;
            db.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&[ADMIN_NETWORK, "?notice=history-forgotten"].concat()),
    }
}

/// `POST /admin/network/wake` (step 52, f154): a two-step admin, who
/// confirms it's them, asks a machine that allows `wake` and has seen this
/// device to send it a wake packet. Logged; a Co-Admin's is told to the owner.
pub async fn wake(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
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
pub(crate) fn app_link(kind: &str, ip: std::net::IpAddr, port: u16, name: Option<&str>) -> String {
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

/// The label for a multicast DNS kinds word, if it is one.
pub(crate) fn announced_text(word: &str) -> Option<Text> {
    Some(match word {
        "printer" => Text::NetworkAnnouncedPrinter,
        "scanner" => Text::NetworkAnnouncedScanner,
        "cast" => Text::NetworkAnnouncedCast,
        "airplay" => Text::NetworkAnnouncedAirplay,
        "speaker" => Text::NetworkAnnouncedSpeaker,
        "homekit" => Text::NetworkAnnouncedHomekit,
        "hue" => Text::NetworkAnnouncedHue,
        "home_assistant" => Text::NetworkAnnouncedHomeAssistant,
        "matter" => Text::NetworkAnnouncedMatter,
        "esphome" => Text::NetworkAnnouncedEsphome,
        "computer" => Text::NetworkAnnouncedComputer,
        "apple" => Text::NetworkAnnouncedApple,
        "files" => Text::NetworkAnnouncedFiles,
        "screen_sharing" => Text::NetworkAnnouncedScreenSharing,
        "ssh" => Text::NetworkAnnouncedSsh,
        _ => return None,
    })
}

#[cfg(test)]
mod announced_tests {
    #[test]
    fn every_kinds_word_has_a_label() {
        for word in ghostship_proto::kinds::KINDS {
            assert!(super::announced_text(word).is_some(), "{word}");
        }
        assert!(super::announced_text("<script>").is_none());
    }
}
