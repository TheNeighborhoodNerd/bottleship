//! The Mail page (roadmap step 16, f14): connect a mail service, send a test
//! email, or stop sending. Email is optional; Bottleship works without it.
//!
//! Any admin can see the page, but every change needs an admin signed in
//! with two-factor (E6, 2026-11-15): whoever controls mail controls the
//! password-reset links.
//!
//! Changing or forgetting the mail service is the Admin's alone: it is the
//! Admin's own mail account, and it carries everyone's reset links, the
//! Admin's too (2026-11-22, #193). Sending a test is the Admin's too, and
//! counts with invite emails (audit 2026-11-30, #390).

use crate::web::confirm::Confirmed;
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, Session, TwoStepAdminSession};
use crate::mail::{
    MailError, MailSettings, Message, PRESETS, Security, fingerprint_text, parse_address, preset,
};
use crate::web::clock::Moment;
use crate::web::form::FormAnswers;
use crate::web::pages::common::{
    ADMIN_MAIL, ADMIN_MAIL_FORGET, ADMIN_MAIL_TEST, answer, error_page, is_owner, owner_only,
    problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Choice, InputKind, NoticeKind, Problem, TextField, Ui, choices, labelled_value, notice, page,
    problem_list, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// How the server's certificate is checked.
const CERTIFICATE: [Choice; 2] = [
    Choice {
        value: "system",
        label: Text::MailCertificateSystem,
    },
    Choice {
        value: "trust",
        label: Text::MailCertificateTrust,
    },
];

/// The two kinds of encrypted connection (E8: there is no plain one).
const SECURITY: [Choice; 2] = [
    Choice {
        value: "starttls",
        label: Text::MailSecurityStartTls,
    },
    Choice {
        value: "tls",
        label: Text::MailSecurityTls,
    },
];

fn preset_name(key: &str) -> Text {
    match key {
        "fastmail" => Text::MailPresetFastmail,
        "gmail" => Text::MailPresetGmail,
        "icloud" => Text::MailPresetIcloud,
        "outlook" => Text::MailPresetOutlook,
        "proton" => Text::MailPresetProton,
        "zoho" => Text::MailPresetZoho,
        "own" => Text::MailPresetOwn,
        _ => Text::MailPresetOther,
    }
}

/// `GET /admin/mail`. `?preset=fastmail` fills the form in for that service.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("saved") => Some((NoticeKind::Done, Text::MailSavedNotice)),
        Some("test_sent") => Some((NoticeKind::Done, Text::MailTestSentNotice)),
        Some("test_failed") => Some((NoticeKind::Important, Text::MailTestFailedNotice)),
        Some("test_too_many") => Some((NoticeKind::Important, Text::MailTestTooMany)),
        Some("forgotten") => Some((NoticeKind::Done, Text::MailForgottenNotice)),
        Some("owner_only") => Some((NoticeKind::Important, Text::OwnerOnlyNotice)),
        _ => None,
    };
    render(&context, message, None, &[]).await
}

