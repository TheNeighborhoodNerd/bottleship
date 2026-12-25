//! Settings → Integrations → Make your own: an app that answers with JSON,
//! described on a form (the custom API). The form is turned into an ordinary
//! integration file by `integrations::custom`; the address and the key come
//! from an app connection like any other app's.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, AuthError, Event, TwoStepAdminSession, record_admin_change};
use crate::integrations::custom::{self, How, MOST_VALUES, SignIn, Spec, Value1, Why};
use crate::web::pages::common::{
    ADMIN_CONNECTIONS, ADMIN_CUSTOM_API, ADMIN_CUSTOM_API_REMOVE, answer, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    Choice, InputKind, NoticeKind, PageHead, Problem, TextField, choices, danger_button,
    hidden_field, notice, page, page_head, problem_list, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// The form names of each value row (a form has no way to repeat a name
/// without a script, and this page works without one).
const LABELS: [&str; MOST_VALUES_SHOWN] =
    ["label0", "label1", "label2", "label3", "label4", "label5"];
const PATHS: [&str; MOST_VALUES_SHOWN] = ["path0", "path1", "path2", "path3", "path4", "path5"];
const HOWS: [&str; MOST_VALUES_SHOWN] = ["how0", "how1", "how2", "how3", "how4", "how5"];
/// Rows on the form (the file allows [`MOST_VALUES`]).
const MOST_VALUES_SHOWN: usize = 6;
const _: () = assert!(MOST_VALUES_SHOWN <= MOST_VALUES);

fn how_words(how: How) -> Text {
    match how {
        How::Text => Text::CustomHowText,
        How::Decimal => Text::CustomHowDecimal,
        How::Whole => Text::CustomHowWhole,
        How::Thousands => Text::CustomHowThousands,
        How::Size => Text::CustomHowSize,
        How::Duration => Text::CustomHowDuration,
    }
}

fn why_words(why: Why) -> (&'static str, Text) {
    match why {
        Why::Name => ("name", Text::CustomWhyName),
        Why::Path => ("path", Text::CustomWhyPath),
        Why::Rows => ("rows", Text::CustomWhyRows),
        Why::SignInName => ("sign_in_name", Text::CustomWhySignInName),
        Why::NoValues | Why::TooManyValues => ("label0", Text::CustomWhyNoValues),
        Why::Label => ("label0", Text::CustomWhyLabel),
        Why::ValuePath => ("path0", Text::CustomWhyValuePath),
        Why::Every => ("every", Text::CustomWhyEvery),
        Why::Review => ("path", Text::CustomWhyReview),
        Why::TooMany => ("name", Text::CustomWhyTooMany),
    }
}

/// What was typed, kept to show again beside a problem.
#[derive(Default)]
struct Typed {
    name: String,
    sign_in: String,
    sign_in_name: String,
    path: String,
    rows: String,
    values: Vec<(String, String, String)>,
    every: String,
}

fn typed_from(answers: &crate::web::form::FormAnswers) -> Typed {
    Typed {
        name: answer(answers, "name").trim().to_string(),
        sign_in: answer(answers, "sign_in").to_string(),
        sign_in_name: answer(answers, "sign_in_name").trim().to_string(),
        path: answer(answers, "path").trim().to_string(),
        rows: answer(answers, "rows").trim().to_string(),
        values: (0..MOST_VALUES_SHOWN)
            .map(|at| {
                (
                    answer(answers, LABELS[at]).trim().to_string(),
                    answer(answers, PATHS[at]).trim().to_string(),
                    answer(answers, HOWS[at]).to_string(),
                )
            })
            .collect(),
        every: answer(answers, "every").trim().to_string(),
    }
}

/// The form as a [`Spec`]: rows with neither label nor path are skipped.
fn spec_from(typed: &Typed) -> Result<Spec, Why> {
    let every = if typed.every.is_empty() {
        None
    } else {
        Some(typed.every.parse::<u64>().map_err(|_| Why::Every)?)
    };
    Ok(Spec {
        name: typed.name.clone(),
        sign_in: SignIn::from_key(&typed.sign_in),
        sign_in_name: typed.sign_in_name.clone(),
        path: typed.path.clone(),
        rows: typed.rows.clone(),
        values: typed
            .values
            .iter()
            .filter(|(label, path, _)| !(label.is_empty() && path.is_empty()))
            .map(|(label, path, how)| Value1 {
                label: label.clone(),
                path: path.clone(),
                how: How::from_key(how),
            })
            .collect(),
        every,
    })
}

fn how_select(ui: &crate::web::ui::Ui, name: &'static str, chosen: &str) -> Markup {
    let chosen = How::from_key(chosen);
    html! {
        select.text-input name=(name) aria-label=(ui.t(Text::CustomValueHow)) {
            @for how in How::ALL {
                option value=(how.key()) selected[how == chosen] { (ui.t(how_words(how))) }
            }
        }
    }
}

fn form(ui: &crate::web::ui::Ui, typed: &Typed, problem: Option<Why>) -> Markup {
    let shown = |field: &'static str| {
        problem.and_then(|why| {
            let (at, text) = why_words(why);
            (at == field).then_some(text)
        })
    };
    let sign_in = if typed.sign_in.is_empty() {
        "none"
    } else {
        typed.sign_in.as_str()
    };
    html! {
        form method="post" action=(ADMIN_CUSTOM_API) {
            (text_field(ui, &TextField {
                name: "name", label: Text::CustomName, hint: Some(Text::CustomNameHint),
                value: &typed.name, problem: shown("name"), autocomplete: "off", input: InputKind::Text,
            }))
            (choices(ui, "sign_in", Text::CustomSignInLegend, &[
                Choice { value: "none", label: Text::CustomSignInNone },
                Choice { value: "bearer", label: Text::CustomSignInBearer },
                Choice { value: "basic", label: Text::CustomSignInBasic },
                Choice { value: "header", label: Text::CustomSignInHeader },
                Choice { value: "query", label: Text::CustomSignInQuery },
            ], sign_in))
            (text_field(ui, &TextField {
                name: "sign_in_name", label: Text::CustomSignInName, hint: Some(Text::CustomSignInNameHint),
                value: &typed.sign_in_name, problem: shown("sign_in_name"), autocomplete: "off", input: InputKind::Code,
            }))
            (text_field(ui, &TextField {
                name: "path", label: Text::CustomPath, hint: Some(Text::CustomPathHint),
                value: &typed.path, problem: shown("path"), autocomplete: "off", input: InputKind::Code,
            }))
            (text_field(ui, &TextField {
                name: "rows", label: Text::CustomRows, hint: Some(Text::CustomRowsHint),
                value: &typed.rows, problem: shown("rows"), autocomplete: "off", input: InputKind::Code,
            }))
            fieldset.field {
                legend.label { (ui.t(Text::CustomValuesHeading)) }
                p.hint { (ui.t(Text::CustomValuesHint)) }
                @for at in 0..MOST_VALUES_SHOWN {
                    @let row = typed.values.get(at).cloned().unwrap_or_default();
                    div.custom-value-row {
                        (text_field(ui, &TextField {
                            name: LABELS[at], label: Text::CustomValueLabel, hint: None,
                            value: &row.0, problem: shown(LABELS[at]), autocomplete: "off", input: InputKind::Text,
                        }))
                        (text_field(ui, &TextField {
                            name: PATHS[at], label: Text::CustomValuePath, hint: None,
                            value: &row.1, problem: shown(PATHS[at]), autocomplete: "off", input: InputKind::Code,
                        }))
                        div.field {
                            label.label for=(HOWS[at]) { (ui.t(Text::CustomValueHow)) }
                            (how_select(ui, HOWS[at], &row.2))
                        }
                    }
                }
            }
            (text_field(ui, &TextField {
                name: "every", label: Text::CustomEvery, hint: Some(Text::CustomEveryHint),
                value: &typed.every, problem: shown("every"), autocomplete: "off", input: InputKind::Digits,
            }))
            (submit_button(ui, Text::CustomSave))
        }
    }
}

