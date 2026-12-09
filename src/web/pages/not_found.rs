//! Bottleship's "page not found" (roadmap step 21, f29): what answers an address
//! Bottleship has no page for.
//!
//! First a redirect, if an admin made one for this path (it only fills gaps,
//! so it can't cover a real page or one of Bottleship's own routes). Then the page
//! the admin chose in Settings, if it is still open to everyone. Otherwise
//! Bottleship's own page, in the site's theme, with a way back to the start.

use axum::http::{Method, StatusCode, Uri};
use axum::response::Response;
use maud::html;

use crate::access::Viewer;
use crate::redirects::Place;
use crate::web::Context;
use crate::web::hosted::redirect_answer;
use crate::web::pages::common::{HOME, server_error, with_status};
use crate::web::pages::site_pages::draw_plain;
use crate::web::text::Text;
use crate::web::ui::{Ui, page};

/// Whatever no route answers.
pub async fn show(context: Context, method: Method, uri: Uri) -> Response {
    if method == Method::GET || method == Method::HEAD {
        match context
            .state
            .redirects()
            .find(Place::Bottleship, uri.path())
            .await
        {
            Err(error) => return server_error(error),
            Ok(Some(target)) => return redirect_answer(&target),
            Ok(None) => {}
        }
    }
    missing(&context).await
}

/// Bottleship's "not found" answer, status 404: the admin's chosen page or Bottleship's
/// own.
pub async fn missing(context: &Context) -> Response {
    let chosen = match context.state.auth.not_found_page().await {
        Err(error) => return server_error(error),
        Ok(chosen) => chosen,
    };
    if let Some(id) = chosen {
        // Asked as a stranger: only a page open to everyone is ever shown.
        match context
            .state
            .pages()
            .by_id(&Viewer::Anonymous, crate::content::PageId::new(id))
            .await
        {
            Err(error) => return server_error(error),
            Ok(Some(found)) => {
                return with_status(StatusCode::NOT_FOUND, draw_plain(context, &found).await);
            }
            Ok(None) => {}
        }
    }
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::NotFoundTitle)) }
        p { (ui.t(Text::NotFoundBody)) }
        p { a href=(HOME) { (ui.t(Text::BackToStart)) } }
    };
    with_status(
        StatusCode::NOT_FOUND,
        page(&ui, Text::NotFoundTitle, false, main),
    )
}