async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    typed: Option<&FormAnswers>,
    problems: &[Problem],
) -> Response {
    let mail = &context.state.mail;
    let saved = match mail.settings().await {
        Ok(saved) => saved,
        Err(error) => return failed(&error),
    };
    let zone = match context.state.auth.site_settings().await {
        Ok(site) => crate::auth::time_zone(&site.time_zone).unwrap_or(jiff::tz::TimeZone::UTC),
        Err(error) => return server_error(error),
    };
    let can_change = matches!(context.session, Some(Session::TwoStepAdmin(_)));
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    let chosen = context.query.get("preset").and_then(preset);
    let form = FormValues::new(
        saved.as_ref(),
        chosen.map(|p| p.key),
        typed,
        context.host.as_deref().unwrap_or(""),
    );
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::MailTitle), crate::web::ui::PageHead::lead(ui.t(Text::MailIntro)).more(ui.t(Text::MailIntroMore))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if !can_change {
            (crate::web::ui::two_factor_gate(&ui, Text::MailNeedsTwoStep))
        }
        (status_section(&ui, saved.as_ref(), &zone))
        (crate::web::ui::gated(&ui, can_change, html! {
            (crate::web::ui::section(&ui, "service-heading", Text::MailServiceHeading, None, html! {
                @if !owner {
                    p.hint { (ui.t(Text::OwnerOnlyHint)) }
                } @else {
                    // With a service saved, one line names it and Edit opens
                    // the form on its own address, so a password box is
                    // never in view by default (#524).
                    @let editing = saved.is_none() || context.query.get("edit") == Some("1")
                        || problems.iter().any(|problem| problem.field != "to") || context.query.get("preset").is_some();
                    @if !editing {
                        p {
                            @if let Some(saved) = &saved {
                                (ui.t_with(Text::MailNowService, &format!("{}:{}", saved.host, saved.port)))
                            }
                            (' ')
                            a href="/admin/mail?edit=1#service-heading" { (ui.t(Text::MailEditLink)) }
                        }
                    } @else {
                    p { (ui.t(Text::MailPresetsIntro)) }
                    // One row of buttons, the chosen one marked (#201: was a
                    // bulleted list, plus a "Service: …" line).
                    nav.row-tools.preset-picker aria-labelledby="service-heading" {
                        @for preset in PRESETS {
                            a.button.button-secondary href=(format!("/admin/mail?preset={}#service-heading", preset.key))
                                aria-current=[(preset.key == form.preset).then_some("true")] {
                                (ui.t(preset_name(preset.key)))
                            }
                        }
                    }
                    (settings_form(&ui, &form, saved.is_some(), problems))
                    }
                }
            }))
            @if saved.is_some() {
                @if owner {
                    (test_section(&ui, typed, problems))
                }
                @if owner {
                    (crate::web::ui::section(&ui, "forget-heading", Text::MailForgetHeading, Some(html! { (ui.t(Text::MailForgetIntro)) }), html! {
                        form method="post" action=(ADMIN_MAIL_FORGET) {
                            (crate::web::ui::danger_button(&ui, Text::MailForgetButton))
                        }
                    }))
                }
            }
        }))
    };
    page(&ui, Text::MailTitle, !problems.is_empty(), main)
}

fn status_section(ui: &Ui, saved: Option<&MailSettings>, zone: &jiff::tz::TimeZone) -> Markup {
    crate::web::ui::section(
        ui,
        "status-heading",
        Text::MailStatusHeading,
        None,
        html! {
            @match saved {
                None => p { (ui.t(Text::MailNotSetUp)) },
                Some(saved) => {
                    (labelled_value(ui, Text::MailServerLabel, &format!("{}:{}", saved.host, saved.port)))
                    @if let Some(trusted) = &saved.trusted_certificate {
                        (labelled_value(ui, Text::MailTrustedCertificateLabel, &fingerprint_text(trusted)))
                    }
                    @if let Some(at) = saved.last_sent_at {
                        @let when = Moment::in_zone(at, zone);
                        (labelled_value(ui, Text::MailLastSentLabel, &when.shown))
                    }
                    @if let Some(problem) = &saved.last_problem {
                        (notice(ui, NoticeKind::Important, Text::MailLastProblemNotice))
                        p { code { (problem) } }
                    }
                }
            }
        },
    )
}

/// What the settings form shows: typed answers after a problem, else the
/// chosen preset, else what is saved.
struct FormValues {
    preset: String,
    host: String,
    port: String,
    security: &'static str,
    username: String,
    from_address: String,
    from_name: String,
    link_address: String,
    /// "system" or "trust".
    certificate: &'static str,
}

/// The certificate choice's form value.
fn certificate_value(trust: bool) -> &'static str {
    if trust { "trust" } else { "system" }
}

