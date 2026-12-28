//! Settings, Appearance, Branding tab (step 24; a tab since 2026-12-14): the name, the tagline, the square icon and
//! the optional wide logo. The name and the logo used to live in General.

use axum::response::Response;
use maud::html;

use crate::auth::{
    AdminSession, IconRefused, LogoRefused, MAX_ICON_BYTES, MAX_LOGO_BYTES, SITE_NAME_MAX,
    SettingsRefused, TAGLINE_MAX, TaglineRefused,
};
use crate::web::pages::common::{
    ADMIN_BRANDING, ADMIN_BRANDING_ICON, ADMIN_BRANDING_ICON_REMOVE, ADMIN_SETTINGS_LOGO,
    ADMIN_SETTINGS_LOGO_REMOVE, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    FAVICON_PATH, FileField, InputKind, LOGO_PATH, NEW_TAB_REL, NoticeKind, Problem, TextField, Ui,
    file_field, notice, page, problem_list, secondary_button, section, submit_button, text_field,
};
use crate::web::{Context, Posted, Uploaded, now};

const PICTURES: &str = ".png,.jpg,.jpeg,.gif,.webp,image/png,image/jpeg,image/gif,image/webp";
const ICON_PICTURES: &str = ".png,.webp,.ico,image/png,image/webp,image/x-icon";
const SELFHST_ICONS: &str = "https://selfh.st/icons/";

struct View {
    site_name: String,
    tagline: String,
    icon_version: Option<i64>,
    logo_version: Option<i64>,
}

async fn view_of(
    context: &Context,
    typed: Option<(String, String)>,
) -> Result<View, crate::auth::AuthError> {
    let auth = &context.site_auth();
    let (site_name, tagline) = match typed {
        Some(typed) => typed,
        None => (auth.site_settings().await?.site_name, auth.tagline().await?),
    };
    Ok(View {
        site_name,
        tagline,
        icon_version: auth.site_icon_version().await?,
        logo_version: auth.logo().await?.map(|logo| logo.version),
    })
}

fn mb(bytes: usize) -> usize {
    (bytes / (1024 * 1024)).max(1)
}

/// `GET /admin/branding`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    crate::web::pages::admin_look_more::ask_behind(&context);
    let view = match view_of(&context, None).await {
        Err(error) => return server_error(error),
        Ok(view) => view,
    };
    let saved = match context.query.get("notice") {
        Some("saved") => Some(Text::BrandingSavedNotice),
        Some("icon_saved") => Some(Text::IconSavedNotice),
        Some("icon_removed") => Some(Text::IconRemovedNotice),
        Some("logo_saved") => Some(Text::LogoSavedNotice),
        Some("logo_removed") => Some(Text::LogoRemovedNotice),
        _ => None,
    };
    form(&Ui::current(), &view, saved, &[])
}

fn name_problems(refused: &[SettingsRefused]) -> Vec<Problem> {
    refused
        .iter()
        .filter_map(|refused| match refused {
            SettingsRefused::SiteNameMissing => Some(Problem {
                field: "site_name",
                text: Text::SiteNameMissing,
            }),
            SettingsRefused::SiteNameTooLong => Some(Problem {
                field: "site_name",
                text: Text::SiteNameTooLong { max: SITE_NAME_MAX },
            }),
            SettingsRefused::SiteNameTaken => Some(Problem {
                field: "site_name",
                text: Text::SiteNameTaken,
            }),
            _ => None,
        })
        .collect()
}

