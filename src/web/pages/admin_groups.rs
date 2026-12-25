//! Groups in the admin backend (roadmap step 6, f42): the list, adding one,
//! and deleting one after a confirmation page.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{
    AdminSession, GroupId, GroupInfo, GroupNameRefused, MAX_GROUP_NAME_CHARS, NewGroupOutcome,
};
use crate::web::pages::admin::table_box;
use crate::web::pages::common::{
    ADMIN_GROUP_DELETE, ADMIN_GROUPS, answer, problem_for, redirect, server_error,
};
use crate::web::text::Text;
use crate::web::ui::{
    InputKind, NoticeKind, Problem, TextField, Ui, notice, page, problem_list,
    screen_reader_context, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// Where the group pages send people back to: the Groups tab.
pub fn back_to_groups(notice: &str) -> String {
    [ADMIN_GROUPS, "?notice=", notice].concat()
}

/// `GET /admin/users/groups`: the Groups tab of Users.
pub async fn list(who: AdminSession, context: Context) -> Response {
    render(&who, &context, "", &[]).await
}

async fn render(
    who: &AdminSession,
    context: &Context,
    typed_name: &str,
    problems: &[Problem],
) -> Response {
    let groups = match context.state.auth.groups(who).await {
        Err(error) => return server_error(error),
        Ok(groups) => groups,
    };
    let message = match context.query.get("notice") {
        Some("created") => Some((NoticeKind::Done, Text::GroupCreatedNotice)),
        Some("deleted") => Some((NoticeKind::Done, Text::GroupDeletedNotice)),
        Some("start_saved") => Some((NoticeKind::Done, Text::StartPageGroupSavedNotice)),
        Some("gone") => Some((NoticeKind::Important, Text::GroupGoneNotice)),
        _ => None,
    };
    let starts = super::start_page::group_section(context, &groups).await;
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (section(&ui, &groups, typed_name, problems, message))
        (starts)
    };
    page(&ui, Text::GroupsTitle, !problems.is_empty(), main)
}

/// The Groups tab's list, and adding one.
fn section(
    ui: &Ui,
    groups: &[GroupInfo],
    typed_name: &str,
    problems: &[Problem],
    message: Option<(NoticeKind, Text)>,
) -> Markup {
    html! {
        h1 #groups { (ui.t(Text::GroupsTitle)) }
        // The tabs under the page's heading (#201).
        (super::admin_page_access::users_tabs(ui, ADMIN_GROUPS))
        @if let Some((kind, text)) = message {
            (notice(ui, kind, text))
        }
        p { (ui.t(Text::GroupsIntro)) }
        @if groups.is_empty() {
            p { (ui.t(Text::NoGroupsYet)) }
        } @else {
            (table_box("groups", html! {
                table {
                    thead {
                        tr {
                            th scope="col" { (ui.t(Text::ColumnGroupName)) }
                            th scope="col" { (ui.t(Text::ColumnMembers)) }
                            th scope="col" { span.visually-hidden { (ui.t(Text::DeleteGroupButton)) } }
                        }
                    }
                    tbody {
                        @for group in groups {
                            tr {
                                th scope="row" { (group.name) }
                                td { (group.members) }
                                td {
                                    a href=(format!("{}?id={}", ADMIN_GROUP_DELETE, group.id.get())) {
                                        (ui.t(Text::DeleteGroupButton))
                                        (screen_reader_context(ui, Text::DeleteGroupContext, &group.name))
                                    }
                                }
                            }
                        }
                    }
                }
            }))
        }
        h2 { (ui.t(Text::NewGroupHeading)) }
        form method="post" action=(ADMIN_GROUPS) novalidate {
            (text_field(ui, &TextField {
                name: "name",
                label: Text::GroupNameLabel,
                hint: Some(Text::GroupNameHint { max: MAX_GROUP_NAME_CHARS }),
                value: typed_name,
                problem: problem_for(problems, "name"),
                autocomplete: "off",
                input: InputKind::Text,
            }))
            (submit_button(ui, Text::CreateGroupButton))
        }
    }
}

/// `POST /admin/groups`: adds a group.
pub async fn create(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let name = answer(&answers, "name");
    let outcome = context
        .state
        .auth
        .create_group(&who, name, context.from, now())
        .await;
    let text = match outcome {
        Err(error) => return server_error(error),
        Ok(NewGroupOutcome::Created(_)) => return redirect(&back_to_groups("created")),
        Ok(NewGroupOutcome::NameTaken) => Text::GroupNameTaken,
        Ok(NewGroupOutcome::NameRefused(refused)) => match refused {
            GroupNameRefused::Empty => Text::GroupNameMissing,
            GroupNameRefused::TooLong => Text::GroupNameTooLong {
                max: MAX_GROUP_NAME_CHARS,
            },
            GroupNameRefused::BadCharacters => Text::GroupNameBadCharacters,
        },
    };
    let problems = [Problem {
        field: "name",
        text,
    }];
    render(&who, &context, name, &problems).await
}

fn group_id_from(text: &str) -> Option<GroupId> {
    text.parse::<i64>().ok().map(GroupId::new)
}

/// `GET /admin/groups/delete?id=3`: asks first. Deleting is a button on this
/// page, never a link, so nothing can delete a group just by being opened.
pub async fn confirm_delete(who: AdminSession, context: Context) -> Response {
    let Some(id) = context.query.get("id").and_then(group_id_from) else {
        return redirect(&back_to_groups("gone"));
    };
    let group = match context.state.auth.group(&who, id).await {
        Err(error) => return server_error(error),
        Ok(None) => return redirect(&back_to_groups("gone")),
        Ok(Some(group)) => group,
    };
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::DeleteGroupTitle)) }
        dl {
            dt { (ui.t(Text::ColumnGroupName)) }
            dd { (group.name) }
            dt { (ui.t(Text::ColumnMembers)) }
            dd { (group.members) }
        }
        p { (ui.t(Text::DeleteGroupBody)) }
        form method="post" action=(ADMIN_GROUP_DELETE) {
            input type="hidden" name="id" value=(group.id.get());
            (secondary_button(&ui, Text::ConfirmDeleteGroupButton, None))
        }
        p { a href=(ADMIN_GROUPS) { (ui.t(Text::CancelLink)) } }
    };
    page(&ui, Text::DeleteGroupTitle, false, main)
}

/// `POST /admin/groups/delete`.
pub async fn delete(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let Some(id) = group_id_from(answer(&answers, "id")) else {
        return redirect(&back_to_groups("gone"));
    };
    match context
        .state
        .auth
        .delete_group(&who, id, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect(&back_to_groups("deleted")),
        Ok(false) => redirect(&back_to_groups("gone")),
    }
}