impl FormValues {
    fn new(
        saved: Option<&MailSettings>,
        chosen: Option<&str>,
        typed: Option<&FormAnswers>,
        here: &str,
    ) -> Self {
        if let Some(typed) = typed {
            return Self {
                preset: answer(typed, "preset").to_string(),
                host: answer(typed, "host").to_string(),
                port: answer(typed, "port").to_string(),
                security: Security::from_key(answer(typed, "security"))
                    .unwrap_or(Security::StartTls)
                    .key(),
                username: answer(typed, "username").to_string(),
                from_address: answer(typed, "from_address").to_string(),
                from_name: answer(typed, "from_name").to_string(),
                link_address: answer(typed, "link_address").to_string(),
                certificate: certificate_value(answer(typed, "certificate") == "trust"),
            };
        }
        let keep = |pick: fn(&MailSettings) -> String| saved.map(pick).unwrap_or_default();
        if let Some(chosen) = chosen.and_then(preset) {
            return Self {
                preset: chosen.key.to_string(),
                host: chosen.host.to_string(),
                port: chosen.port.to_string(),
                security: chosen.security.key(),
                username: keep(|s| s.username.clone()),
                from_address: keep(|s| s.from_address.clone()),
                from_name: keep(|s| s.from_name.clone()),
                link_address: saved.map_or_else(|| here.to_string(), |s| s.link_address.clone()),
                // Proton Mail Bridge always makes its own certificate.
                certificate: certificate_value(chosen.key == "proton"),
            };
        }
        match saved {
            Some(saved) => Self {
                preset: saved.preset.clone(),
                host: saved.host.clone(),
                port: saved.port.to_string(),
                security: saved.security.key(),
                username: saved.username.clone(),
                from_address: saved.from_address.clone(),
                from_name: saved.from_name.clone(),
                link_address: saved.link_address.clone(),
                certificate: certificate_value(saved.trusted_certificate.is_some()),
            },
            None => Self {
                preset: "other".to_string(),
                host: String::new(),
                port: "587".to_string(),
                security: Security::StartTls.key(),
                username: String::new(),
                from_address: String::new(),
                from_name: String::new(),
                link_address: here.to_string(),
                certificate: "system",
            },
        }
    }
}

fn settings_form(ui: &Ui, form: &FormValues, has_password: bool, problems: &[Problem]) -> Markup {
    let field = |name: &'static str, label, hint, value: &str, autocomplete, input| {
        text_field(
            ui,
            &TextField {
                name,
                label,
                hint,
                value,
                problem: problem_for(problems, name),
                autocomplete,
                input,
            },
        )
    };
    html! {
        form.two-up method="post" action=(ADMIN_MAIL) novalidate {
            (crate::web::ui::hidden_field("preset", &form.preset))
            div.field-group {
                h3 { (ui.t(Text::MailGroupServer)) }
                div.field-row {
                    (field("host", Text::MailHostLabel, Some(Text::MailHostHint), &form.host, "off", InputKind::Username))
                    (field("port", Text::MailPortLabel, Some(Text::MailPortHint), &form.port, "off", InputKind::Digits))
                }
            }
            // Folded: most people never change these. The summary says what is chosen now,
            // and the fold opens by itself when one of its fields has a problem.
            details.field-fold open[["security", "certificate"].iter().any(|name| problem_for(problems, name).is_some())] {
                summary {
                    span.fold-title { (ui.t(Text::MailFoldEncryption)) }
                    span.fold-sum {
                        span.sum-pick data-pick="security-starttls" { (ui.t(Text::MailSecurityShortStartTls)) }
                        span.sum-pick data-pick="security-tls" { (ui.t(Text::MailSecurityShortTls)) }
                        span.sum-pick.sum-after data-pick="certificate-system" { (ui.t(Text::MailCertificateShortSystem)) }
                        span.sum-pick.sum-after data-pick="certificate-trust" { (ui.t(Text::MailCertificateShortTrust)) }
                    }
                }
                div.field-row {
                    (choices(ui, "security", Text::MailSecurityLegend, &SECURITY, form.security))
                    // The long hint goes under the option it is about (#201), not
                    // pressed against the Username field.
                    (crate::web::ui::choices_hinted(ui, "certificate", Text::MailCertificateLegend, &[
                        (CERTIFICATE[0], None),
                        (CERTIFICATE[1], Some(Text::MailCertificateHint)),
                    ], form.certificate))
                }
            }
            div.field-group {
                h3 { (ui.t(Text::MailGroupSignIn)) }
                div.field-row {
                    (field("username", Text::MailUsernameLabel, Some(Text::MailUsernameHint), &form.username, "off", InputKind::Username))
                    (field(
                        "password",
                        Text::MailPasswordLabel,
                        Some(if has_password { Text::MailPasswordKeptHint } else { Text::MailPasswordHint }),
                        "",
                        "new-password",
                        InputKind::secret(has_password),
                    ))
                }
            }
            div.field-group {
                h3 { (ui.t(Text::MailGroupFrom)) }
                div.field-row {
                    (field("from_address", Text::MailFromAddressLabel, Some(Text::MailFromAddressHint), &form.from_address, "off", InputKind::Username))
                    (field("from_name", Text::MailFromNameLabel, Some(Text::MailFromNameHint), &form.from_name, "off", InputKind::Text))
                }
            }
            details.field-fold open[problem_for(problems, "link_address").is_some()] {
                summary {
                    span.fold-title { (ui.t(Text::MailLinkAddressLabel)) }
                    // shortcut: the saved address, not what is being typed; it is only read
                    // while the fold is closed, and saving shows the new one.
                    span.fold-sum {
                        @if form.link_address.is_empty() { (ui.t(Text::MailLinkNotSet)) } @else { (form.link_address) }
                    }
                }
                div.field-row {
                    (field("link_address", Text::MailLinkAddressLabel, Some(Text::MailLinkAddressHint), &form.link_address, "off", InputKind::Username))
                }
            }
            (submit_button(ui, Text::MailSaveButton))
        }
    }
}

