//! The building-blocks sample page (roadmap step 3).
//!
//! Shows every block in use, including a form that finds problems, so the
//! whole set can be tried with a keyboard, a screen reader, large text and
//! reduced motion. It saves nothing: the form is sent back to this same page
//! and only checked.

use axum::http::Uri;
use axum::response::Response;
use maud::html;

use crate::web::form::FormAnswers;
use crate::web::text::Text;
use crate::web::ui::{
    Choice, InputKind, NoticeKind, Problem, TextField, Ui, choices, notice, page, problem_list,
    submit_button, text_field,
};

pub const PATH: &str = "/building-blocks";

const SITE_NAME_MAX: usize = 60;
const DESCRIPTION_MAX: usize = 160;

const COLOURS: [Choice; 3] = [
    Choice {
        value: "device",
        label: Text::ColourDevice,
    },
    Choice {
        value: "light",
        label: Text::ColourLight,
    },
    Choice {
        value: "dark",
        label: Text::ColourDark,
    },
];

pub async fn show(uri: Uri) -> Response {
    let ui = Ui::current();
    let answers = FormAnswers::parse(uri.query().unwrap_or(""));

    // The form includes `check`, so its presence means "the form was sent".
    let checking = answers.get("check").is_some();
    let site_name = answers.get("site_name").unwrap_or("");
    let description = answers.get("description").unwrap_or("");
    let colours = answers
        .get("colours")
        .filter(|picked| COLOURS.iter().any(|choice| choice.value == *picked))
        .unwrap_or("device");

    let site_name_problem = checking.then(|| site_name_problem(site_name)).flatten();
    let description_problem = (checking && description.chars().count() > DESCRIPTION_MAX)
        .then_some(Text::DescriptionTooLong {
            max: DESCRIPTION_MAX,
        });

    let problems: Vec<Problem> = [
        site_name_problem.map(|text| Problem {
            field: "site_name",
            text,
        }),
        description_problem.map(|text| Problem {
            field: "description",
            text,
        }),
    ]
    .into_iter()
    .flatten()
    .collect();

    let main = html! {
        (problem_list(&ui, &problems))
        @if checking && problems.is_empty() {
            (notice(&ui, NoticeKind::Done, Text::SampleAllGood))
        }
        h1 { (ui.t(Text::SampleTitle)) }
        p { (ui.t(Text::SampleIntro)) }
        (notice(&ui, NoticeKind::Important, Text::SampleNotSaved))

        // `novalidate` turns off the browser's own pop-up messages, which
        // many screen readers miss and which can't be translated with the
        // page. The page's own problem list does that job instead.
        form method="get" action=(PATH) novalidate {
            input type="hidden" name="check" value="1";
            (text_field(&ui, &TextField {
                name: "site_name",
                label: Text::SiteNameLabel,
                hint: Some(Text::SiteNameHint { max: SITE_NAME_MAX }),
                value: site_name,
                problem: site_name_problem,
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (text_field(&ui, &TextField {
                name: "description",
                label: Text::DescriptionLabel,
                hint: Some(Text::DescriptionHint { max: DESCRIPTION_MAX }),
                value: description,
                problem: description_problem,
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (choices(&ui, "colours", Text::ColourLegend, &COLOURS, colours))
            (submit_button(&ui, Text::CheckButton))
        }
    };

    page(&ui, Text::SampleTitle, !problems.is_empty(), main)
}

/// Spaces alone don't count as a name. Length is counted in characters, so
/// "été" is 3, not the 5 bytes it takes to store.
fn site_name_problem(site_name: &str) -> Option<Text> {
    if site_name.trim().is_empty() {
        Some(Text::SiteNameMissing)
    } else if site_name.chars().count() > SITE_NAME_MAX {
        Some(Text::SiteNameTooLong { max: SITE_NAME_MAX })
    } else {
        None
    }
}