/// `POST /admin/branding`: the name and the tagline.
pub async fn save(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let auth = &context.site_auth();
    let site_name = answer(&answers, "site_name").to_string();
    let tagline = answer(&answers, "tagline").to_string();
    let current = match auth.site_settings().await {
        Err(error) => return server_error(error),
        Ok(current) => current,
    };
    let mut problems = Vec::new();
    if crate::auth::clean_tagline(&tagline).chars().count() > TAGLINE_MAX {
        problems.push(Problem {
            field: "tagline",
            text: Text::TaglineTooLong { max: TAGLINE_MAX },
        });
    }
    let wanted = crate::auth::SiteSettings {
        site_name: site_name.clone(),
        ..current
    };
    // Every field is checked before any is saved, so a refused form changes
    // nothing at all.
    if let Err(refused) = crate::auth::check_settings(&wanted) {
        problems.extend(name_problems(&refused));
    }
    if problems.is_empty() {
        match auth
            .change_settings(&who, wanted, context.from, now())
            .await
        {
            Err(error) => return server_error(error),
            Ok(Ok(())) => {}
            Ok(Err(refused)) => problems.extend(name_problems(&refused)),
        }
    }
    if problems.is_empty() {
        match auth.set_tagline(&who, &tagline, context.from, now()).await {
            Err(error) => return server_error(error),
            Ok(Err(TaglineRefused::TooLong)) => {}
            Ok(Ok(())) => return redirect("/admin/branding?notice=saved"),
        }
    }
    match view_of(&context, Some((site_name, tagline))).await {
        Err(error) => server_error(error),
        Ok(view) => form(&Ui::current(), &view, None, &problems),
    }
}

/// `POST /admin/branding/icon`: the square icon (PNG, WebP or ICO).
pub async fn save_icon(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let problem = if too_big {
        Some(Text::IconTooBig {
            mb: mb(MAX_ICON_BYTES),
        })
    } else if let Some(file) = file {
        match context
            .site_auth()
            .set_site_icon(&who, file.bytes, context.from, now())
            .await
        {
            Err(error) => return server_error(error),
            Ok(Ok(())) => return redirect("/admin/branding?notice=icon_saved#icon-heading"),
            Ok(Err(IconRefused::TooBig)) => Some(Text::IconTooBig {
                mb: mb(MAX_ICON_BYTES),
            }),
            Ok(Err(IconRefused::NotAPicture)) => Some(Text::IconNotAPicture),
        }
    } else {
        Some(Text::IconNeedsFile)
    };
    refused_view(&context, "icon", problem).await
}

/// `POST /admin/branding/icon/remove`.
pub async fn remove_icon(who: AdminSession, posted: Posted) -> Response {
    let context = posted.context;
    match context
        .site_auth()
        .remove_site_icon(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect("/admin/branding?notice=icon_removed#icon-heading"),
    }
}

/// `POST /admin/settings/logo` (the address it always had): the wide logo.
pub async fn save_logo(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let problem = if too_big {
        Some(Text::LogoTooBig {
            mb: mb(MAX_LOGO_BYTES),
        })
    } else if let Some(file) = file {
        match context
            .site_auth()
            .set_logo(&who, file.bytes, context.from, now())
            .await
        {
            Err(error) => return server_error(error),
            Ok(Ok(())) => return redirect("/admin/branding?notice=logo_saved#logo-heading"),
            Ok(Err(LogoRefused::TooBig)) => Some(Text::LogoTooBig {
                mb: mb(MAX_LOGO_BYTES),
            }),
            Ok(Err(LogoRefused::NotAPicture)) => Some(Text::LogoNotAPicture),
        }
    } else {
        Some(Text::LogoNeedsFile)
    };
    refused_view(&context, "logo", problem).await
}

/// `POST /admin/settings/logo/remove`.
pub async fn remove_logo(who: AdminSession, posted: Posted) -> Response {
    let context = posted.context;
    match context
        .site_auth()
        .remove_logo(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(_) => redirect("/admin/branding?notice=logo_removed#logo-heading"),
    }
}

async fn refused_view(context: &Context, field: &'static str, problem: Option<Text>) -> Response {
    let view = match view_of(context, None).await {
        Err(error) => return server_error(error),
        Ok(view) => view,
    };
    let problems: Vec<Problem> = problem
        .map(|text| Problem { field, text })
        .into_iter()
        .collect();
    form(&Ui::current(), &view, None, &problems)
}

