//! What a page needs to know about the request it is answering.
//!
//! The gate (see [`crate::web`]) works these out once per request: the
//! visitor's real address, and the login session if the cookie is good. Pages
//! then ask for a [`Context`] (or a [`Posted`], for a sent form) instead of
//! reading headers themselves, so none of them can get it wrong.

use std::net::IpAddr;

use axum::extract::{FromRequest, FromRequestParts, Multipart, Request};
use axum::http::StatusCode;
use axum::http::header::HOST;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use crate::auth::Session;
use crate::web::form::{FormAnswers, MAX_FIELDS};
use crate::web::text::Text;
use crate::web::{AppState, ClientAddress};

/// The secret from a visitor's login cookie, kept so a page can end that
/// login, or finish a two-factor set-up for it. Only present when the cookie
/// is a live login.
///
/// It is the key to the session, so it never prints in logs or error text.
#[derive(Clone)]
pub struct SessionToken(String);

impl SessionToken {
    pub(crate) fn new(token: String) -> Self {
        Self(token)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionToken(hidden)")
    }
}

/// Everything about a request except its body.
pub struct Context {
    pub state: AppState,
    /// Where the request really came from (for the guessing limits).
    pub from: IpAddr,
    /// The login session, if there is one. Pages that need one ask for the
    /// matching session type instead; this is for pages anyone may open but
    /// that change what they show to people who are signed in.
    pub session: Option<Session>,
    pub token: Option<SessionToken>,
    /// The answers in the web address (`?name=value`).
    pub query: FormAnswers,
    /// The address the browser asked for (the `Host` header), as sent: it
    /// may hold a port, `bottleship.lan:8585`.
    pub host: Option<String>,
    /// The visitor is on the home network: in home-network mode, Bottleship's
    /// simple check (a home address, no proxy in between, a local name);
    /// online, the real visitor address Caddy reported is a home one. Used
    /// for "home network only" dashboards; the full rules come with the
    /// login gate (step 12).
    pub at_home: bool,
    /// How the visitor reached Bottleship (`https` through Caddy once online).
    pub scheme: crate::net::Scheme,
    /// The browser's cookie for a Plex sign-in waiting on Plex's page, if it
    /// has one (see `pages::plex_login`).
    pub plex_cookie: Option<String>,
    /// The browser's `Sec-Fetch-Site` (`same-origin`, `same-site`, …), if it
    /// sent one: which page started this request.
    pub fetch_site: Option<String>,
    /// The browser's `Referer`, if it sent one: where the visitor came from.
    pub referrer: Option<String>,
    /// The address asked for, path and `?` part, as sent (`/p/menu?sent=1`).
    pub here: String,
    /// The browser's `User-Agent`, if it sent one (a sign-in's device).
    pub agent: String,
}

impl Context {
    /// The site whose settings this admin page shows (`?site=`, checked
    /// against the real sites; the main site otherwise).
    pub fn site(&self) -> crate::hub_site::HubSiteId {
        crate::web::ui::Ui::chosen_site()
    }

    pub fn pages(&self) -> crate::content::Pages {
        self.state.pages().in_site(self.site())
    }

    pub fn sidebar(&self) -> crate::sidebar::Sidebar {
        self.state.sidebar().in_site(self.site())
    }

    pub fn sites(&self) -> crate::sites::Sites {
        self.state.sites().in_hub_site(self.site())
    }

    pub fn apps(&self) -> crate::apps::Apps {
        self.state.apps().in_site(self.site())
    }

    pub fn announcements(&self) -> crate::announcements::Announcements {
        self.state.announcements().in_site(self.site())
    }

    pub fn dashboards(&self) -> crate::dashboards::Dashboards {
        self.state.dashboards().in_site(self.site())
    }

    pub fn redirects(&self) -> crate::redirects::Redirects {
        self.state.redirects().in_site(self.site())
    }

    pub fn site_auth(&self) -> crate::auth::Auth {
        self.state.auth.in_site(self.site())
    }
}

/// A request with a form in it: [`Context`], plus what the visitor typed.
pub struct Posted {
    pub context: Context,
    pub answers: FormAnswers,
}

/// The most a Bottleship form may send. Its forms are short; a larger body is
/// someone trying to tie the server up.
pub const MAX_FORM_BYTES: usize = 16 * 1024;

/// The text box on a page's editor where HTML is pasted (#464), and the
/// most it may hold. A bigger page is uploaded as a file.
pub const PASTED_HTML_FIELD: &str = "html";
pub const MAX_PASTED_HTML_BYTES: usize = 1024 * 1024;

fn without_address() -> Response {
    // The gate always records the address, so this can only mean a page was
    // wired up without the gate. Refuse rather than guess.
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Bottleship could not tell where this request came from.",
    )
        .into_response()
}

