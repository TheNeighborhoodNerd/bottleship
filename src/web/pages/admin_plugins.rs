//! Settings → Plugins (roadmap step 27, `s34`): the installed plugins, adding
//! one, switching one on or off, and removing one.
//!
//! A plugin changes what pages look like and what admins can make, so the
//! page needs an admin signed in with two-factor. Adding goes in two steps:
//! the upload is checked and kept for an hour, and a **"This plugin wants
//! to…"** page, built from the files themselves (never from what the plugin
//! says about itself), asks Install or Cancel. A file upload can't ride
//! along on the password page, so the upload form opens once the browser
//! confirmed its password lately; switching on and removing ask "Confirm
//! it's you" as ordinary forms do. Switching off asks nothing: it is part
//! of the way out (with `/plugins-off` and `bottleship plugin off`).

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, InstallRefused, Installed, PluginInfo, TwoStepAdminSession};
use crate::plugins::{self, MAX_PLUGIN_BYTES, MAX_PLUGIN_FILES, Plugin, PluginRefused};
use crate::theme::package::{Package, PackageRefused};
use crate::theme::template::Side;
use crate::theme::template::picture::Refused;
use crate::web::confirm::{Confirmed, HighRisk};
use crate::web::pages::admin_look_template::{drawn, palette_of};
use crate::web::pages::common::{
    ADMIN_PLUGINS, ADMIN_PLUGINS_CANCEL, ADMIN_PLUGINS_CONFIRM, ADMIN_PLUGINS_INSTALL,
    ADMIN_PLUGINS_LIBRARY, ADMIN_PLUGINS_LIBRARY_GET, ADMIN_PLUGINS_OFF, ADMIN_PLUGINS_ON,
    ADMIN_PLUGINS_REMOVE, ADMIN_PLUGINS_UNSIGNED, answer, is_owner, owner_only, problem_for,
    redirect, server_error,
};
use crate::web::text::Text;
use crate::web::theme::PLUGINS_OFF_PATH;
use crate::web::ui::{
    FileField, NoticeKind, Problem, Ui, file_field, hidden_field, notice, page, problem_list,
    secondary_button, submit_button,
};
use crate::web::{Context, Posted, Uploaded, now};

const MB: usize = 1024 * 1024;

/// `GET /admin/plugins`.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    let _ = who;
    let message = match context.query.get("notice") {
        Some("installed") => Some((NoticeKind::Done, Text::PluginInstalledNotice)),
        Some("replaced") => Some((NoticeKind::Done, Text::PluginReplacedNotice)),
        Some("on") => Some((NoticeKind::Done, Text::PluginOnNotice)),
        Some("off") => Some((NoticeKind::Done, Text::PluginOffNotice)),
        Some("removed") => Some((NoticeKind::Done, Text::PluginRemovedNotice)),
        Some("cancelled") => Some((NoticeKind::Done, Text::PluginCancelledNotice)),
        Some("expired") => Some((NoticeKind::Important, Text::PluginExpiredNotice)),
        Some("confirm") => Some((NoticeKind::Important, Text::PluginConfirmAgainNotice)),
        Some("unsigned_on") => Some((NoticeKind::Done, Text::PluginUnsignedOnNotice)),
        Some("unsigned_off") => Some((NoticeKind::Done, Text::PluginUnsignedOffNotice)),
        Some("owner_only") => Some((NoticeKind::Important, Text::OwnerOnlyNotice)),
        _ => None,
    };
    render(&context, message, &[], None).await
}

async fn confirmed_lately(context: &Context) -> bool {
    match &context.token {
        Some(token) => context
            .state
            .auth
            .confirmed_lately(token.as_str(), now())
            .await
            .unwrap_or(false),
        None => false,
    }
}

