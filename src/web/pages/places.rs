//! "Your devices and places" (privacy decision 9): where sign-ins to an
//! account came from, for the person themselves (`/account/places`) and for
//! an admin looking at one account. Plain tables with column headings, so
//! they work without a script and on a small screen.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, UserSession};
use crate::privacy::places::{self, Place};
use crate::web::Context;
use crate::web::clock::Moment;
use crate::web::pages::common::{ACCOUNT, ADMIN_USERS, redirect, server_error};
use crate::web::text::Text;
use crate::web::ui::{Ui, page};

/// The table, or "Nothing kept yet."
pub fn table(ui: &Ui, rows: &[Place]) -> Markup {
    html! {
        @if rows.is_empty() {
            p { (ui.t(Text::AccountPlacesNone)) }
        } @else {
            div.table-scroll {
                table.places {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::PlacesWhen)) }
                            th scope="col" { (ui.t(Text::PlacesAddress)) }
                            th scope="col" { (ui.t(Text::PlacesDevice)) }
                            th scope="col" { (ui.t(Text::PlacesApp)) }
                            th scope="col" { (ui.t(Text::PlacesCountry)) }
                        }
                    }
                    tbody {
                        @for row in rows {
                            tr {
                                td { (Moment::in_zone(row.at, &jiff::tz::TimeZone::UTC).shown) }
                                @for kept in [&row.address, &row.device, &row.app] {
                                    td.places-kept {
                                        @if let Some(text) = kept { (text) } @else { span.hint { (ui.t(Text::PlacesBlanked)) } }
                                    }
                                }
                                td { (row.country.as_deref().map(country_name).unwrap_or_default()) }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn country_name(code: &str) -> String {
    crate::visits::country::label(code)
}

async fn load(
    context: &Context,
    account: i64,
) -> Result<(Vec<Place>, (i64, i64)), crate::auth::AuthError> {
    context
        .state
        .db
        .read(move |db| Ok((places::of(db, account)?, places::limits(db)?)))
        .await
        .map_err(crate::auth::AuthError::Db)
}

/// `GET /account/places`: the person's own rows, and only theirs.
pub async fn mine(who: UserSession, context: Context) -> Response {
    let (rows, (full, place)) = match load(&context, who.account_id().get()).await {
        Ok(found) => found,
        Err(error) => return server_error(error),
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::AccountPlacesHeading)) }
        p { (ui.t(Text::AccountPlacesIntro { full, place })) }
        (table(&ui, &rows))
        p { a href=(ACCOUNT) { (ui.t(Text::AccountPlacesBack)) } }
    };
    page(&ui, Text::AccountPlacesHeading, false, main)
}

/// `GET /admin/users/places?id=7`: an admin looks at one account's rows.
pub async fn of_one(who: AdminSession, context: Context) -> Response {
    let Some(id) = context
        .query
        .get("id")
        .and_then(|id| id.parse::<i64>().ok())
        .map(crate::auth::AccountId::new)
    else {
        return redirect("/admin/users?notice=gone");
    };
    let account = match context.state.auth.account(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect("/admin/users?notice=gone"),
        Ok(Some(account)) => account,
    };
    let (rows, (full, place)) = match load(&context, id.get()).await {
        Ok(found) => found,
        Err(error) => return server_error(error),
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::AdminUserPlacesHeading)) }
        dl {
            dt { (ui.t(Text::ColumnUsername)) }
            dd { (account.username) }
        }
        p { (ui.t(Text::AccountPlacesIntro { full, place })) }
        (table(&ui, &rows))
        p { a href=(crate::visits::map_sign_ins_link(30, Some(id.get()), None)) { (ui.t(Text::MapSeeLink)) } }
        p { a href=(ADMIN_USERS) { (ui.t(Text::BackToUsersLink)) } }
    };
    page(&ui, Text::AdminUserPlacesHeading, false, main)
}
