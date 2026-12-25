//! The only place routes are added (f49).
//!
//! Every route must say who may open it: `public_`, `member_`, `admin_` or
//! `two_step_admin_`. All but `public_` only accept a handler whose first
//! argument is the matching session, so a page can't be filed under "admin"
//! and then forget to check. Adding routes to axum's `Router` directly is
//! blocked by the linter everywhere else (see `clippy.toml`).
//!
//! Routes that read use `*_get`; routes that change things use `*_post`. Every
//! POST passes the cross-site check in the gate before any page code runs
//! (see [`crate::web::csrf`]), so a page can't forget it either.
#![allow(
    clippy::disallowed_methods,
    reason = "this module is the one allowed doorway to axum's Router"
)]

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::handler::Handler;
use axum::routing::{get, post};

use crate::auth::{AdminSession, TwoStepAdminSession, UserSession};

/// The most a script may send to an API address (not a website upload).
/// Handlers that read the body themselves, after the token, use it too.
pub const SCRIPT_BODY_LIMIT: usize = 64 * 1024;

/// A set of routes, each with an access decision.
///
/// `S` is whatever the handlers share (Bottleship's `AppState`; `()` in small tests).
pub struct Routes<S = ()> {
    router: Router<S>,
}

impl<S> Default for Routes<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<S> Routes<S>
where
    S: Clone + Send + Sync + 'static,
{
    pub fn new() -> Self {
        Self {
            router: Router::new(),
        }
    }

    /// A page anyone may open, logged in or not. Choosing this is a decision:
    /// nothing private may be shown here.
    pub fn public_get<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// A form anyone may send, logged in or not (signing in, first-run
    /// set-up). Choosing this is a decision: it must be safe for a stranger.
    pub fn public_post<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        Self {
            router: self.router.route(path, post(handler)),
        }
    }

    /// [`Routes::public_post`] with its own body limit, larger than the
    /// usual form's.
    pub fn public_post_limited<H, T>(self, path: &str, handler: H, max: usize) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        Self {
            router: self.router.route(
                path,
                post(handler).layer(axum::extract::DefaultBodyLimit::max(max)),
            ),
        }
    }

    /// [`Routes::public_post`] for a handler that streams its body itself
    /// (a script's site upload, checked by its token before reading).
    pub fn public_post_unlimited<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::disable())),
        }
    }

    /// An address for programs with a token (step 35): any methods, a 64 KB
    /// body limit. Like [`Routes::public_post`], safe for a stranger to
    /// reach: the handler checks the token first.
    pub fn script_route(self, path: &str, methods: axum::routing::MethodRouter<S>) -> Self
    where
        S: Clone + Send + Sync + 'static,
    {
        Self {
            router: self.router.route(
                path,
                methods.layer(DefaultBodyLimit::max(SCRIPT_BODY_LIMIT)),
            ),
        }
    }

    /// What answers any address no other route has: Bottleship's "page not found".
    /// Anyone may open it, so it must show nothing private.
    pub fn public_fallback<H, T>(self, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        Self {
            router: self.router.fallback(handler),
        }
    }

    /// A form for anyone that sends a file of any size: the first-run
    /// screen's "Restore from a backup". The handler itself refuses unless
    /// Bottleship has no accounts yet, before reading any of the file.
    pub fn public_upload<H, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<T, S>,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::disable())),
        }
    }

    /// A form for anyone who has fully logged in. The handler's first
    /// argument must be a [`UserSession`], and it takes one more argument
    /// after it (the form).
    pub fn member_post_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, UserSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self.router.route(path, post(handler)),
        }
    }

    /// A form with a small file in it for anyone fully logged in (a picture
    /// sent with a report). The request may be up to `max_bytes` long.
    pub fn member_upload_with<H, M, T>(self, path: &str, handler: H, max_bytes: usize) -> Self
    where
        H: Handler<(M, UserSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::max(max_bytes))),
        }
    }

    /// A form only an admin may send. The handler's first argument must be an
    /// [`AdminSession`], and it takes one more argument after it (the form).
    pub fn admin_post_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, AdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self.router.route(path, post(handler)),
        }
    }

    /// A form with a file in it that only an admin may send (uploading a
    /// website). Like [`Routes::admin_post_with`], but the request may be up
    /// to `max_bytes` long instead of the usual small limit for forms.
    pub fn admin_upload_with<H, M, T>(self, path: &str, handler: H, max_bytes: usize) -> Self
    where
        H: Handler<(M, AdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::max(max_bytes))),
        }
    }

    /// An admin form that sends a website: no size limit (2026-11-13).
    /// The file is written to disk as it arrives ([`super::UploadedSite`]),
    /// so a big one costs disk, not memory.
    pub fn admin_site_upload_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, AdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::disable())),
        }
    }

    /// A page for anyone who has fully logged in.
    pub fn member_get<H, M>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, UserSession), S>,
        M: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// Like [`Routes::member_get`], for a handler that takes one more argument
    /// after the session.
    pub fn member_get_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, UserSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// An admin page. The handler's first argument must be an [`AdminSession`].
    pub fn admin_get<H, M>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, AdminSession), S>,
        M: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// Like [`Routes::admin_get`], for a handler that takes one more argument
    /// after the session.
    pub fn admin_get_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, AdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// A page that puts Bottleship on the internet (connecting a proxy, adding a
    /// domain, the login gate for other apps). The handler's first argument
    /// must be a [`TwoStepAdminSession`], so an admin who logged in with only
    /// a password can't open it.
    pub fn two_step_admin_get<H, M>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, TwoStepAdminSession), S>,
        M: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// Like [`Routes::two_step_admin_get`], for a handler that takes one more
    /// argument after the session.
    pub fn two_step_admin_get_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, TwoStepAdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self.router.route(path, get(handler)),
        }
    }

    /// [`Routes::two_step_admin_post_with`] with its own body limit, larger
    /// than the usual form's.
    pub fn two_step_admin_post_limited<H, M, T>(self, path: &str, handler: H, max: usize) -> Self
    where
        H: Handler<(M, TwoStepAdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::max(max))),
        }
    }

    /// A form that puts Bottleship on the internet, or takes it off. Like
    /// [`Routes::two_step_admin_get_with`]: the handler's first argument must
    /// be a [`TwoStepAdminSession`], and it takes one more (the form).
    pub fn two_step_admin_post_with<H, M, T>(self, path: &str, handler: H) -> Self
    where
        H: Handler<(M, TwoStepAdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self.router.route(path, post(handler)),
        }
    }

    /// A form with a file in it for an admin signed in with two-factor
    /// (adding a plugin). Like [`Routes::two_step_admin_post_with`], with
    /// [`Routes::admin_upload_with`]'s size limit.
    pub fn two_step_admin_upload_with<H, M, T>(
        self,
        path: &str,
        handler: H,
        max_bytes: usize,
    ) -> Self
    where
        H: Handler<(M, TwoStepAdminSession, T), S>,
        M: 'static,
        T: 'static,
    {
        Self {
            router: self
                .router
                .route(path, post(handler).layer(DefaultBodyLimit::max(max_bytes))),
        }
    }

    /// Hands the finished routes to the server, with what the handlers share.
    pub fn with_state(self, state: S) -> Router {
        self.router.with_state(state)
    }
}

impl Routes<()> {
    /// For routes that share nothing.
    pub fn into_router(self) -> Router {
        self.router
    }
}