async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    about: Option<String>,
) -> Response {
    let installed = match context.state.auth.plugins().await {
        Err(error) => return server_error(error),
        Ok(installed) => installed,
    };
    let confirmed = confirmed_lately(context).await;
    let unsigned = unsigned_code_allowed(context).await;
    // A plugin can replace a built-in integration and so use the Admin's
    // app keys, or run code: adding, switching on and removing plugins is
    // the Admin's (#207). A Co-Admin may still switch one off.
    let owner = match &context.session {
        Some(session) => is_owner(context, session.account_id()).await,
        None => false,
    };
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        @if let Some(about) = about {
            p { (ui.t(Text::PluginRefusedAbout)) (' ') code { (about) } }
        }
        (crate::web::ui::page_head(&ui, &ui.t(Text::PluginsTitle), crate::web::ui::PageHead::lead(ui.t(Text::PluginsIntro)).more(ui.t(Text::PluginsIntroMore))))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        @if installed.is_empty() {
            (crate::web::ui::empty_state(&ui, Text::PluginsNone, Text::PluginsNoneHow, Some("#library")))
        } @else {
            ul.packages {
                @for plugin in &installed {
                    (plugin_item(&ui, plugin, owner))
                }
            }
        }
        (crate::web::ui::section(&ui, "add", Text::PluginAddHeading, None, html! {
        @if !owner {
            p.hint { (ui.t(Text::OwnerOnlyPluginsHint)) }
        } @else if confirmed {
            form method="post" action=(ADMIN_PLUGINS) enctype="multipart/form-data" novalidate {
                (file_field(&ui, &FileField {
                    name: "plugin",
                    label: Text::PluginFileLabel,
                    hint: Some(Text::PluginFileHint { mb: MAX_PLUGIN_BYTES / MB, files: MAX_PLUGIN_FILES }),
                    problem: problem_for(problems, "plugin"),
                    accept: ".zip,application/zip",
                }))
                (submit_button(&ui, Text::PluginCheckButton))
            }
        } @else {
            (notice(&ui, NoticeKind::Important, Text::PluginsNeedConfirmNotice))
            form method="post" action=(ADMIN_PLUGINS_CONFIRM) {
                (secondary_button(&ui, Text::PackagesConfirmButton, None))
            }
        }
        }))
        (crate::web::ui::section(&ui, "library", Text::LibraryHeading, None, html! {
        p { (ui.t(Text::LibraryIntro)) }
        @if owner && confirmed {
            form method="post" action=(ADMIN_PLUGINS_LIBRARY) {
                (secondary_button(&ui, Text::LibraryCheckButton, None))
            }
        }
        }))
        (crate::web::ui::section(&ui, "unsigned", Text::PluginUnsignedHeading, None, html! {
        (notice(&ui, NoticeKind::Important, Text::PluginUnsignedWarning))
        p { (ui.t(if unsigned { Text::PluginUnsignedIsOn } else { Text::PluginUnsignedIsOff })) }
        @if owner {
            form method="post" action=(ADMIN_PLUGINS_UNSIGNED) {
                (hidden_field("on", if unsigned { "0" } else { "1" }))
                (secondary_button(&ui, if unsigned { Text::PluginUnsignedTurnOff } else { Text::PluginUnsignedTurnOn }, None))
            }
        }
        }))
        (crate::web::ui::section(&ui, "way-out", Text::PluginWayOutHeading, None, html! {
        p {
            (ui.t(Text::PluginWayOutBody))
            (' ')
            a href=(PLUGINS_OFF_PATH) { (PLUGINS_OFF_PATH) }
        }
        p { code { (plugins::OFF_ALL_COMMAND) } }
        }))
    };
    page(&ui, Text::PluginsTitle, !problems.is_empty(), main)
}

