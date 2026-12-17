//! The order cell of a settings list (2026-12-14): a handle to hold and drag
//! the row up or down, and small arrow buttons that do the same one step at
//! a time, for the keyboard and without JavaScript.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::order::Step;
use crate::web::form::FormAnswers;
use crate::web::pages::common::{answer, redirect};
use crate::web::shell::icon;
use crate::web::text::Text;
use crate::web::ui::{Ui, hidden_field};

/// One row's place in its list.
pub struct Place<'a> {
    /// Where the move is posted.
    pub action: &'a str,
    pub id: &'a str,
    /// Anything else the form has to say, as name and value.
    pub also: Option<(&'static str, &'a str)>,
    /// What the row is called, for screen readers.
    pub name: &'a str,
    pub first: bool,
    pub last: bool,
}

/// The heading over the order cells.
pub fn heading(ui: &Ui) -> Markup {
    html! { th.order-cell scope="col" { span.visually-hidden { (ui.t(Text::ColumnOrder)) } } }
}

/// The cell itself. The handle stays hidden until the script is there to
/// answer it; the arrows always work.
pub fn cell(ui: &Ui, place: &Place<'_>) -> Markup {
    let arrow = |way: &'static str, picture: &'static str, text: Text, off: bool| {
        html! {
            button.icon-button type="submit" name="direction" value=(way) title=(ui.t(text))
                aria-label={ (ui.t(text)) (' ') (ui.t(Text::ForName)) (' ') (place.name) } disabled[off] { (icon(picture)) }
        }
    };
    html! {
        td.order-cell {
            form.order-form method="post" action=(place.action) data-name=(place.name) {
                (hidden_field("id", place.id))
                @if let Some((name, value)) = place.also { (hidden_field(name, value)) }
                span.order-grip hidden title=(ui.t(Text::OrderGripTitle)) aria-hidden="true" { (icon("grip-vertical")) }
                (arrow("up", "arrow-up", Text::MoveUpButton, place.first))
                (arrow("down", "arrow-down", Text::MoveDownButton, place.last))
            }
        }
    }
}

/// The script, and the line that tells screen readers what moved.
pub fn script(ui: &Ui) -> Markup {
    html! {
        p.visually-hidden aria-live="polite" data-order-said
            data-moved=(ui.t(Text::OrderMoved)) data-failed=(ui.t(Text::OrderFailed)) {}
        script src=(crate::web::assets::ROW_ORDER_SCRIPT_PATH) defer {}
    }
}

/// The move a posted form asks for.
pub fn step(answers: &FormAnswers) -> Option<Step> {
    Step::from_form(answer(answers, "direction"), answer(answers, "place"))
}

/// After a move: the script (which sends a place) only needs to know that it
/// was saved, a plain form goes back to the list.
pub fn saved(answers: &FormAnswers, list: &str) -> Response {
    if answer(answers, "place").is_empty() {
        redirect(list)
    } else {
        StatusCode::NO_CONTENT.into_response()
    }
}
