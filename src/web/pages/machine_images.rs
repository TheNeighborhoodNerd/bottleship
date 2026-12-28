//! Images on a machine (C5 Task 9): download one with the machine's own
//! registry logins, search Docker Hub through the machine's engine, give
//! one another name, save a container as one, and move one as a `.tar`
//! to and from the browser in pages. Needs the word `images`; Ghostship
//! checks every name again.

use axum::response::Response;
use ghostship_proto::images::{FEATURE_IMAGES, ImageAct, SearchHit, WORD, problem};
use maud::{Markup, html};

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::machines::{self, Hub, Machine, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::admin_machines::owners_machine_for_co_admin;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_IMAGE, ADMIN_MACHINES_IMAGE_EXPORT, ADMIN_MACHINES_IMAGE_SEARCH,
    ADMIN_MACHINES_IMAGE_UPLOAD, answer, redirect,
};
use crate::web::pages::container_page::{Tab, container_address};
use crate::web::pages::machine_storage::{Part, storage_address};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, now};

/// Whether the machine works with images for Bottleship.
pub fn offered(machine: &Machine) -> bool {
    machine.allowed.iter().any(|word| word == WORD)
        && machine
            .features
            .iter()
            .any(|feature| feature == FEATURE_IMAGES)
}

/// Above the images table: download, search, upload.
pub fn tools(machine: &Machine) -> Markup {
    if !offered(machine) {
        return html! { p.hint { (words::IMAGES_OFF) } };
    }
    html! {
        div.image-tools {
            form.image-tool method="post" action=(ADMIN_MACHINES_IMAGE) {
                (hidden_field("id", &machine.id))
                (hidden_field("act", "pull"))
                div.field {
                    label for="image-pull" { (words::IMAGE_PULL_LABEL) }
                    p.hint #image-pull-hint { (words::IMAGE_PULL_HINT) }
                    input.text-input #image-pull type="text" name="image" required maxlength="255" autocomplete="off" spellcheck="false" aria-describedby="image-pull-hint";
                }
                button.button type="submit" { (words::IMAGE_PULL) }
            }
            form.image-tool method="get" action=(ADMIN_MACHINES_IMAGE_SEARCH) {
                (hidden_field("id", &machine.id))
                div.field {
                    label for="image-search" { (words::IMAGE_SEARCH_LABEL) }
                    input.text-input #image-search type="search" name="q" required maxlength="100" autocomplete="off" spellcheck="false";
                }
                button.button.button-secondary type="submit" { (words::IMAGE_SEARCH) }
            }
            form.image-tool method="post" action=(ADMIN_MACHINES_IMAGE_UPLOAD) {
                (hidden_field("id", &machine.id))
                p.hint { (words::IMAGE_UPLOAD_ABOUT) }
                button.button.button-secondary type="submit" { (words::IMAGE_UPLOAD) }
            }
        }
    }
}

/// One image's row: another name, and download as `.tar`. `image`: its
/// first name, or its id when it has none.
pub fn row_tools(machine: &Machine, image: &str) -> Markup {
    html! {
        td.row-actions {
            details.image-row-tools {
                summary.button.button-secondary aria-label=(words::image_tools_label(image)) { (words::IMAGE_TOOLS) }
                form method="post" action=(ADMIN_MACHINES_IMAGE) {
                    (hidden_field("id", &machine.id))
                    (hidden_field("act", "tag"))
                    (hidden_field("source", image))
                    label { (words::IMAGE_TAG_LABEL)
                        input.text-input type="text" name="target" required maxlength="255" autocomplete="off" spellcheck="false";
                    }
                    button.button.button-secondary type="submit" { (words::IMAGE_TAG) }
                }
                form method="post" action=(ADMIN_MACHINES_IMAGE_EXPORT) {
                    (hidden_field("id", &machine.id))
                    (hidden_field("image", image))
                    button.button.button-secondary type="submit" { (words::IMAGE_EXPORT) }
                }
            }
        }
    }
}

/// On a container's Details tab: save it as an image.
pub fn save_form(machine: &Machine, container: &ghostship_proto::Container) -> Markup {
    // The image would hold the container's files and hidden values: only
    // where the host lets those be read (2026-12-24).
    let values_read = machine
        .allowed
        .iter()
        .any(|word| word == ghostship_proto::reveal::WORD);
    if !offered(machine) || container.protected || !values_read {
        return html! {};
    }
    html! {
        details.image-save {
            summary.button.button-secondary { (words::IMAGE_SAVE) }
            form method="post" action=(ADMIN_MACHINES_IMAGE) {
                (hidden_field("id", &machine.id))
                (hidden_field("act", "commit"))
                (hidden_field("container", &container.name))
                div.field {
                    label for="image-save-name" { (words::IMAGE_SAVE_LABEL) }
                    p.hint #image-save-hint { (words::IMAGE_SAVE_HINT) }
                    input.text-input #image-save-name type="text" name="image" required maxlength="255" autocomplete="off" spellcheck="false" aria-describedby="image-save-hint";
                }
                div.field {
                    label for="image-save-note" { (words::IMAGE_SAVE_NOTE) }
                    input.text-input #image-save-note type="text" name="comment" maxlength="300" autocomplete="off";
                }
                button.button type="submit" { (words::IMAGE_SAVE) }
            }
        }
    }
}