fn plugin_item(ui: &Ui, plugin: &PluginInfo, owner: bool) -> Markup {
    html! {
        li {
            strong { (plugin.name) }
            (' ') (ui.t(Text::PluginVersionWord)) (' ') (plugin.version)
            @if !plugin.author.is_empty() {
                (' ') ("·") (' ') (ui.t(Text::PluginByWord)) (' ') (plugin.author)
            }
            br;
            code { (plugin.key) }
            @if !plugin.enabled {
                (' ') em { (ui.t(Text::PluginSwitchedOffBadge)) }
            }
            @if plugin.code_bytes.is_some() {
                (' ') em { (ui.t(if plugin.signed { Text::PluginRunsCodeBadge } else { Text::PluginRunsUnsignedCodeBadge })) }
            }
            @if !plugin.description.is_empty() {
                br; (plugin.description)
            }
            ul {
                @for (_, name) in &plugin.themes {
                    li { (ui.t(Text::PluginBringsTheme)) (' ') (name) }
                }
                @for (_, name) in &plugin.templates {
                    li { (ui.t(Text::PluginBringsTemplate)) (' ') (name) }
                }
                @for (_, name) in &plugin.shapes {
                    li { (ui.t(Text::PluginBringsShape)) (' ') (name) }
                }
                @if let Some(bytes) = plugin.css_bytes {
                    li { (ui.t(Text::PluginBringsCss { kilobytes: bytes.div_ceil(1024) })) }
                }
                @if let Some(bytes) = plugin.code_bytes {
                    li { (ui.t(Text::PluginWantsCode { kilobytes: bytes.div_ceil(1024) })) }
                }
            }
            @if !plugin.log.is_empty() {
                details {
                    summary { (ui.t(Text::PluginLogHeading)) }
                    ul {
                        @for (at, line) in &plugin.log {
                            li { (crate::web::clock::Moment::in_zone(*at, &jiff::tz::TimeZone::UTC).shown) (' ') (line) }
                        }
                    }
                }
            }
            @if plugin.enabled {
                form method="post" action=(ADMIN_PLUGINS_OFF) {
                    (hidden_field("key", &plugin.key))
                    (secondary_button(ui, Text::PluginOffButton, Some((Text::ForName, plugin.name.as_str()))))
                }
            } @else if owner {
                form method="post" action=(ADMIN_PLUGINS_ON) {
                    (hidden_field("key", &plugin.key))
                    (secondary_button(ui, Text::PluginOnButton, Some((Text::ForName, plugin.name.as_str()))))
                }
            }
            @if owner {
                form method="post" action=(ADMIN_PLUGINS_REMOVE) {
                    (hidden_field("key", &plugin.key))
                    (secondary_button(ui, Text::PluginRemoveButton, Some((Text::ForName, plugin.name.as_str()))))
                }
            }
        }
    }
}

/// Everything a plugin would do, in plain words, from its files: each line
/// is the words and, where it has them, the names they are about.
pub fn wants(plugin: &Plugin) -> Vec<(Text, String)> {
    let mut wants = Vec::new();
    // What it may do (step 29), before the files it brings.
    for grant in plugin.capabilities() {
        wants.push(capability_words(&grant));
    }
    if let Some(code) = &plugin.code {
        wants.push((
            Text::PluginWantsCode {
                kilobytes: code.len().div_ceil(1024),
            },
            String::new(),
        ));
    }
    if !plugin.themes.is_empty() {
        wants.push((
            Text::PluginWantsThemes {
                count: plugin.themes.len(),
            },
            plugin.theme_names(),
        ));
    }
    for template in &plugin.templates {
        wants.push((Text::PluginWantsTemplate, template.file.name.clone()));
    }
    // Explanations for log lines (#31): words shown on the Logs page.
    for (key, count, _) in &plugin.log_help {
        wants.push((
            Text::PluginWantsLogHelp,
            [key.as_str(), "\u{20}(", &count.to_string(), ")"].concat(),
        ));
    }
    // An integration: which app, and every path it reads or signs in at
    // (review, 2026-11-18: the admin sees what it will ask).
    for (key, name, json) in &plugin.integrations {
        wants.push((
            Text::PluginWantsIntegration,
            [name.as_str(), "\u{20}(", key.as_str(), ")"].concat(),
        ));
        if let Some(built_in) = crate::integrations::built_in(key) {
            wants.push((Text::PluginReplacesBuiltIn, built_in.name));
        }
        if let Ok(integration) = crate::integrations::read(json.as_bytes()) {
            let sign_in = integration.sign_in_shown();
            if !sign_in.is_empty() {
                wants.push((Text::PluginSignsInWith, sign_in));
            }
            let posted_reads = integration.posted_read_lines();
            for path in integration.paths() {
                let changes = crate::integrations::Integration::path_changes(&path);
                wants.push((
                    if posted_reads.contains(&path) {
                        Text::PluginPostsToRead
                    } else if changes {
                        Text::PluginMakesChanges
                    } else {
                        Text::PluginWantsIntegrationPath
                    },
                    path,
                ));
            }
        }
    }
    for (_, shape, _) in &plugin.shapes {
        wants.push((Text::PluginWantsShape, shape.name.clone()));
    }
    if !plugin.pictures.is_empty() {
        wants.push((
            Text::PluginWantsPictures {
                count: plugin.pictures.len(),
            },
            String::new(),
        ));
    }
    if let Some(css) = &plugin.css {
        wants.push((
            Text::PluginWantsCss {
                kilobytes: css.len().div_ceil(1024),
            },
            String::new(),
        ));
    }
    wants
}

