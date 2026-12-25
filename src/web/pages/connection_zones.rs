//! "Alerts for zones" on a Frigate connection's page (0.0.6): the zones
//! Frigate has, to tick. The watching is [`crate::integrations::cameras`].

use axum::response::Response;
use maud::{Markup, html};

use crate::connections::AppConnection;
use crate::integrations::cameras::{self, Zone};
use crate::web::pages::common::{
    ADMIN_ALERTS_PAGE, ADMIN_CONNECTIONS, ADMIN_CONNECTIONS_EDIT, ADMIN_CONNECTIONS_ZONES, answer,
    redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{Checkbox, Ui, grouped_checkboxes, hidden_field, linked, submit_button};
use crate::web::{Context, Posted, now};

/// The zones of `connection`, under its form. Nothing for any other app.
pub(crate) async fn section(context: &Context, ui: &Ui, connection: &AppConnection) -> Markup {
    if connection.kind != cameras::FRIGATE {
        return html! {};
    }
    let id = connection.id;
    let picked = match context
        .state
        .db
        .read(move |db| cameras::picked(db, id))
        .await
    {
        Ok(picked) => picked,
        Err(error) => {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
            Vec::new()
        }
    };
    let asked = cameras::offered(&context.state.db, &context.state.connections(), id, now()).await;
    let problem = asked.as_ref().err().map(crate::widgets::Problem::text);
    // One picked earlier and gone from Frigate stays in the list, to untick.
    let mut zones = asked.unwrap_or_default();
    zones.extend(
        picked
            .iter()
            .filter(|one| !zones.contains(one))
            .cloned()
            .collect::<Vec<_>>(),
    );
    zones.sort();
    let mut groups: Vec<(String, Vec<Checkbox>)> = Vec::new();
    for zone in &zones {
        let item = Checkbox {
            value: zone.value(),
            label: zone.zone.clone(),
            checked: picked.contains(zone),
        };
        match groups.last_mut() {
            Some((camera, boxes)) if *camera == zone.camera => boxes.push(item),
            _ => groups.push((zone.camera.clone(), vec![item])),
        }
    }
    html! {
        h2 #zones { (ui.t(Text::CameraZonesHeading)) }
        p.hint { (ui.t(Text::CameraZonesIntro)) }
        @if let Some(problem) = problem {
            p { (ui.t(Text::CameraZonesUnread)) (' ') (ui.t(problem)) }
        }
        @if !groups.is_empty() || problem.is_none() {
            form method="post" action=(ADMIN_CONNECTIONS_ZONES) {
                (hidden_field("id", &id.to_string()))
                (grouped_checkboxes(ui, "zone", "zone", Text::CameraZonesLegend, &groups, Text::CameraZonesNone))
                @if !groups.is_empty() {
                    (submit_button(ui, Text::CameraZonesSave))
                }
            }
        }
        p.hint { (linked(ui, Text::CameraZonesWhere, ADMIN_ALERTS_PAGE)) }
    }
}

/// `POST /admin/connections/zones`.
pub async fn save(who: crate::auth::TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = answer(&answers, "id").parse::<i64>().ok() else {
        return redirect(ADMIN_CONNECTIONS);
    };
    let found = match context.state.connections().get(id).await {
        Err(error) => return server_error(error),
        Ok(found) => found,
    };
    let Some(found) = found.filter(|one| one.kind == cameras::FRIGATE) else {
        return redirect(ADMIN_CONNECTIONS);
    };
    let mut zones: Vec<Zone> = answers.all("zone").filter_map(Zone::from_value).collect();
    zones.sort();
    zones.dedup();
    zones.truncate(cameras::MOST_PICKED);
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let saved = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if cameras::pick(&transaction, id, &zones)? {
                crate::auth::record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    crate::auth::Event::SettingChanged,
                    cameras::CHANGED,
                    Some((&found.name, &found.name)),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match saved {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(
            &[
                ADMIN_CONNECTIONS_EDIT,
                "?id=",
                &id.to_string(),
                "&notice=zones#zones",
            ]
            .concat(),
        ),
    }
}