fn form(ui: &Ui, view: &View, saved: Option<Text>, problems: &[Problem]) -> Response {
    let main = html! {
        (problem_list(ui, problems))
        (crate::web::ui::page_head(ui, &ui.t(Text::LookTitle), crate::web::ui::PageHead::lead(ui.t(Text::BrandingIntro))))
        (super::admin_look::look_tabs(ui, ADMIN_BRANDING))
        @if let Some(saved) = saved {
            (notice(ui, NoticeKind::Done, saved))
        }
        (section(ui, "name-heading", Text::BrandingNameHeading, None, html! {
        form method="post" action=(ADMIN_BRANDING) novalidate {
            (text_field(ui, &TextField {
                name: "site_name",
                label: Text::SiteNameLabel,
                hint: Some(Text::SiteNameHint { max: SITE_NAME_MAX }),
                value: &view.site_name,
                problem: problem_for(problems, "site_name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(ui, &TextField {
                name: "tagline",
                label: Text::TaglineLabel,
                hint: Some(Text::TaglineHint { max: TAGLINE_MAX }),
                value: &view.tagline,
                problem: problem_for(problems, "tagline"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (submit_button(ui, Text::BrandingSaveButton))
        }
        }))

        (section(ui, "icon-heading", Text::IconHeading, Some(html! { (ui.t(Text::IconIntro { mb: mb(MAX_ICON_BYTES) })) }), html! {
        @if let Some(version) = view.icon_version {
            p { (ui.t(Text::IconCurrent)) }
            p { img.logo-preview src=(format!("{}?v={}", FAVICON_PATH, version)) alt=(ui.t(Text::IconCurrent)); }
        } @else {
            p { (ui.t(Text::IconDefaultNote)) }
        }
        form method="post" action=(ADMIN_BRANDING_ICON) enctype="multipart/form-data" novalidate {
            (file_field(ui, &FileField {
                name: "icon",
                label: Text::IconFileLabel,
                hint: None,
                problem: problem_for(problems, "icon"),
                accept: ICON_PICTURES,
            }))
            (submit_button(ui, Text::IconSaveButton))
        }
        @if view.icon_version.is_some() {
            form method="post" action=(ADMIN_BRANDING_ICON_REMOVE) {
                (secondary_button(ui, Text::IconRemoveButton, None))
            }
        }
        }))

        (section(ui, "logo-heading", Text::LogoHeading, Some(html! { (ui.t(Text::LogoIntro { mb: mb(MAX_LOGO_BYTES) })) }), html! {
        @if let Some(version) = view.logo_version {
            p { (ui.t(Text::LogoCurrent)) }
            p { img.logo-preview src=(format!("{}?v={}", LOGO_PATH, version)) alt=(ui.t(Text::LogoCurrent)); }
        } @else {
            p { (ui.t(Text::LogoNone)) }
        }
        form method="post" action=(ADMIN_SETTINGS_LOGO) enctype="multipart/form-data" novalidate {
            (file_field(ui, &FileField {
                name: "logo",
                label: Text::LogoFileLabel,
                hint: None,
                problem: problem_for(problems, "logo"),
                accept: PICTURES,
            }))
            (submit_button(ui, Text::LogoSaveButton))
        }
        @if view.logo_version.is_some() {
            form method="post" action=(ADMIN_SETTINGS_LOGO_REMOVE) {
                (secondary_button(ui, Text::LogoRemoveButton, None))
            }
        }
        }))

        (section(ui, "app-icons-heading", Text::AppIconsHeading, None, html! {
            p { (ui.t(Text::AppIconsCredit)) }
            p { a href=(SELFHST_ICONS) rel=(NEW_TAB_REL) { (ui.t(Text::AppIconsCreditLink)) } }
        }))
    };
    page(ui, Text::BrandingTitle, !problems.is_empty(), main)
}