/// The words for a refused plugin, and the file or name they are about.
fn refusal_text(refused: &PluginRefused) -> (Text, Option<String>) {
    let text = match refused {
        PluginRefused::TooBig => Text::PackageTooBig {
            mb: MAX_PLUGIN_BYTES / MB,
        },
        PluginRefused::NotAZip => Text::PackageNotAZip,
        PluginRefused::Damaged => Text::PackageDamaged,
        PluginRefused::TooManyFiles => Text::PackageTooManyFiles {
            files: MAX_PLUGIN_FILES,
        },
        PluginRefused::UnpackedTooBig => Text::PackageUnpackedTooBig {
            mb: usize::try_from(plugins::MAX_UNPACKED_BYTES).unwrap_or(usize::MAX) / MB,
        },
        PluginRefused::BadFileName => Text::PackageBadFileName,
        PluginRefused::UnknownFile(path) => return (Text::PluginUnknownFile, Some(path.clone())),
        PluginRefused::Integration(key, why) => {
            return (
                Text::PluginIntegrationRefused,
                Some([key.as_str(), why.as_str()].join(":\u{20}")),
            );
        }
        PluginRefused::LogHelp(key, why) => {
            return (
                Text::PluginLogHelpRefused,
                Some([key.as_str(), why.as_str()].join(":\u{20}")),
            );
        }
        PluginRefused::NoPluginJson => Text::PluginNoPluginJson,
        PluginRefused::ManifestNotUnderstood | PluginRefused::WrongFormat => {
            Text::PluginManifestNotUnderstood
        }
        PluginRefused::WrongInterface(interface) => Text::PluginWrongInterface {
            theirs: *interface,
            ours: plugins::INTERFACE,
        },
        PluginRefused::BadKey => Text::PackageBadKey,
        PluginRefused::BadName => Text::PackageBadName,
        PluginRefused::BadVersion => Text::PluginBadVersion,
        PluginRefused::BadAuthor => Text::PluginBadAuthor,
        PluginRefused::BadDescription => Text::PackageBadDescription,
        PluginRefused::Theme(folder, refused) => {
            let because = crate::web::pages::admin_look_packages::refusal_text(refused);
            let about = (!folder.is_empty()).then(|| format!("themes/{folder}/"));
            return (because, about);
        }
        PluginRefused::ThemeFolderMismatch(folder) => {
            return (
                Text::PluginThemeFolderMismatch,
                Some(format!("themes/{folder}/")),
            );
        }
        PluginRefused::TemplateNotUnderstood(key) => {
            return (
                Text::PluginTemplateNotUnderstood,
                Some(format!("templates/{key}.json")),
            );
        }
        PluginRefused::Shape(key, _) => {
            return (
                Text::PluginShapeRefused,
                Some(format!("collections/{key}.json")),
            );
        }
        PluginRefused::TemplateTooLong(key) => {
            return (
                Text::PluginTemplateTooLong,
                Some(format!("templates/{key}.json")),
            );
        }
        PluginRefused::TemplateTooManyPictures(key) => {
            return (
                Text::PluginTemplateTooManyPictures {
                    max: crate::content::MAX_PICTURES,
                },
                Some(format!("templates/{key}.json")),
            );
        }
        PluginRefused::TemplatePictureMissing(key, _) => {
            return (
                Text::PluginTemplatePictureMissing,
                Some(format!("templates/{key}.json")),
            );
        }
        PluginRefused::CodeWithoutSection => Text::PluginCodeWithoutSection,
        PluginRefused::SectionWithoutCode => Text::PluginSectionWithoutCode,
        PluginRefused::CodeNotWasm => {
            return (Text::PluginCodeNotWasm, Some("plugin.wasm".to_string()));
        }
        PluginRefused::CodeUnsafe(why) => {
            return (Text::PluginCodeUnsafe, Some(why.clone()));
        }
        PluginRefused::CodeSectionBad(item) => {
            return (Text::PluginCodeSectionBad, Some(item.clone()));
        }
        PluginRefused::PictureBad(name) => {
            return (Text::PluginPictureBad, Some(format!("pictures/{name}")));
        }
        PluginRefused::PictureTooBig(name) => {
            return (Text::PluginPictureTooBig, Some(format!("pictures/{name}")));
        }
        PluginRefused::CssNotText => Text::CustomCssNotText,
        PluginRefused::CssTooBig => Text::CustomCssTooBig {
            kilobytes: plugins::MAX_CSS_BYTES / 1024,
        },
        PluginRefused::Empty => Text::PluginEmpty,
    };
    (text, None)
}