async fn render(
    context: &Context,
    typed: &Typed,
    problem: Option<Why>,
    notice_kind: Option<(NoticeKind, Text)>,
) -> Response {
    let kept = match context.state.db.read(custom::all).await {
        Err(error) => return server_error(AuthError::Db(error)),
        Ok(kept) => kept,
    };
    let ui = crate::web::ui::Ui::current();
    let problems: Vec<Problem> = problem
        .map(|why| {
            let (field, text) = why_words(why);
            Problem { field, text }
        })
        .into_iter()
        .collect();
    let main = html! {
        (page_head(&ui, &ui.t(Text::CustomTitle), PageHead::lead(ui.t(Text::CustomLead))))
        ul.custom-links {
            li { a href=(ADMIN_CONNECTIONS) { (ui.t(Text::AdminConnectionsLink)) } }
        }
        @if let Some((kind, text)) = notice_kind {
            (notice(&ui, kind, text))
        }
        (problem_list(&ui, &problems))
        @if !kept.is_empty() {
            section.card aria-labelledby="custom-yours" {
                h2 #custom-yours { (ui.t(Text::CustomYoursHeading)) }
                ul.custom-list {
                    @for one in &kept {
                        li {
                            strong { (one.name) } (' ') code { (one.key) }
                            form method="post" action=(ADMIN_CUSTOM_API_REMOVE) {
                                (hidden_field("key", &one.key))
                                (danger_button(&ui, Text::CustomRemoveButton))
                            }
                        }
                    }
                }
            }
        }
        (form(&ui, typed, problem))
    };
    page(&ui, Text::CustomTitle, !problems.is_empty(), main)
}

