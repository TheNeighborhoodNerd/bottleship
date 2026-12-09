//! `POST /api/sites/{address}/upload` (step 34, `f18`): a script (a CI job)
//! publishes a new version of a site with an admin token.
//!
//! ```sh
//! curl --fail -H "Authorization: Bearer $BOTTLESHIP_TOKEN" \
//!      --data-binary @site.zip https://bottleship.example.com/api/sites/blog.example.com/upload
//! ```
//!
//! The token is checked before a single byte of the body is read. Answers are
//! plain text, one line, for a CI log.

use axum::body::Body;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;

use crate::sites::{SiteId, Upload, UploadOutcome, Uploader};
use crate::tokens::{self, Power, TokenRefused};
use crate::web::text::Text;
use crate::web::ui::Ui;
use crate::web::{Context, now};

fn say(status: StatusCode, words: &str) -> Response {
    let mut response = (status, [words, "\n"].concat()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static(tokens::PLAIN_TEXT),
    );
    response
}

fn unauthorised(ui: &Ui) -> Response {
    let mut response = say(StatusCode::UNAUTHORIZED, &ui.t(Text::TokenRefused));
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static(tokens::CHALLENGE),
    );
    response
}

/// `POST /api/sites/{address}/upload`: the body is the zip (or one HTML file).
pub async fn upload(
    Path(address): Path<String>,
    context: Context,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let ui = Ui::current();
    let Some(token) = tokens::from_headers(&headers) else {
        return unauthorised(&ui);
    };
    let (from, at) = (context.from, now());
    let address = address.trim().to_lowercase();
    // Fast read-only check: if this address is already rate-limited and the
    // token is unknown or not allowed for this site, answer 429 without
    // opening a write transaction.
    let probe = {
        let token = token.clone();
        let address = address.clone();
        context
            .state
            .db
            .read(move |db| {
                if !tokens::must_wait(db, from, at)? {
                    return Ok(false);
                }
                let site = tokens::site_by_address(db, &address)?;
                Ok(tokens::lookup(db, &token, Power::SiteUpload, site.unwrap_or(0), at)?.is_err())
            })
            .await
    };
    match probe {
        Err(_) => return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater)),
        Ok(true) => {
            return say(
                StatusCode::TOO_MANY_REQUESTS,
                &ui.t(Text::TokenTooManyGuesses),
            );
        }
        Ok(false) => {}
    }
    let checked = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let site = tokens::site_by_address(&transaction, &address)?;
            // A site that doesn't exist is checked as site 0, so the answer
            // is the same as for a real token used on the wrong site.
            let result = tokens::check(
                &transaction,
                &token,
                Power::SiteUpload,
                site.unwrap_or(0),
                from,
                at,
            )?;
            // A good token for this site always works; unknown tokens and
            // attempts against other or missing sites are counted and, past
            // the limit, answered "wait" (review, 2026-11-18: others sharing
            // the address can't block a real build job; #136: valid tokens
            // can't enumerate site addresses unthrottled).
            if result.is_err() {
                if tokens::must_wait(&transaction, from, at)? {
                    return Ok(Err(()));
                }
                tokens::wrong_guess(&transaction, from, at)?;
            }
            transaction.commit()?;
            Ok::<Result<Result<_, TokenRefused>, ()>, rusqlite::Error>(Ok(result))
        })
        .await;
    let bearer = match checked {
        Err(_) => return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater)),
        Ok(Err(_)) => {
            return say(
                StatusCode::TOO_MANY_REQUESTS,
                &ui.t(Text::TokenTooManyGuesses),
            );
        }
        Ok(Ok(Err(TokenRefused::NotAllowed))) => {
            return say(StatusCode::FORBIDDEN, &ui.t(Text::TokenNotForThis));
        }
        Ok(Ok(Err(_))) => return unauthorised(&ui),
        Ok(Ok(Ok(bearer))) => bearer,
    };

    // Only now is the body read, into a file in the data folder as it comes.
    let store = crate::sites::store::FileStore::new(context.state.db.data_dir());
    let Ok(mut incoming) = store.upload_file() else {
        return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater));
    };
    // One per site and two in all, each stopping before the disk is full,
    // leaving room for the database (review, 2026-11-18; #132). More are
    // refused at once, never queued, so a token can't make the admin's
    // uploads wait; one that trickles is dropped.
    let Some(_site_turn) = crate::sites::store::SiteTurn::take(bearer.site_id) else {
        return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater));
    };
    let Ok(_receiving) = crate::sites::store::RECEIVING_SCRIPTS.try_acquire() else {
        return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater));
    };
    let mut stream = body.into_data_stream();
    // Each window must bring at least a little; the whole upload also has
    // the server's time limit.
    let wait = crate::sites::store::SCRIPT_PIECE_WAIT;
    let least = crate::sites::store::SCRIPT_MIN_PER_WINDOW;
    let mut window_ends = tokio::time::Instant::now() + wait;
    let mut window_start = 0u64;
    loop {
        let next = match tokio::time::timeout_at(window_ends, stream.next()).await {
            Ok(next) => next,
            // A window ended while waiting: fine if it brought enough.
            Err(_) => {
                if incoming.written().saturating_sub(window_start) < least {
                    return say(StatusCode::REQUEST_TIMEOUT, &ui.t(Text::TokenUploadCut));
                }
                window_start = incoming.written();
                window_ends += wait;
                continue;
            }
        };
        let Some(piece) = next else {
            break;
        };
        let Ok(piece) = piece else {
            return say(StatusCode::BAD_REQUEST, &ui.t(Text::TokenUploadCut));
        };
        if tokio::time::Instant::now() >= window_ends {
            let sent = incoming
                .written()
                .saturating_add(piece.len() as u64)
                .saturating_sub(window_start);
            if sent < least {
                return say(StatusCode::REQUEST_TIMEOUT, &ui.t(Text::TokenUploadCut));
            }
            window_start = incoming.written();
            window_ends += wait;
        }
        match store.room_for(incoming.written(), piece.len() as u64) {
            Ok(true) => {}
            Ok(false) => return say(StatusCode::INSUFFICIENT_STORAGE, &ui.t(Text::TokenNoSpace)),
            Err(_) => return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater)),
        }
        let written = tokio::task::spawn_blocking(move || {
            let written = std::io::Write::write_all(&mut incoming, &piece);
            (incoming, written)
        })
        .await;
        match written {
            Ok((back, Ok(()))) => incoming = back,
            _ => return say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater)),
        }
    }
    let upload = Upload {
        file_name: "upload.zip".to_string(),
        file: incoming,
        folder: String::new(),
    };
    let by = Uploader::Script {
        recheck: crate::sites::Recheck::Token(bearer.token_id),
        made_by: bearer.made_by,
        label: tokens::uploader_label(&ui.t(Text::TokenLabelWord), &bearer.name),
    };
    let outcome = context
        .state
        .sites()
        .upload_by(by, SiteId::new(bearer.site_id), upload, from, at)
        .await;
    match outcome {
        Err(_) => say(StatusCode::SERVICE_UNAVAILABLE, &ui.t(Text::TokenTryLater)),
        Ok(UploadOutcome::Uploaded(number)) => say(
            StatusCode::OK,
            &ui.t(Text::TokenPublished { version: number }),
        ),
        Ok(UploadOutcome::SiteGone) => say(StatusCode::FORBIDDEN, &ui.t(Text::TokenNotForThis)),
        Ok(UploadOutcome::Refused(refused)) => say(
            StatusCode::UNPROCESSABLE_ENTITY,
            &ui.t(super::admin_sites::upload_problem(&refused)),
        ),
    }
}