/// Reads an upload. Its themes' pictures are drawn again, as on the Theme
/// Template tab: without hidden details, and dimmed where words need it.
async fn read_checked(
    context: &Context,
    bytes: Vec<u8>,
) -> Result<Result<Plugin, PluginRefused>, Box<Response>> {
    let mut read = tokio::task::spawn_blocking(move || plugins::read(&bytes))
        .await
        .map_err(|_| Box::new(server_error(crate::auth::AuthError::Interrupted)))?;
    if let Ok(plugin) = &mut read {
        for theme in &mut plugin.themes {
            if let Err(refused) = draw_pictures(context, theme).await {
                let key = theme.manifest.key.clone();
                return Ok(Err(PluginRefused::Theme(key, refused)));
            }
        }
    }
    Ok(read)
}

async fn draw_pictures(context: &Context, theme: &mut Package) -> Result<(), PackageRefused> {
    for side in Side::ALL {
        let Some(sent) = theme.picture(side).map(<[u8]>::to_vec) else {
            continue;
        };
        let drawn = drawn(context, sent, palette_of(&theme.manifest, side))
            .await
            .ok_or(PackageRefused::Busy)?
            .map_err(|refused| match refused {
                Refused::NotAPicture => PackageRefused::PictureBad,
                Refused::TooBig => PackageRefused::PictureTooBig,
                Refused::TooLarge => PackageRefused::PictureTooLarge,
            })?;
        theme.keep_drawn(side, drawn);
    }
    Ok(())
}

/// `POST /admin/plugins`: checks an uploaded plugin and shows what it wants
/// to do. Nothing is installed yet.
pub async fn check(who: TwoStepAdminSession, uploaded: Uploaded) -> Response {
    let who = who.as_admin();
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    if !confirmed_lately(&context).await {
        return redirect(&format!("{}#add", ADMIN_PLUGINS));
    }
    let refuse = |text| {
        [Problem {
            field: "plugin",
            text,
        }]
    };
    if too_big {
        let (text, about) = refusal_text(&PluginRefused::TooBig);
        return render(&context, None, &refuse(text), about).await;
    }
    let Some(file) = file.filter(|file| !file.bytes.is_empty()) else {
        return render(&context, None, &refuse(Text::UploadMissing), None).await;
    };
    wants_page(&who, &context, file.bytes, false).await
}

