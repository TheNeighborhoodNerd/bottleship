//! Importing people from Jellyfin or Plex: first what it would do and how
//! many people that is, then a progress bar, then what it did.

use axum::http::{HeaderName, HeaderValue};
use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{ImportReport, ImportStage, Service, TwoStepAdminSession};
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_IMPORT_PEOPLE, ADMIN_LOGINS, answer, is_owner, owner_only, redirect,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, labelled_value, notice, page, submit_button};
use crate::web::{Context, Posted, now};

/// `GET /admin/logins/import`: wherever this admin's import stands.
pub async fn show(who: TwoStepAdminSession, context: Context) -> Response {
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let ui = Ui::current();
    let stage = context.state.auth.import_stage(&who.as_admin(), now());
    let running = matches!(stage, Some((_, ImportStage::Running { .. })));
    let body = match stage {
        None => html! {
            (notice(&ui, NoticeKind::Important, Text::ImportPeopleAgain))
            (back(&ui, Text::ImportPeopleBack, ADMIN_LOGINS))
        },
        Some((
            service,
            ImportStage::Asking {
                would,
                blocked,
                token,
            },
        )) => ask(&ui, service, &would, &blocked, &token),
        Some((_, ImportStage::Running { done, total })) => html! {
            h2 #adding { (ui.t(Text::ImportPeopleAdding)) }
            progress.import-progress value=(done) max=(total.max(1)) aria-labelledby="adding" {}
            p { (ui.t(Text::ImportPeopleProgress { done, total })) }
        },
        Some((service, ImportStage::Done(report))) => html! {
            (done(&ui, service, &report))
            (back(&ui, Text::ImportPeopleBack, place(service)))
        },
        Some((service, ImportStage::Failed { added })) => html! {
            (notice(&ui, NoticeKind::Important, Text::ImportPeopleFailed { added }))
            (back(&ui, Text::ImportPeopleBack, place(service)))
        },
    };
    let mut response = page(
        &ui,
        Text::ImportPeopleTitle,
        false,
        html! {
            h1 { (ui.t(Text::ImportPeopleTitle)) }
            (body)
        },
    );
    // Looks again each second until it is done, with no script needed.
    if running {
        response.headers_mut().insert(
            HeaderName::from_static("refresh"),
            HeaderValue::from_static("1"),
        );
    }
    response
}

/// `POST /admin/logins/import`: the admin's yes.
pub async fn start(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    if !is_owner(&posted.context, who.account_id()).await {
        return owner_only(ADMIN_LOGINS);
    }
    let Posted { context, answers } = posted;
    context.state.auth.start_import(
        &who.as_admin(),
        answer(&answers, "list"),
        context.from,
        now(),
    );
    redirect(ADMIN_IMPORT_PEOPLE)
}

/// The service's section on Sign-in options.
fn place(service: Service) -> &'static str {
    match service {
        Service::Jellyfin => "/admin/logins#jellyfin",
        Service::Plex | Service::Provider => "/admin/logins#plex",
    }
}

fn back(ui: &Ui, text: Text, to: &str) -> Markup {
    html! { p { a href=(to) { (ui.t(text)) } } }
}

fn done(ui: &Ui, service: Service, report: &ImportReport) -> Markup {
    match service {
        Service::Jellyfin => super::admin_jellyfin::report_section(ui, report),
        Service::Plex | Service::Provider => super::admin_plex::report_section(ui, report),
    }
}

/// What the import would do, and the button that does it.
fn ask(ui: &Ui, service: Service, would: &ImportReport, blocked: &[String], token: &str) -> Markup {
    let coming = would.added.len();
    let skipped = would.name_taken.len() + would.disabled.len() + would.bad_name.len();
    let mut signed_out: Vec<&String> = would.gone.iter().chain(blocked).collect();
    signed_out.sort();
    html! {
        @if coming == 0 {
            (notice(ui, NoticeKind::Done, Text::ImportPeopleNewNone))
        } @else {
            h2 {
                (ui.t(Text::ImportPeopleAsk { count: coming, plex: service == Service::Plex }))
            }
        }
        (labelled_value(ui, Text::ImportPeopleWillAdd, &coming.to_string()))
        (labelled_value(ui, Text::ImportPeopleAlready, &would.already.to_string()))
        @if skipped > 0 {
            (labelled_value(ui, Text::ImportPeopleWillSkip, &skipped.to_string()))
        }
        @if !signed_out.is_empty() {
            (labelled_value(ui, Text::ImportPeopleWillSignOut, &signed_out.len().to_string()))
        }
        @if coming + skipped + signed_out.len() > 0 {
            details {
                summary { (ui.t(Text::ImportPeopleShowNames)) }
                (names(ui, Text::ImportPeopleWillAdd, would.added.iter()))
                @if !would.cleaned.is_empty() {
                    h3 { (ui.t(Text::ImportPeopleCleaned)) }
                    ul {
                        @for (theirs, ours) in &would.cleaned {
                            li {
                                span.spaces-shown { (theirs) }
                                (ui.t(Text::ImportPeopleCleanedArrow))
                                (ours)
                            }
                        }
                    }
                }
                (names(ui, Text::ImportPeopleSkipTaken, would.name_taken.iter()))
                (names(ui, Text::ImportPeopleSkipDisabled, would.disabled.iter()))
                (names(ui, Text::ImportPeopleSkipBadName, would.bad_name.iter()))
                (names(ui, Text::ImportPeopleWillSignOut, signed_out.iter().copied()))
            }
        }
        @if coming + signed_out.len() > 0 {
            form method="post" action=(ADMIN_IMPORT_PEOPLE) {
                (hidden_field("list", token))
                (submit_button(ui, if coming > 0 {
                    Text::ImportPeopleAdd { count: coming }
                } else {
                    Text::ImportPeopleSignOutButton
                }))
            }
            (back(ui, Text::ImportPeopleCancel, place(service)))
        } @else {
            (back(ui, Text::ImportPeopleBack, place(service)))
        }
    }
}

fn names<'a>(ui: &Ui, label: Text, list: impl ExactSizeIterator<Item = &'a String>) -> Markup {
    html! {
        @if list.len() > 0 {
            h3 { (ui.t(label)) }
            ul {
                @for name in list {
                    li { (name) }
                }
            }
        }
    }
}