fn test_section(ui: &Ui, typed: Option<&FormAnswers>, problems: &[Problem]) -> Markup {
    let to = typed.map(|typed| answer(typed, "to")).unwrap_or("");
    crate::web::ui::section(
        ui,
        "test-heading",
        Text::MailTestHeading,
        Some(html! { (ui.t(Text::MailTestIntro)) }),
        html! {
            form method="post" action=(ADMIN_MAIL_TEST) novalidate {
                (text_field(ui, &TextField {
                    name: "to",
                    label: Text::MailTestToLabel,
                    hint: None,
                    value: to,
                    problem: problem_for(problems, "to"),
                    autocomplete: "email",
                    input: InputKind::Username,
                }))
                (submit_button(ui, Text::MailTestButton))
            }
        },
    )
}

/// The settings a form asks for, or what is wrong with them. The
/// certificate to trust, if one is to be, is looked at afterwards
/// (`trust` comes back true).
fn read_form(
    answers: &FormAnswers,
    has_password: bool,
    here: &str,
) -> Result<(MailSettings, Option<String>, bool), Vec<Problem>> {
    let chosen = preset(answer(answers, "preset"));
    let typed_host = answer(answers, "host").trim();
    let host = if typed_host.is_empty() {
        chosen.map(|p| p.host).unwrap_or_default().to_string()
    } else {
        typed_host.to_string()
    };
    let typed_port = answer(answers, "port").trim();
    let port = if typed_port.is_empty() {
        chosen.map(|p| p.port)
    } else {
        typed_port.parse::<u16>().ok().filter(|port| *port > 0)
    };
    let security = Security::from_key(answer(answers, "security"))
        .or(chosen.map(|p| p.security))
        .unwrap_or(Security::StartTls);
    let username = answer(answers, "username").trim().to_string();
    let password = Some(answer(answers, "password").to_string()).filter(|p| !p.is_empty());
    let from_address = answer(answers, "from_address").trim().to_string();
    // Empty: the address this admin (signed in with two-factor) is using.
    let typed_link = answer(answers, "link_address").trim();
    let link_address = if typed_link.is_empty() {
        here
    } else {
        typed_link
    }
    .to_ascii_lowercase();

    let mut problems = Vec::new();
    let mut problem = |field, text| problems.push(Problem { field, text });
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        problem("host", Text::MailHostMissing);
    }
    if port.is_none() {
        problem("port", Text::MailPortProblem);
    }
    if username.is_empty() {
        problem("username", Text::MailUsernameMissing);
    }
    if password.is_none() && !has_password {
        problem("password", Text::MailPasswordMissing);
    }
    if parse_address(&from_address).is_none() {
        problem("from_address", Text::NotAnEmailAddress);
    }
    let plain_address = !link_address.is_empty()
        && link_address.len() <= 260
        && link_address
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte));
    if !plain_address {
        problem("link_address", Text::MailLinkAddressProblem);
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok((
        MailSettings {
            preset: chosen.map_or("other", |p| p.key).to_string(),
            host,
            port: port.unwrap_or(587),
            security,
            username,
            from_address,
            from_name: answer(answers, "from_name").trim().to_string(),
            link_address,
            trusted_certificate: None,
            last_problem: None,
            last_sent_at: None,
        },
        password,
        answer(answers, "certificate") == "trust",
    ))
}