/// Checks a plugin's zip (uploaded, or fetched from the library and its hash
/// checked) and shows what it wants to do. Nothing is installed yet.
/// `signed`: it came from the signed official library (step 36: unsigned
/// code runs only while the admin allows it).
pub(crate) async fn wants_page(
    who: &crate::auth::AdminSession,
    context: &Context,
    bytes: Vec<u8>,
    signed: bool,
) -> Response {
    let who = who.clone();
    let refuse = |text| {
        [Problem {
            field: "plugin",
            text,
        }]
    };
    let plugin = match read_checked(context, bytes.clone()).await {
        Err(response) => return *response,
        Ok(Err(refused)) => {
            let (text, about) = refusal_text(&refused);
            return render(context, None, &refuse(text), about).await;
        }
        Ok(Ok(plugin)) => plugin,
    };
    if plugin.code.is_some() && !signed && !unsigned_code_allowed(context).await {
        return render(context, None, &refuse(Text::PluginUnsignedCode), None).await;
    }
    // It must load in the sandbox now, not fail on every page view later.
    if let Some(code) = &plugin.code
        && let Err(why) = crate::codeplugins::check_compiles(
            context.state.db.clone(),
            plugin.manifest.key.clone(),
            code.clone(),
        )
        .await
    {
        return render(context, None, &refuse(Text::PluginCodeUnsafe), Some(why)).await;
    }
    // Collections already made from a plugin with this key are its "own"
    // too (a removed one's, say): shown, so nothing is handed over unseen.
    let key = plugin.manifest.key.clone();
    let existing: String = context
        .state
        .db
        .read(move |db| crate::collections::made_by_plugin(db, &key))
        .await
        .unwrap_or_default();
    let auth = &context.state.auth;
    let installed = match auth.plugins().await {
        Err(error) => return server_error(error),
        Ok(installed) => installed,
    };
    let code = match auth.stage_plugin(&who, bytes, signed, now()).await {
        Err(error) => return server_error(error),
        Ok(code) => code,
    };
    let replacing = installed
        .iter()
        .find(|old| old.key == plugin.manifest.key)
        .map(|old| old.version.clone());
    let ui = Ui::current();
    let manifest = &plugin.manifest;
    let main = html! {
        h1 { (manifest.name) }
        p {
            (ui.t(Text::PluginVersionWord)) (' ') (manifest.version)
            @if !manifest.author.is_empty() {
                (' ') ("·") (' ') (ui.t(Text::PluginByWord)) (' ') (manifest.author)
            }
            (' ') ("·") (' ') code { (manifest.key) }
        }
        @if !manifest.description.is_empty() {
            p { (manifest.description) }
        }
        p { (ui.t(Text::PluginWantsIntro)) }
        ul {
            @for (want, names) in wants(&plugin) {
                li {
                    (ui.t(want))
                    @if !names.is_empty() { (' ') strong { (names) } }
                }
            }
        }
        @if !existing.is_empty() {
            p { (ui.t(Text::PluginOwnsExisting)) (' ') strong { (existing) } }
        }
        @if plugin.code.is_some() {
            (notice(&ui, NoticeKind::Important, Text::PluginRunsCode))
        } @else {
            p { (ui.t(Text::PluginRunsNoCode)) }
        }
        @if let Some(old) = replacing {
            (notice(&ui, NoticeKind::Important, Text::PluginReplaces))
            p { (ui.t(Text::PluginInstalledVersion)) (' ') (old) }
        }
        form method="post" action=(ADMIN_PLUGINS_INSTALL) {
            (hidden_field("code", &code))
            (submit_button(&ui, Text::PluginInstallButton))
        }
        form method="post" action=(ADMIN_PLUGINS_CANCEL) {
            (hidden_field("code", &code))
            (secondary_button(&ui, Text::PluginCancelButton, None))
        }
    };
    page(&ui, Text::PluginWantsTitle, false, main)
}

/// `POST /admin/plugins/install`: installs the upload the code names.
pub async fn install(who: TwoStepAdminSession, posted: Posted) -> Response {
    let who = who.as_admin();
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    if !confirmed_lately(&posted.context).await {
        let Posted { context, answers } = posted;
        // "Confirm it's you" ran out while the page was open: the upload
        // is dropped, and the page says to confirm and upload again.
        if let Err(error) = context
            .state
            .auth
            .drop_staged_plugin(&who, answer(&answers, "code"))
            .await
        {
            crate::web::log_problem(&error);
        }
        return redirect(&format!("{}?notice=confirm#add", ADMIN_PLUGINS));
    }
    let posted = match crate::web::confirm::high_risk(
        posted,
        crate::web::pages::common::ADMIN_PLUGINS_INSTALL,
    )
    .await
    {
        Err(ask) => return ask,
        Ok(posted) => posted,
    };
    let Posted { context, answers } = posted;
    let code = answer(&answers, "code").to_string();
    let auth = &context.state.auth;
    let (bytes, signed) = match auth.staged_plugin(&who, &code, now()).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(&format!("{}?notice=expired", ADMIN_PLUGINS)),
        Ok(Some(staged)) => staged,
    };
    // Checked again: a later Bottleship (after an update) may be stricter.
    let plugin = match read_checked(&context, bytes).await {
        Err(response) => return *response,
        Ok(Err(refused)) => {
            let (text, about) = refusal_text(&refused);
            let problems = [Problem {
                field: "plugin",
                text,
            }];
            return render(&context, None, &problems, about).await;
        }
        Ok(Ok(plugin)) => plugin,
    };
    let outcome = auth
        .install_plugin(&who, plugin, signed, context.from, now())
        .await;
    if let Err(error) = auth.drop_staged_plugin(&who, &code).await {
        crate::web::log_problem(&error);
    }
    match outcome {
        Err(error) => server_error(error),
        Ok(Err(InstallRefused::ThemeKeyTaken(key))) => {
            let problems = [Problem {
                field: "plugin",
                text: Text::PluginThemeKeyTaken,
            }];
            render(&context, None, &problems, Some(key)).await
        }
        Ok(Err(InstallRefused::UnsignedCode)) => {
            let problems = [Problem {
                field: "plugin",
                text: Text::PluginUnsignedCode,
            }];
            render(&context, None, &problems, None).await
        }
        Ok(Ok(Installed::New)) => redirect(&format!("{}?notice=installed", ADMIN_PLUGINS)),
        Ok(Ok(Installed::Replaced)) => redirect(&format!("{}?notice=replaced", ADMIN_PLUGINS)),
    }
}

