//! Settings → Integrations (step 31, `s52`): the app integrations Bottleship
//! has, where each comes from (built in, or a plugin that replaces a built-in
//! one), and an on/off switch for the built-in ones.

use axum::response::Response;
use maud::html;

use crate::auth::{AdminSession, Event, TwoStepAdminSession, record_admin_change};
use crate::integrations::registry::{self, Source};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_INTEGRATIONS, ADMIN_INTEGRATIONS_SWITCH, answer, is_owner, owner_only, redirect,
    server_error,
};
use crate::web::text::Text;
use crate::web::ui::{NoticeKind, Ui, hidden_field, notice, page, secondary_button};
use crate::web::{Context, Posted, now};

/// `GET /admin/integrations`.
pub async fn show(who: AdminSession, context: Context) -> Response {
    // Which integrations run decides what the Admin's app keys are used
    // for: switching them is the Admin's (#207).
    let owner = is_owner(&context, who.account_id()).await;
    let list = match registry::list(&context.state.db).await {
        Err(error) => return server_error(error),
        Ok(list) => list,
    };
    let (built_in, from_plugins): (Vec<_>, Vec<_>) =
        list.iter().partition(|item| item.source == Source::BuiltIn);
    let switched_off = built_in.iter().filter(|item| !item.on).count();
    let ui = Ui::current();
    let message = match context.query.get("notice") {
        Some("switched") => Some((NoticeKind::Done, Text::IntegrationSwitched)),
        Some("owner_only") => Some((NoticeKind::Important, Text::OwnerOnlyNotice)),
        _ => None,
    };
    let main = html! {
        (crate::web::ui::page_head(&ui, &ui.t(Text::AppsTitle), crate::web::ui::PageHead::lead(ui.t(Text::IntegrationsIntro)).more(ui.t(Text::IntegrationsIntroMore)).id("integrations-heading")))
        (crate::web::pages::admin_connections::apps_tabs(&ui, ADMIN_INTEGRATIONS))
        @if let Some((kind, message)) = message {
            (notice(&ui, kind, message))
        }
        @if !owner {
            p.hint { (ui.t(Text::OwnerOnlyHint)) }
        }
        // Plugins' integrations first and open; the 45 built-in ones folded,
        // with how many are switched off (#201: 46 tall rows before).
        @if !from_plugins.is_empty() {
            h2 #plugin-integrations-heading { (ui.t(Text::IntegrationsFromPluginsHeading)) }
            (integrations_table(&ui, "plugin-integrations-heading", &from_plugins, owner))
        }
        // Open when it is the only list, and again after a switch, so the
        // row just changed is in view.
        details.card.built-in-integrations open[from_plugins.is_empty() || context.query.get("notice") == Some("switched")] {
            summary #built-in-integrations-heading {
                (ui.t(Text::IntegrationsBuiltInSummary {
                    count: i64::try_from(built_in.len()).unwrap_or(i64::MAX),
                    off: i64::try_from(switched_off).unwrap_or(i64::MAX),
                }))
            }
            (integrations_table(&ui, "built-in-integrations-heading", &built_in, owner))
        }
        p.hint { (crate::web::ui::linked(&ui, Text::CustomLink, crate::web::pages::common::ADMIN_CUSTOM_API)) }
        p.hint { (crate::web::ui::linked(&ui, Text::IntegrationsPluginHint, crate::web::pages::common::ADMIN_PLUGINS)) }
    };
    page(&ui, Text::AppsTitle, false, main)
}

/// One list of integrations: app, version and where it comes from (the
/// last two not on phones), and its state with the switch on one line.
fn integrations_table(
    ui: &Ui,
    labelled_by: &str,
    items: &[&registry::Available],
    owner: bool,
) -> maud::Markup {
    html! {
        (table_box(labelled_by, html! {
            table.slim {
                thead { tr {
                    th scope="col" { (ui.t(Text::IntegrationAppColumn)) }
                    th.wide-only scope="col" { (ui.t(Text::IntegrationVersionColumn)) }
                    th.wide-only scope="col" { (ui.t(Text::IntegrationFromColumn)) }
                    th scope="col" { (ui.t(Text::IntegrationStateColumn)) }
                } }
                tbody {
                    @for item in items {
                        tr {
                            th scope="row" { (item.integration.name) }
                            td.wide-only { (item.integration.version) }
                            td.wide-only {
                                @match &item.source {
                                    Source::BuiltIn => (ui.t(Text::IntegrationBuiltIn)),
                                    Source::Custom => (ui.t(Text::IntegrationMadeHere)),
                                    Source::Plugin(plugin) => {
                                        (ui.t(Text::IntegrationFromPlugin)) (' ') code { (plugin) }
                                    }
                                }
                            }
                            td {
                                div.row-tools {
                                    span { (ui.t(if item.on { Text::IntegrationOn } else { Text::IntegrationOff })) }
                                    @if owner && item.source == Source::BuiltIn {
                                        form method="post" action=(ADMIN_INTEGRATIONS_SWITCH) {
                                            (hidden_field("key", &item.integration.key))
                                            (hidden_field("on", if item.on { "0" } else { "1" }))
                                            (secondary_button(ui,
                                                if item.on { Text::IntegrationSwitchOff } else { Text::IntegrationSwitchOn },
                                                Some((Text::ForName, &item.integration.name))))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }))
    }
}

/// `POST /admin/integrations/switch`: a built-in integration on or off.
pub async fn switch(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    if !is_owner(&context, who.account_id()).await {
        return owner_only(ADMIN_INTEGRATIONS);
    }
    let key = answer(&answers, "key").to_string();
    let on = answer(&answers, "on") == "1";
    let admin = who.as_admin();
    let from = context.from;
    let at = now();
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let switched = registry::set_switch(&transaction, &key, on, at)?;
            if switched {
                let words = |on: bool| if on { "on" } else { "off" };
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    &["integration:", key.as_str()].concat(),
                    Some((words(!on), words(on))),
                    from,
                )?;
            }
            transaction.commit()?;
            Ok(switched)
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(_) => redirect(&[ADMIN_INTEGRATIONS, "?notice=switched"].concat()),
    }
}