impl FromRequestParts<AppState> for Context {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(ClientAddress(from)) = parts.extensions.get::<ClientAddress>().copied() else {
            return Err(without_address());
        };
        let Some(arrived) = parts.extensions.get::<crate::net::Arrival>().copied() else {
            return Err(without_address());
        };
        let at_home = if arrived.via_caddy {
            arrived.at_home(&state.home_networks)
        } else {
            crate::net::home_network_check(from, &parts.headers, &state.home_networks).is_ok()
        };
        Ok(Self {
            state: state.clone(),
            from,
            session: parts.extensions.get::<Session>().cloned(),
            token: parts.extensions.get::<SessionToken>().cloned(),
            query: FormAnswers::parse(parts.uri.query().unwrap_or("")),
            host: parts
                .headers
                .get(HOST)
                .and_then(|host| host.to_str().ok())
                .map(str::to_string),
            at_home,
            scheme: arrived.scheme,
            plex_cookie: crate::web::hosted::cookie_value(
                &parts.headers,
                crate::web::plex_cookie::cookie_name(arrived.scheme),
            ),
            fetch_site: parts
                .headers
                .get("sec-fetch-site")
                .and_then(|site| site.to_str().ok())
                .map(str::to_string),
            referrer: parts
                .headers
                .get(axum::http::header::REFERER)
                .and_then(|referrer| referrer.to_str().ok())
                .map(str::to_string),
            agent: parts
                .headers
                .get(axum::http::header::USER_AGENT)
                .and_then(|agent| agent.to_str().ok())
                .unwrap_or_default()
                .chars()
                .take(300)
                .collect(),
            here: parts
                .uri
                .path_and_query()
                .map_or_else(|| "/".to_string(), |here| here.as_str().to_string()),
        })
    }
}

/// A form's context and its body, still encoded.
// The error is the refusal the extractors answer with, as it is.
#[allow(clippy::result_large_err)]
async fn read_form(request: Request, state: &AppState) -> Result<(Context, String), Response> {
    let (mut parts, body) = request.into_parts();
    let context = Context::from_request_parts(&mut parts, state).await?;
    let request = Request::from_parts(parts, body);
    // Reading the body stops at the limit the gate set (`MAX_FORM_BYTES`).
    let text = String::from_request(request, state)
        .await
        .map_err(IntoResponse::into_response)?;
    Ok((context, text))
}

impl FromRequest<AppState> for Posted {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let (context, text) = read_form(request, state).await?;
        Ok(Self {
            context,
            answers: FormAnswers::parse(&text),
        })
    }
}

/// [`Posted`] for a form that ticks a list one box at a time: it keeps an
/// answer for every box ([`FormAnswers::parse_list`]). The same limit on the
/// bytes sent.
pub struct PostedList {
    pub context: Context,
    pub answers: FormAnswers,
}

impl FromRequest<AppState> for PostedList {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let (context, text) = read_form(request, state).await?;
        Ok(Self {
            context,
            answers: FormAnswers::parse_list(&text),
        })
    }
}

/// A small file a browser sent with a form (custom CSS, a page's picture),
/// held in memory. The route's limit keeps it small.
#[derive(Debug, Clone)]
pub struct FileUpload {
    /// The name the file had on the admin's computer.
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// A request with a form that sends a small file: [`Context`], the form's
/// other answers, and the file.
pub struct Uploaded {
    pub context: Context,
    pub answers: FormAnswers,
    /// `None` when no file was chosen.
    pub file: Option<FileUpload>,
    /// The request was longer than the route allows, so reading stopped.
    /// The page says the file is too big rather than showing an error.
    pub too_big: bool,
}

impl FromRequest<AppState> for Uploaded {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let (mut parts, body) = request.into_parts();
        let context = Context::from_request_parts(&mut parts, state).await?;
        let request = Request::from_parts(parts, body);
        let mut multipart = Multipart::from_request(request, state)
            .await
            .map_err(IntoResponse::into_response)?;

        let mut pairs = Vec::new();
        let mut file = None;
        let mut too_big = false;
        loop {
            let field = match multipart.next_field().await {
                Ok(Some(field)) => field,
                Ok(None) => break,
                Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                    too_big = true;
                    break;
                }
                Err(error) => return Err(error.into_response()),
            };
            let name = field.name().unwrap_or("").to_string();
            let file_name = field.file_name().map(str::to_string);
            // Reading stops at the route's limit (see `admin_upload_with`).
            let bytes = match field.bytes().await {
                Ok(bytes) => bytes,
                Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                    too_big = true;
                    break;
                }
                Err(error) => return Err(error.into_response()),
            };
            match file_name {
                // A form with no file chosen still sends the field, empty.
                Some(file_name)
                    if file.is_none() && !(file_name.is_empty() && bytes.is_empty()) =>
                {
                    file = Some(FileUpload {
                        file_name,
                        bytes: Vec::from(bytes),
                    });
                }
                Some(_) => {}
                None if pairs.len() < MAX_FIELDS && bytes.len() <= MAX_FORM_BYTES => {
                    pairs.push((name, String::from_utf8_lossy(&bytes).into_owned()));
                }
                None => {}
            }
        }
        Ok(Self {
            context,
            answers: FormAnswers::from_pairs(pairs),
            file,
            too_big,
        })
    }
}