/// `POST /admin/plugins/unsigned` (two-step, confirm it's you): turns
/// "Allow unsigned code plugins" on or off. Off stops unsigned code at once
/// (it is checked before every call).
pub async fn unsigned(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let admin = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    let on = answer(&answers, "on") == "1";
    let (from, at) = (context.from, now());
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let before = crate::codeplugins::unsigned_allowed(&transaction)?;
            crate::codeplugins::set_unsigned_allowed(&transaction, on)?;
            crate::auth::record_admin_change(
                &transaction,
                at,
                &admin,
                crate::auth::Event::SettingChanged,
                crate::codeplugins::SETTING_LOG_SUBJECT,
                Some((
                    if before { "on" } else { "off" },
                    if on { "on" } else { "off" },
                )),
                from,
            )?;
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(
            &[
                ADMIN_PLUGINS,
                if on {
                    "?notice=unsigned_on#unsigned"
                } else {
                    "?notice=unsigned_off#unsigned"
                },
            ]
            .concat(),
        ),
    }
}

/// Whether the admin allows unsigned code plugins (a database problem is a
/// no).
async fn unsigned_code_allowed(context: &Context) -> bool {
    context
        .state
        .db
        .read(crate::codeplugins::unsigned_allowed)
        .await
        .unwrap_or(false)
}

/// `POST /admin/plugins/cancel`: forgets the upload.
pub async fn cancel(who: TwoStepAdminSession, posted: Posted) -> Response {
    let who = who.as_admin();
    let Posted { context, answers } = posted;
    match context
        .state
        .auth
        .drop_staged_plugin(&who, answer(&answers, "code"))
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&format!("{}?notice=cancelled", ADMIN_PLUGINS)),
    }
}

/// `POST /admin/plugins/confirm`: "Confirm it's you" before the upload form
/// opens.
pub async fn confirm(_who: TwoStepAdminSession, Confirmed(_posted): Confirmed) -> Response {
    redirect(&format!("{}#add", ADMIN_PLUGINS))
}

/// `POST /admin/plugins/on`.
pub async fn switch_on(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let who = who.as_admin();
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    switch(&who, posted, true).await
}

/// `POST /admin/plugins/off`: asks nothing more (it is part of the way out),
/// but still needs an admin.
pub async fn switch_off(who: AdminSession, posted: Posted) -> Response {
    switch(&who, posted, false).await
}

async fn switch(who: &AdminSession, posted: Posted, on: bool) -> Response {
    let Posted { context, answers } = posted;
    match context
        .state
        .auth
        .set_plugin_enabled(who, answer(&answers, "key"), on, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&format!(
            "{}?notice={}",
            ADMIN_PLUGINS,
            if on { "on" } else { "off" }
        )),
    }
}

/// `POST /admin/plugins/remove`.
pub async fn remove(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let who = who.as_admin();
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    match context
        .state
        .auth
        .remove_plugin(&who, answer(&answers, "key"), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect(&format!("{}?notice=removed", ADMIN_PLUGINS)),
    }
}

/// A capability in plain words, and what it is on (step 29).
pub fn capability_words(grant: &crate::capabilities::Grant) -> (Text, String) {
    use crate::capabilities::{Capability, OWN};
    let own = grant.target == OWN;
    let text = match grant.capability {
        Capability::AskApp => Text::CapabilityAskApp,
        Capability::ActOnApp => Text::CapabilityActOnApp,
        Capability::ReadCollection if own => Text::CapabilityReadOwnCollections,
        Capability::ReadCollection => Text::CapabilityReadCollection,
        Capability::WriteCollection if own => Text::CapabilityWriteOwnCollections,
        Capability::WriteCollection => Text::CapabilityWriteCollection,
        Capability::DrawBlocks => Text::CapabilityDrawBlocks,
        Capability::HearEvents => Text::CapabilityHearEvents,
        Capability::ManageAppAccounts => Text::CapabilityManageAppAccounts,
        Capability::PostToApp => Text::CapabilityPostToApp,
    };
    let target = if own {
        String::new()
    } else {
        grant.target.clone()
    };
    (text, target)
}