/// `GET /admin/integrations/custom`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    let message = match context.query.get("notice") {
        Some("made") => Some((NoticeKind::Done, Text::CustomMade)),
        Some("removed") => Some((NoticeKind::Done, Text::CustomRemoved)),
        Some("in_use") => Some((NoticeKind::Important, Text::CustomInUse)),
        _ => None,
    };
    render(&context, &Typed::default(), None, message).await
}

/// `POST /admin/integrations/custom`: make one.
pub async fn make(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let typed = typed_from(&answers);
    let spec = match spec_from(&typed) {
        Ok(spec) => spec,
        Err(why) => return render(&context, &typed, Some(why), None).await,
    };
    let admin = who.as_admin();
    let from = context.from;
    let at = now();
    let made = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let made = custom::add(&transaction, &spec, at)?;
            if let Ok(key) = &made {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    &["integration:", key.as_str()].concat(),
                    Some(("", "made")),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(made)
        })
        .await;
    match made {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(Err(why)) => render(&context, &typed, Some(why), None).await,
        Ok(Ok(_)) => redirect(&[ADMIN_CUSTOM_API, "?notice=made"].concat()),
    }
}

/// `POST /admin/integrations/custom/remove`.
pub async fn remove(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let key = answer(&answers, "key").to_string();
    let admin = who.as_admin();
    let from = context.from;
    let at = now();
    let gone = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let gone = custom::remove(&transaction, &key)?;
            if gone {
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    &["integration:", key.as_str()].concat(),
                    Some(("made", "removed")),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(gone)
        })
        .await;
    match gone {
        Err(error) => server_error(AuthError::Db(error)),
        Ok(true) => redirect(&[ADMIN_CUSTOM_API, "?notice=removed"].concat()),
        Ok(false) => redirect(&[ADMIN_CUSTOM_API, "?notice=in_use"].concat()),
    }
}
