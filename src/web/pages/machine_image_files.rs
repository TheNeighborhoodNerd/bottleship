//! An image as a `.tar` file (C5 Task 9): downloaded from the machine
//! page by page while the browser saves it, or uploaded (after the admin
//! confirms it's them) and sent on in pages as it arrives, then loaded by
//! the machine's engine. Never kept by Bottleship.

use axum::body::{Body, Bytes};
use axum::extract::Multipart;
use axum::extract::multipart::Field;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use ghostship_proto::images::{ImageAct, MAX_IMPORT_BYTES, PAGE_BYTES, problem};
use maud::html;

use super::common::answer;
use super::machine_images::{back_with, log, machine_for};
use crate::auth::TwoStepAdminSession;
use crate::machines::{Answer, Hub, words};
use crate::web::confirm::Confirmed;
use crate::web::pages::common::{
    ADMIN_MACHINES, ADMIN_MACHINES_IMAGE_IMPORT, redirect, server_error,
};
use crate::web::pages::machine_storage::{Part, storage_address};
use crate::web::ui::{Ui, hidden_field, page_titled};
use crate::web::{Context, Posted, now};

fn random_name() -> Option<String> {
    crate::auth::random_bytes::<16>()
        .ok()
        .map(|bytes| crate::auth::hex(&bytes))
}

fn no_store(response: &mut Response) {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
}

/// A download in progress: where it has got to.
struct Download {
    hub: Hub,
    machine: String,
    export: String,
    offset: u64,
    size: u64,
    /// Whether the machine was told it is over.
    ended: bool,
}

impl Download {
    /// The machine's file goes, whatever happened.
    async fn end(&mut self) {
        self.ended = true;
        let name = self.export.clone();
        let _ = self
            .hub
            .image_act(&self.machine, ImageAct::End { name })
            .await;
    }
}

/// A download the browser dropped half way still frees the machine's
/// place and file.
impl Drop for Download {
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        let hub = self.hub.clone();
        let machine = std::mem::take(&mut self.machine);
        let name = std::mem::take(&mut self.export);
        tokio::spawn(async move {
            let _ = hub.image_act(&machine, ImageAct::End { name }).await;
        });
    }
}

