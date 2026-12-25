//! What a Ghostship page says when it is opened by its address (an old
//! bookmark) while no paired machine gives it (stage 3): how to pair, not
//! "not found". The menus leave these pages out until then.

use axum::response::Response;
use maud::html;

use crate::machines::reach;
use crate::web::Context;
use crate::web::pages::common::{ADMIN_MACHINES, server_error};
use crate::web::text::Text;
use crate::web::ui::{Ui, page};

/// The short page: what is missing and the one next step. `paired`: a
/// machine is paired but none allows what the page needs.
pub fn page_for_pairing(paired: bool) -> Response {
    let ui = Ui::current();
    let (title, body, button, link) = if paired {
        (
            Text::PairFirstNotAllowedTitle,
            Text::PairFirstNotAllowedBody,
            Text::PairFirstNotAllowedButton,
            ADMIN_MACHINES.to_string(),
        )
    } else {
        (
            Text::PairFirstTitle,
            Text::PairFirstBody,
            Text::PairFirstButton,
            [ADMIN_MACHINES, "#add"].concat(),
        )
    };
    let main = html! {
        h1 { (ui.t(title)) }
        p { (ui.t(body)) }
        p { a.button href=(link) { (ui.t(button)) } }
    };
    page(&ui, title, false, main)
}

/// For a page only a paired machine's Ghostship fills: `None` to go on when
/// a machine is paired (and, with `word`, a paired machine allows it);
/// otherwise the pairing page. Called after the admin check, so members
/// still get the plain "not found".
pub async fn needs(context: &Context, word: Option<&'static str>) -> Option<Response> {
    match context.state.db.read(reach::read).await {
        Err(error) => Some(server_error(crate::auth::AuthError::Db(error))),
        Ok(reach) if reach.paired && word.is_none_or(|word| reach.allows(word)) => None,
        Ok(reach) => Some(page_for_pairing(reach.paired)),
    }
}
