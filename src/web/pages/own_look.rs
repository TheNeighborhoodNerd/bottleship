//! A person's own look: high contrast, larger text, less motion, their
//! colour set and rows a page. Members set it on their account page, admins
//! in Settings, General. Both draw and read it with what is here.

use axum::http::StatusCode;
use maud::{Markup, html};

use crate::auth::PersonalLook;
use crate::theme::scene::ColourSet;
use crate::web::form::FormAnswers;
use crate::web::text::Text;
use crate::web::ui::Ui;

/// One of the three switches, sent as a `look` value when on.
pub(super) struct Choice {
    pub value: &'static str,
    /// The control's `id`.
    pub id: &'static str,
    pub text: Text,
    /// What it does, said under the name.
    pub hint: Text,
    pub on: bool,
}

/// The three switches as they stand.
pub(super) fn choices(look: &PersonalLook) -> [Choice; 3] {
    [
        Choice {
            value: "high_contrast",
            id: "look-high_contrast",
            text: Text::AccountLookHighContrast,
            hint: Text::AccountLookHighContrastHint,
            on: look.high_contrast,
        },
        Choice {
            value: "larger_text",
            id: "look-larger_text",
            text: Text::AccountLookLargerText,
            hint: Text::AccountLookLargerTextHint,
            on: look.larger_text,
        },
        Choice {
            value: "less_motion",
            id: "look-less_motion",
            text: Text::AccountLookLessMotion,
            hint: Text::AccountLookLessMotionHint,
            on: look.less_motion,
        },
    ]
}

/// The live theme's colour sets as radios, with the same swatches as the Look
/// page and the menu. `own` is the person's choice; `None`: the site's.
pub(super) fn colour_sets(ui: &Ui, sets: &[ColourSet], own: Option<&str>) -> Markup {
    html! {
        div.set-choices {
            div.set-choice {
                input type="radio" id="colour-set-site" name="colour_set" value="site"
                    autocomplete="off" checked[own.is_none()];
                label for="colour-set-site" { span { (ui.t(Text::AccountColourSetSite)) } }
            }
            @for set in sets {
                @let id = format!("colour-set-{}", set.key);
                div.set-choice {
                    input type="radio" id=(id) name="colour_set" value=(set.key)
                        autocomplete="off" checked[own == Some(set.key.as_str())];
                    label for=(id) {
                        (crate::web::shell::set_swatch(set))
                        span { (set.name) }
                    }
                }
            }
        }
    }
}

/// Rows a page in lists. Its hint has the id `rows-hint`.
pub(super) fn rows_select(ui: &Ui, rows: Option<usize>) -> Markup {
    html! {
        select.text-input #rows name="rows" aria-describedby="rows-hint" autocomplete="off" {
            option value="" selected[rows.is_none()] { (ui.t(Text::AccountRowsUsual)) }
            @for size in crate::web::user_table::PAGE_SIZES.into_iter().chain([crate::web::user_table::ALL]) {
                option value=(crate::web::user_table::size_word(size)) selected[rows == Some(size)] {
                    (crate::web::pieces::words::size_label(size))
                }
            }
        }
    }
}

/// The switches and rows a page as a form sent them.
pub(super) fn read(answers: &FormAnswers) -> PersonalLook {
    let ticked = |word: &str| answers.all("look").any(|value| value == word);
    PersonalLook {
        high_contrast: ticked("high_contrast"),
        larger_text: ticked("larger_text"),
        less_motion: ticked("less_motion"),
        // Anything else, the empty choice included, is each list's own.
        rows: answers
            .get("rows")
            .and_then(crate::web::user_table::size_from),
    }
}

/// The colour set a form asked for: `site`, or one of the live theme's own
/// sets. Anything else is an error, so nothing but a known key is stored.
pub(super) fn colour_set_of(wanted: &str) -> Result<Option<String>, StatusCode> {
    match wanted {
        "site" => Ok(None),
        key if Ui::current().sets().iter().any(|set| set.key == key) => Ok(Some(key.to_string())),
        _ => Err(StatusCode::BAD_REQUEST),
    }
}
