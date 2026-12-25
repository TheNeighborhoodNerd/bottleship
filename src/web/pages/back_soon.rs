//! The "Back soon" page: what visitors to Bottleship's own pages see while the
//! whole site is in maintenance (roadmap step 22, f16). Status 503, with
//! `Retry-After` when the admin said when it should be back.

use axum::http::StatusCode;
use axum::response::Response;
use maud::html;

use crate::maintenance::Notice;
use crate::web::clock::Moment;
use crate::web::pages::common::with_status;
use crate::web::running::retry_after_header;
use crate::web::text::Text;
use crate::web::ui::{Ui, page};

pub fn show(ui: &Ui, notice: &Notice, now: i64) -> Response {
    let until = notice
        .until
        .map(|until| Moment::in_zone(until, &ui.time_zone));
    let main = html! {
        h1 { (ui.t(Text::BackSoonTitle)) }
        @if notice.message.is_empty() {
            p role="status" { (ui.t(Text::BackSoonDefault)) }
        } @else {
            p role="status" { (notice.message) }
        }
        @if let Some(until) = until {
            p { (ui.t_with(Text::BackSoonUntil, &until.shown)) }
        }
    };
    let mut response = with_status(
        StatusCode::SERVICE_UNAVAILABLE,
        page(ui, Text::BackSoonTitle, false, main),
    );
    retry_after_header(&mut response, notice.until, now);
    response
}