/// The request from a form's answers, and the log line for it.
pub(crate) fn act_from(answers: &crate::web::form::FormAnswers) -> Option<(ImageAct, String)> {
    let field = |name: &str| answer(answers, name).trim().to_string();
    match answer(answers, "act") {
        "pull" => {
            let image = field("image");
            let log = words::image_pull_log(&image);
            Some((ImageAct::Pull { image }, log))
        }
        "tag" => {
            let (source, target) = (field("source"), field("target"));
            let log = words::image_tag_log(&source, &target);
            Some((ImageAct::Tag { source, target }, log))
        }
        "commit" => {
            let (container, image) = (field("container"), field("image"));
            let log = words::image_save_log(&container, &image);
            Some((
                ImageAct::Commit {
                    container,
                    image,
                    comment: field("comment"),
                },
                log,
            ))
        }
        _ => None,
    }
}

/// The machine, if this admin may work with its images.
pub(super) async fn machine_for(
    context: &Context,
    who: &TwoStepAdminSession,
    id: &str,
) -> Result<Machine, &'static str> {
    if owners_machine_for_co_admin(context, who.account_id(), id)
        .await
        .unwrap_or(true)
    {
        return Err(words::LOGS_OWNER_ONLY);
    }
    let lookup = id.to_string();
    match context
        .state
        .db
        .read(move |db| machines::get(db, &lookup))
        .await
    {
        Ok(Some(machine)) if offered(&machine) => Ok(machine),
        Ok(Some(_)) => Err(words::IMAGES_OFF),
        _ => Err(words::IMAGES_NO_MACHINE),
    }
}

pub(super) async fn log(
    context: &Context,
    who: &TwoStepAdminSession,
    machine: &Machine,
    line: String,
) {
    log_as(
        &context.state.db,
        who.as_admin(),
        context.from,
        machine.name.clone(),
        line,
    )
    .await;
}

/// [`log`] for work that goes on after its request.
pub(super) async fn log_as(
    db: &crate::db::Db,
    admin: AdminSession,
    from: std::net::IpAddr,
    name: String,
    line: String,
) {
    let at = now();
    let recorded = db
        .call(move |db| {
            record_admin_change(
                db,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((&name, &line)),
                from,
            )
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

pub(super) fn back_with(address: &str, ok: bool, said: String) -> Response {
    let token = machines::keep_answer(ok, said);
    redirect(&[address, "&answer=", &token].concat())
}

/// `POST /admin/machines/image`: download, another name, or save a container.
pub async fn act(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let address = if answer(&answers, "act") == "commit" {
        container_address(&id, answer(&answers, "container"), Some(Tab::Details.key()))
    } else {
        storage_address(&id, Part::Images)
    };
    let Some((asked, line)) = act_from(&answers) else {
        return redirect(ADMIN_MACHINES);
    };
    let machine = match machine_for(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return back_with(&address, false, why.to_string()),
    };
    if let Some(why) = problem(&asked) {
        return back_with(&address, false, why.to_string());
    }
    let hub = Hub::new(context.state.db.clone());
    let came = match asked {
        ImageAct::Pull { image } => hub.pull_image(&machine.id, &image).await,
        other => hub.image_act(&machine.id, other).await,
    };
    log(&context, &who, &machine, words::outcome_log(&line, &came)).await;
    let (ok, said) = words::answer(&came);
    back_with(&address, ok, said)
}

/// `GET /admin/machines/image/search?id=…&q=…`: Docker Hub, through the machine.
pub async fn search(who: TwoStepAdminSession, context: Context) -> Response {
    let id = context.query.get("id").unwrap_or("").to_string();
    let term = context.query.get("q").unwrap_or("").trim().to_string();
    let machine = match machine_for(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return back_with(&storage_address(&id, Part::Images), false, why.to_string()),
    };
    let asked = ImageAct::Search { term: term.clone() };
    let found = match problem(&asked) {
        Some(why) => Err(why.to_string()),
        None => Hub::new(context.state.db.clone())
            .image_search(&machine.id, &term)
            .await
            .map_err(|answer| words::answer(&answer).1),
    };
    let heading = words::image_search_heading(&term, &machine.name);
    let main = html! {
        h1 { (heading) }
        (tools(&machine))
        @match &found {
            Err(why) => p.notice.notice-important role="alert" { (why) },
            Ok(hits) if hits.is_empty() => p { (words::IMAGE_SEARCH_NONE) },
            Ok(hits) => (hits_table(&machine, hits)),
        }
        a.button.button-secondary href=(storage_address(&machine.id, Part::Images)) { (words::IMAGE_BACK) }
    };
    page_titled(&Ui::current(), &heading, found.is_err(), main)
}

fn hits_table(machine: &Machine, hits: &[SearchHit]) -> Markup {
    html! {
        div.table-wrap tabindex="0" role="region" aria-label=(words::IMAGE_SEARCH_LABEL) {
            table.machine-table.storage-table.image-hits {
                thead { tr {
                    th scope="col" { (words::IMAGE_COL_NAME) }
                    th scope="col" { (words::IMAGE_COL_ABOUT) }
                    th.number scope="col" { (words::IMAGE_COL_STARS) }
                    th scope="col" { span.visually-hidden { (words::IMAGE_PULL) } }
                } }
                tbody {
                    @for hit in hits {
                        tr {
                            th scope="row" {
                                code { (hit.name) }
                                @if hit.official { span.badge.image-official { (words::IMAGE_OFFICIAL) } }
                            }
                            td { (hit.description) }
                            td.number { (hit.stars) }
                            td.row-actions {
                                form method="post" action=(ADMIN_MACHINES_IMAGE) {
                                    (hidden_field("id", &machine.id))
                                    (hidden_field("act", "pull"))
                                    (hidden_field("image", &hit.name))
                                    button.button.button-secondary type="submit" aria-label=(words::image_pull_label(&hit.name)) { (words::IMAGE_PULL) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../machine_images_tests.rs"]
mod tests;