/// `POST /admin/machines/image/export`: the image as a `.tar`, read from
/// the machine page by page while the browser downloads it.
pub async fn export(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let image = answer(&answers, "image").trim().to_string();
    let address = storage_address(&id, Part::Images);
    let machine = match machine_for(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return back_with(&address, false, why.to_string()),
    };
    let Some(export) = random_name() else {
        return back_with(&address, false, words::IMAGE_NO_RANDOM.to_string());
    };
    let asked = ImageAct::ExportStart {
        image: image.clone(),
        export: export.clone(),
    };
    if let Some(why) = problem(&asked) {
        return back_with(&address, false, why.to_string());
    }
    let hub = Hub::new(context.state.db.clone());
    // Made first: a browser that leaves while the machine is still saving
    // the image frees its place and file too.
    let mut download = Download {
        hub: hub.clone(),
        machine: machine.id.clone(),
        export: export.clone(),
        offset: 0,
        size: 0,
        ended: false,
    };
    let started = hub.image_export_start(&machine.id, &image, &export).await;
    let line = words::image_export_log(&image);
    let size = match started {
        Ok(size) => {
            download.size = size;
            log(
                &context,
                &who,
                &machine,
                words::outcome_log(&line, &Answer::Done(String::new())),
            )
            .await;
            size
        }
        Err(came) => {
            log(&context, &who, &machine, words::outcome_log(&line, &came)).await;
            let (ok, said) = words::answer(&came);
            return back_with(&address, ok, said);
        }
    };
    let pages = futures_util::stream::unfold(Some(download), |state| async move {
        let mut download = state?;
        if download.offset >= download.size {
            download.end().await;
            return None;
        }
        let read = download
            .hub
            .image_export_page(&download.machine, &download.export, download.offset)
            .await;
        match read {
            Ok((page, last)) if !page.is_empty() || last => {
                download.offset += page.len() as u64;
                if download.offset > download.size {
                    download.end().await;
                    return Some((Err(std::io::Error::other(words::IMAGE_EXPORT_BROKE)), None));
                }
                if last {
                    download.end().await;
                    return Some((Ok(Bytes::from(page)), None));
                }
                Some((Ok(Bytes::from(page)), Some(download)))
            }
            _ => {
                download.end().await;
                Some((Err(std::io::Error::other(words::IMAGE_EXPORT_BROKE)), None))
            }
        }
    });
    let disposition = ghostship_proto::images::content_disposition(&image);
    let mut response = (
        [
            (header::CONTENT_TYPE, "application/x-tar".to_string()),
            (header::CONTENT_LENGTH, size.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        Body::from_stream(pages),
    )
        .into_response();
    no_store(&mut response);
    response
}

/// `POST /admin/machines/image/upload`: the upload page, once the admin
/// has confirmed it's them (the file's form can't ask for the password).
pub async fn upload_form(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let id = answer(&answers, "id").to_string();
    let machine = match machine_for(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return back_with(&storage_address(&id, Part::Images), false, why.to_string()),
    };
    let heading = words::image_upload_heading(&machine.name);
    let main = html! {
        h1 { (heading) }
        p.hint #image-file-hint { (words::IMAGE_UPLOAD_HINT) }
        // The machine's id comes first: it is read before the file.
        form.image-upload method="post" action=(ADMIN_MACHINES_IMAGE_IMPORT) enctype="multipart/form-data" {
            (hidden_field("id", &machine.id))
            div.field {
                label for="image-file" { (words::IMAGE_UPLOAD_FILE) }
                input #image-file type="file" name="file" required accept=".tar,application/x-tar" aria-describedby="image-file-hint";
            }
            button.button type="submit" { (words::IMAGE_UPLOAD_SEND) }
        }
        a.button.button-secondary href=(storage_address(&machine.id, Part::Images)) { (words::IMAGE_BACK) }
    };
    let mut response = page_titled(&Ui::current(), &heading, false, main);
    no_store(&mut response);
    response
}

/// The upload's size from its request, refused over the cap before any of
/// it is read or sent. A little more than the file (the form around it).
pub(crate) fn upload_size(headers: &HeaderMap) -> Result<u64, &'static str> {
    let size = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .ok_or(words::IMAGE_UPLOAD_NO_SIZE)?;
    if size == 0 || size > MAX_IMPORT_BYTES {
        return Err(words::IMAGE_UPLOAD_TOO_BIG);
    }
    Ok(size)
}

/// The most the route takes: the cap and room for the form around it.
pub fn upload_bytes() -> usize {
    usize::try_from(MAX_IMPORT_BYTES + 1024 * 1024).unwrap_or(usize::MAX)
}

async fn small_text(mut field: Field<'_>) -> Option<String> {
    let mut text = Vec::new();
    while let Ok(Some(chunk)) = field.chunk().await {
        text.extend_from_slice(&chunk);
        if text.len() > 128 {
            return None;
        }
    }
    String::from_utf8(text).ok()
}

/// `POST /admin/machines/image/import`: the file, sent on to the machine
/// in pages as it arrives, then loaded by its engine.
pub async fn import(
    who: TwoStepAdminSession,
    (context, headers, mut multipart): (Context, HeaderMap, Multipart),
) -> Response {
    let size = upload_size(&headers);
    // The machine's id is the form's first field.
    let id = match multipart.next_field().await {
        Ok(Some(field)) if field.name() == Some("id") => {
            small_text(field).await.unwrap_or_default()
        }
        _ => return redirect(ADMIN_MACHINES),
    };
    let address = storage_address(&id, Part::Images);
    let size = match size {
        Ok(size) => size,
        Err(why) => return back_with(&address, false, why.to_string()),
    };
    // The upload page asked for the password; ten minutes later it asks again.
    let Some(token) = context.token.clone() else {
        return redirect(ADMIN_MACHINES);
    };
    match context
        .state
        .auth
        .confirmed_lately(token.as_str(), now())
        .await
    {
        Err(error) => return server_error(error),
        Ok(false) => return back_with(&address, false, words::IMAGE_CONFIRM_AGAIN.to_string()),
        Ok(true) => {}
    }
    let machine = match machine_for(&context, &who, &id).await {
        Ok(machine) => machine,
        Err(why) => return back_with(&address, false, why.to_string()),
    };
    let mut file = match multipart.next_field().await {
        Ok(Some(field)) if field.name() == Some("file") => field,
        _ => return back_with(&address, false, words::IMAGE_UPLOAD_NO_FILE.to_string()),
    };
    let Some(import) = random_name() else {
        return back_with(&address, false, words::IMAGE_NO_RANDOM.to_string());
    };
    let hub = Hub::new(context.state.db.clone());
    let line = words::image_upload_log();
    let start = ImageAct::ImportStart {
        size,
        import: import.clone(),
    };
    if let Some(why) = problem(&start) {
        return back_with(&address, false, why.to_string());
    }
    let started = hub.image_act(&machine.id, start).await;
    if !matches!(started, Answer::Done(_)) {
        log(
            &context,
            &who,
            &machine,
            words::outcome_log(&line, &started),
        )
        .await;
        let (ok, said) = words::answer(&started);
        return back_with(&address, ok, said);
    }
    let sent = send_pages(&hub, &machine.id, &import, &mut file).await;
    let came = match sent {
        Ok(()) => {
            let name = import.clone();
            hub.image_act(&machine.id, ImageAct::ImportEnd { import: name })
                .await
        }
        Err(came) => {
            let _ = hub
                .image_act(&machine.id, ImageAct::End { name: import })
                .await;
            came
        }
    };
    log(&context, &who, &machine, words::outcome_log(&line, &came)).await;
    let (ok, said) = words::answer(&came);
    back_with(&address, ok, said)
}

/// The file in [`PAGE_BYTES`] pages, in order, each answered before the next.
async fn send_pages(
    hub: &Hub,
    machine: &str,
    import: &str,
    file: &mut Field<'_>,
) -> Result<(), Answer> {
    let mut waiting: Vec<u8> = Vec::with_capacity(PAGE_BYTES * 2);
    let mut offset: u64 = 0;
    let mut finished = false;
    while !finished {
        match file.chunk().await {
            Ok(Some(chunk)) => waiting.extend_from_slice(&chunk),
            Ok(None) => finished = true,
            Err(_) => return Err(Answer::Refused(words::IMAGE_UPLOAD_BROKE.to_string())),
        }
        while waiting.len() >= PAGE_BYTES || (finished && !waiting.is_empty()) {
            let take = waiting.len().min(PAGE_BYTES);
            let page: Vec<u8> = waiting.drain(..take).collect();
            let act = ImageAct::ImportPage {
                import: import.to_string(),
                offset,
                data: ghostship_proto::terminal::encode(&page),
            };
            match hub.image_act(machine, act).await {
                Answer::Done(_) => offset += page.len() as u64,
                other => return Err(other),
            }
        }
    }
    if offset == 0 {
        return Err(Answer::Refused(words::IMAGE_UPLOAD_NO_FILE.to_string()));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../machine_image_files_tests.rs"]
mod tests;