/// Words for why the library couldn't be used.
fn library_problem(refused: &crate::library::LibraryRefused) -> Text {
    use crate::library::LibraryRefused;
    match refused {
        LibraryRefused::Address => Text::LibraryAddressOdd,
        LibraryRefused::Unreachable(_) | LibraryRefused::Status(_) => Text::LibraryUnreachable,
        LibraryRefused::BadSignature => Text::LibraryBadSignature,
        LibraryRefused::Older => Text::LibraryOlder,
        LibraryRefused::Unreadable => Text::LibraryUnreadable,
        LibraryRefused::NotListed => Text::LibraryNotListed,
        LibraryRefused::WrongFile => Text::LibraryWrongFile,
    }
}

/// `POST /admin/plugins/library`: "See the library": the plugins that come
/// with Bottleship (#426). Nothing is fetched from anywhere.
pub async fn library_check(who: TwoStepAdminSession, posted: Posted) -> Response {
    let context = posted.context;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    if !confirmed_lately(&context).await {
        return redirect(&[ADMIN_PLUGINS, "?notice=confirm#add"].concat());
    }
    let ui = Ui::current();
    let installed = match context.state.auth.plugins().await {
        Err(error) => return server_error(error),
        Ok(installed) => installed,
    };
    let plugins = crate::library::built_in::manifests();
    let main = html! {
        p { a href=(ADMIN_PLUGINS) { (ui.t(Text::PluginsTitle)) } }
        h1 { (ui.t(Text::LibraryHeading)) }
        p { (ui.t(Text::LibrarySigned)) }
        @if plugins.is_empty() {
            p { (ui.t(Text::LibraryEmpty)) }
        }
        ul.packages {
            @for entry in &plugins {
                @let have = installed.iter().find(|plugin| plugin.key == entry.key);
                li {
                    h2 { (entry.name) }
                    p {
                        (ui.t(Text::PluginVersionWord)) (' ') (entry.version)
                        (' ') ("·") (' ') code { (entry.key) }
                    }
                    @if !entry.description.is_empty() {
                        p { (entry.description) }
                    }
                    @if let Some(have) = have {
                        p.hint { (ui.t(Text::PluginInstalledVersion)) (' ') (have.version) }
                    }
                    // An older version than the installed one isn't
                    // offered (review, 2026-11-18).
                    @if have.is_some_and(|have| crate::library::older(&entry.version, &have.version)) {
                        p.hint { (ui.t(Text::LibraryOlderThanYours)) }
                    } @else {
                        form method="post" action=(ADMIN_PLUGINS_LIBRARY_GET) {
                            (hidden_field("key", &entry.key))
                            (secondary_button(&ui,
                                if have.is_some() { Text::LibraryGetAgainButton } else { Text::LibraryGetButton },
                                Some((Text::ForName, &entry.name))))
                        }
                    }
                }
            }
        }
    };
    page(&ui, Text::LibraryHeading, false, main)
}

/// `POST /admin/plugins/library/get`: one of the plugins that come with
/// Bottleship, shown on the same "This plugin wants to…" page as an upload.
/// Nothing is installed until the admin says so there.
pub async fn library_get(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_PLUGINS);
    }
    if !confirmed_lately(&context).await {
        return redirect(&[ADMIN_PLUGINS, "?notice=confirm#add"].concat());
    }
    let key = answer(&answers, "key").to_string();
    // Made from the files built into Bottleship (#426): trusted like the
    // rest of it, and still checked like an upload on the next page.
    let fetched = match crate::library::built_in::find(&key) {
        None => Err(crate::library::LibraryRefused::NotListed),
        Some(plugin) => match crate::library::built_in::zip_of(plugin) {
            Err(error) => return server_error(crate::auth::AuthError::Files(error)),
            Ok(bytes) => Ok(bytes),
        },
    };
    match fetched {
        Ok(bytes) => wants_page(&who.as_admin(), &context, bytes, true).await,
        Err(refused) => {
            let problems = [Problem {
                field: "plugin",
                text: library_problem(&refused),
            }];
            render(&context, None, &problems, Some(key)).await
        }
    }
}