/// A request with a form that sends a website (any size, 2026-11-13):
/// [`Context`], the form's other answers, and the file, written to a
/// temporary file in the data folder piece by piece as it arrives, never
/// held whole in memory.
pub struct UploadedSite {
    pub context: Context,
    pub answers: FormAnswers,
    /// `None` when no file was chosen.
    pub file: Option<crate::sites::Upload>,
}

impl FromRequest<AppState> for UploadedSite {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let (mut parts, body) = request.into_parts();
        let context = Context::from_request_parts(&mut parts, state).await?;
        let request = Request::from_parts(parts, body);
        let mut multipart = Multipart::from_request(request, state)
            .await
            .map_err(IntoResponse::into_response)?;
        let store = crate::sites::store::FileStore::new(state.db.data_dir());

        let mut pairs = Vec::new();
        let mut file = None;
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(IntoResponse::into_response)?
        {
            let name = field.name().unwrap_or("").to_string();
            match field.file_name().map(str::to_string) {
                Some(file_name) if file.is_none() => {
                    // A few at a time, each leaving room on the disk (#132).
                    let _receiving = crate::sites::store::RECEIVING_PAGES
                        .acquire()
                        .await
                        .map_err(|_| {
                            crate::web::pages::common::server_error(
                                crate::auth::AuthError::Interrupted,
                            )
                        })?;
                    let mut incoming = store.upload_file().map_err(files_failed)?;
                    while let Some(piece) =
                        field.chunk().await.map_err(IntoResponse::into_response)?
                    {
                        if !store
                            .room_for(incoming.written(), piece.len() as u64)
                            .map_err(files_failed)?
                        {
                            return Err(disk_full());
                        }
                        // Written on a helper thread: a slow disk mustn't
                        // hold up other visitors.
                        let (back, written) = tokio::task::spawn_blocking(move || {
                            let written = std::io::Write::write_all(&mut incoming, &piece);
                            (incoming, written)
                        })
                        .await
                        .map_err(|_| {
                            crate::web::pages::common::server_error(
                                crate::auth::AuthError::Interrupted,
                            )
                        })?;
                        incoming = back;
                        written.map_err(files_failed)?;
                    }
                    // A form with no file chosen still sends the field, empty.
                    if !(file_name.is_empty() && incoming.written() == 0) {
                        file = Some(crate::sites::Upload {
                            file_name,
                            file: incoming,
                            folder: String::new(),
                        });
                    }
                }
                Some(_) => {}
                None => {
                    // Read piece by piece and stop at the limit, so a huge
                    // text box is never held whole in memory. HTML pasted
                    // into a page (#464) may be a whole page.
                    let limit = if name == PASTED_HTML_FIELD {
                        MAX_PASTED_HTML_BYTES
                    } else {
                        MAX_FORM_BYTES
                    };
                    let mut bytes = Vec::new();
                    while let Some(piece) =
                        field.chunk().await.map_err(IntoResponse::into_response)?
                    {
                        if bytes.len() + piece.len() > limit {
                            return Err(StatusCode::PAYLOAD_TOO_LARGE.into_response());
                        }
                        bytes.extend_from_slice(&piece);
                    }
                    if pairs.len() < MAX_FIELDS {
                        pairs.push((name, String::from_utf8_lossy(&bytes).into_owned()));
                    }
                }
            }
        }
        Ok(Self {
            context,
            answers: FormAnswers::from_pairs(pairs),
            file,
        })
    }
}

/// The answer when the data folder can't take an upload (a full disk, say).
/// The upload stopped: the disk is nearly full (#132).
fn disk_full() -> Response {
    let ui = crate::web::ui::Ui::current();
    let main = maud::html! {
        h1 { (ui.t(Text::UploadDiskFullTitle)) }
        p { (ui.t(Text::TokenNoSpace)) }
    };
    crate::web::pages::common::with_status(
        StatusCode::INSUFFICIENT_STORAGE,
        crate::web::ui::page(&ui, Text::UploadDiskFullTitle, true, main),
    )
}

fn files_failed(error: std::io::Error) -> Response {
    crate::web::pages::common::server_error(crate::auth::AuthError::Files(error))
}