/// `POST /admin/mail`.
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_MAIL);
    }
    let mail = &context.state.mail;
    let has_password = match mail.is_set_up().await {
        Ok(set_up) => set_up,
        Err(error) => return failed(&error),
    };
    let here = context.host.clone().unwrap_or_default();
    let (mut settings, password, trust) = match read_form(&answers, has_password, &here) {
        Ok(read) => read,
        Err(problems) => return render(&context, None, Some(&answers), &problems).await,
    };
    if trust {
        // The certificate the server shows now is the one trusted from now
        // on. Only a two-factor admin can do this, and the page then shows
        // its fingerprint to compare (Proton Mail Bridge shows it too).
        match mail
            .look_at_certificate(&settings.host, settings.port, settings.security)
            .await
        {
            Ok(fingerprint) => settings.trusted_certificate = Some(fingerprint),
            Err(error) => {
                crate::mail::log_failure(&error);
                let problems = [Problem {
                    field: "host",
                    text: Text::MailCertificateNotSeen,
                }];
                return render(&context, None, Some(&answers), &problems).await;
            }
        }
    }
    let host = settings.host.clone();
    match mail.save(settings, password).await {
        Ok(()) => {}
        Err(MailError::PasswordNeeded) => {
            let problems = [Problem {
                field: "password",
                text: Text::MailPasswordAgain,
            }];
            return render(&context, None, Some(&answers), &problems).await;
        }
        Err(error) => return failed(&error),
    }
    log(&context, &who, Event::MailSettingsChanged, Some(host)).await;
    redirect("/admin/mail?notice=saved")
}

/// `POST /admin/mail/test`: sends a test email to the address typed in.
/// The Admin's, like the rest of Mail, and counted with invite emails (ten
/// an hour), so a stolen admin session can't send a stream of mail through
/// the Admin's account (audit 2026-11-30, #390).
pub async fn send_test(who: TwoStepAdminSession, posted: Posted) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_MAIL);
    }
    let Posted { context, answers } = posted;
    let ui = Ui::current();
    let message = Message::new(
        answer(&answers, "to"),
        &ui.t(Text::MailTestSubject),
        &ui.t(Text::MailTestBody),
    );
    let Ok(message) = message else {
        let problems = [Problem {
            field: "to",
            text: Text::NotAnEmailAddress,
        }];
        return render(&context, None, Some(&answers), &problems).await;
    };
    match context.state.auth.count_invite_email(now()).await {
        Err(error) => return crate::web::pages::common::server_error(error),
        Ok(false) => return redirect("/admin/mail?notice=test_too_many"),
        Ok(true) => {}
    }
    match context.state.mail.send(message, now()).await {
        Ok(()) => {
            log(&context, &who, Event::MailTestSent, None).await;
            redirect("/admin/mail?notice=test_sent")
        }
        Err(error) => {
            crate::mail::log_failure(&error);
            redirect("/admin/mail?notice=test_failed")
        }
    }
}

/// `POST /admin/mail/forget`: stops sending email.
pub async fn forget(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, .. } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_MAIL);
    }
    if let Err(error) = context.state.mail.forget().await {
        return failed(&error);
    }
    log(&context, &who, Event::MailForgotten, None).await;
    redirect("/admin/mail?notice=forgotten")
}

/// Logged as the mail problem it is, then the usual error page.
fn failed(error: &MailError) -> Response {
    crate::mail::log_failure(error);
    error_page()
}

async fn log(context: &Context, who: &TwoStepAdminSession, event: Event, after: Option<String>) {
    if let Err(error) = context
        .state
        .auth
        .log_admin_change(&who.as_admin(), event, after, context.from, now())
        .await
    {
        crate::mail::log_not_logged(&error);
    }
}
