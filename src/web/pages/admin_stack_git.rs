//! Redeploying a stack from Git (containers C4, spec section 11): the
//! section on a stack's page, its forms, the webhook
//! (`POST /hooks/stack/{id}`), the review of a waiting version, and the
//! check that runs on a push, on a schedule or when an admin asks.
//!
//! Only the stack's files are taken from the branch; nothing in the
//! repository is run and images are never built. The first version waits
//! for an admin; later ones deploy on their own with `put_back_on_failure`
//! unless they ask for more power than the approved one, can't be
//! converted, or fail the checks. Each check and deploy is logged as the
//! admin who set the source up; once they are no longer an admin, nothing
//! deploys on its own.

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use ghostship_proto::stacks::{StackFile, StackKind};
use maud::{Markup, html};

use crate::auth::{AccountId, Event, TwoStepAdminSession, record_admin_change};
use crate::events::EventKind;
use crate::gitpublish::{self, HookEvent, HostKind, Repository};
use crate::machines;
use crate::stacks::drafts::{self, Draft, GitVersion};
use crate::stacks::git::{self, Decision, StackGit};
use crate::stacks::review::place_from_query;
use crate::stacks::store::{self, Source};
use crate::stacks::words;
use crate::web::confirm::{Confirmed, HighRisk};
use crate::web::pages::admin_stack::{Loaded, back, load, load_stored, place_fields};
use crate::web::pages::admin_stack_edit::{problem_page, send};
use crate::web::pages::common::{
    ADMIN_STACK_GIT, ADMIN_STACK_GIT_CHECK, ADMIN_STACK_GIT_REMOVE, ADMIN_STACK_GIT_REVIEW,
    ADMIN_STACK_REVIEW, MACHINES, redirect, server_error,
};
use crate::web::pages::machines_stacks::stack_address;
use crate::web::ui::{Ui, page_titled};
use crate::web::{AppState, Context, Posted, now};

/// One check at a time across all stacks: each holds an archive in memory
/// and asks a machine.
static ONE_AT_A_TIME: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

/// The webhook address for a source.
async fn hook_address(context: &Context, id: i64) -> String {
    let path = format!("/hooks/stack/{id}");
    match super::email_links::full_link(&context.state, &path).await {
        Some(link) => link,
        None => {
            let host = context.host.clone().unwrap_or_default();
            ["http://", host.as_str(), path.as_str()].concat()
        }
    }
}

/// Whether Git is switched on in Optional features (#301): the same switch
/// as publishing sites from Git.
async fn git_on(context: &Context) -> bool {
    matches!(
        crate::features::Features::load(&context.state.db).await,
        Ok(on) if on.git
    )
}

/// Whether this stack may have a Git source at all.
fn allowed_here(loaded: &Loaded) -> bool {
    loaded.can_change() && git::role_ok(loaded.place.role) && loaded.allows("stack_read")
}

fn how_choice(every: Option<i64>, chosen: Option<i64>) -> Markup {
    let value = every.map_or_else(|| "hook".to_string(), |minutes| minutes.to_string());
    let label = every.map_or_else(|| words::GIT_HOW_HOOK.to_string(), words::git_how_every);
    html! { option value=(value) selected[every == chosen] { (label) } }
}

fn setup_form(loaded: &Loaded, source: Option<&StackGit>) -> Markup {
    let kind = source.map_or(HostKind::Forgejo, |source| source.repository.kind);
    let repository = source
        .map(|source| source.repository.shown())
        .unwrap_or_default();
    let branch = source.map_or("main", |source| source.branch.as_str());
    let path = source.map_or("", |source| source.path.as_str());
    let every = source.and_then(|source| source.every_minutes);
    html! {
        form.stack-edit method="post" action=(ADMIN_STACK_GIT) {
            (place_fields(&loaded.machine.id, &loaded.place))
            div.field {
                label for="git-kind" { (words::GIT_KIND_LABEL) }
                select #git-kind name="git_kind" {
                    option value="forgejo" selected[kind == HostKind::Forgejo] { (words::GIT_KIND_FORGEJO) }
                    option value="github" selected[kind == HostKind::GitHub] { (words::GIT_KIND_GITHUB) }
                }
            }
            div.field {
                label for="git-repository" { (words::GIT_REPO_LABEL) }
                p.hint #git-repository-hint { (words::GIT_REPO_HINT) }
                input.text-input #git-repository type="url" name="repository" value=(repository) maxlength="300" required autocomplete="off" spellcheck="false" aria-describedby="git-repository-hint";
            }
            div.field {
                label for="git-branch" { (words::GIT_BRANCH_LABEL) }
                input.text-input #git-branch type="text" name="branch" value=(branch) maxlength="200" required autocomplete="off" spellcheck="false";
            }
            div.field {
                label for="git-path" { (words::GIT_PATH_LABEL) }
                p.hint #git-path-hint { (words::GIT_PATH_HINT) }
                input.text-input #git-path type="text" name="path" value=(path) maxlength="200" autocomplete="off" spellcheck="false" aria-describedby="git-path-hint";
            }
            div.field {
                label for="git-token" { (words::GIT_TOKEN_LABEL) }
                p.hint #git-token-hint { (words::GIT_TOKEN_HINT) }
                input.text-input #git-token type="password" name="read_token" maxlength="200" autocomplete="off" aria-describedby="git-token-hint";
            }
            div.field {
                label for="git-how" { (words::GIT_HOW_LABEL) }
                select #git-how name="how" {
                    (how_choice(None, every))
                    @for minutes in git::EVERY_CHOICES { (how_choice(Some(minutes), every)) }
                }
            }
            div.stack-buttons { button.button type="submit" { (words::GIT_SAVE) } }
        }
    }
}

/// The section on a stack's page: the form, or the source with its last
/// check, a waiting version and the buttons.
pub(crate) async fn section(context: &Context, loaded: &Loaded) -> Markup {
    if !allowed_here(loaded) || !git_on(context).await {
        return html! {};
    }
    let (machine, place) = (loaded.machine.id.clone(), loaded.place.clone());
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(source) = git::of_stack(db, &machine, &place)? else {
                return Ok(None);
            };
            let still = gitpublish::still_admin(db, source.set_by)?;
            Ok::<_, rusqlite::Error>(Some((source, still)))
        })
        .await
        .ok()
        .flatten();
    let at = now();
    html! {
        section.stack-git aria-labelledby="stack-git-heading" {
            h2 #stack-git-heading { (words::GIT_HEADING) }
            p.muted { (words::GIT_INTRO) }
            @if loaded.place.kind == StackKind::Compose {
                p.muted { (words::GIT_DOT_ENV) }
            }
            @match &found {
                None => { (setup_form(loaded, None)) }
                Some((source, still)) => {
                    p { (words::git_from(&source.repository.shown(), &source.branch, &source.path)) }
                    p {
                        (words::GIT_HOW_LABEL) (crate::machines::words::COLON)
                        (source.every_minutes.map_or_else(|| words::GIT_HOW_HOOK.to_string(), words::git_how_every))
                    }
                    @if !still { p.notice.notice-important role="note" { (words::GIT_STOPPED) } }
                    @if let Some(reason) = &source.held_reason {
                        div.notice.notice-important role="note" {
                            p { (words::git_held(reason)) }
                            form.inline-form method="post" action=(ADMIN_STACK_GIT_REVIEW) {
                                (place_fields(&loaded.machine.id, &loaded.place))
                                button.button type="submit" { (words::GIT_REVIEW) }
                            }
                        }
                    }
                    @if let (Some(last), Some(result)) = (source.last_at, &source.last_result) {
                        p.muted {
                            (words::git_last(&machines::words::ago_words(at - last), result))
                        }
                    }
                    div.stack-buttons {
                        form.inline-form method="post" action=(ADMIN_STACK_GIT_CHECK) {
                            (place_fields(&loaded.machine.id, &loaded.place))
                            button.button.button-secondary type="submit" { (words::GIT_CHECK_NOW) }
                        }
                        form.inline-form method="post" action=(ADMIN_STACK_GIT_REMOVE) {
                            (place_fields(&loaded.machine.id, &loaded.place))
                            button.button.button-secondary type="submit" { (words::GIT_REMOVE) }
                        }
                    }
                    details {
                        summary { (words::GIT_SAVE) }
                        (setup_form(loaded, Some(source)))
                    }
                }
            }
        }
    }
}

/// The stack and its page's checks, from a posted form.
#[allow(clippy::result_large_err)]
async fn posted_stack(
    context: &Context,
    who: &TwoStepAdminSession,
    answers: &crate::web::form::FormAnswers,
) -> Result<Loaded, Response> {
    let Some((machine, place)) = place_from_query(|name| answers.get(name)) else {
        return Err(redirect(MACHINES));
    };
    let loaded = load(context, who.account_id(), machine, place).await?;
    if !git_on(context).await {
        return Err(problem_page(words::GIT_HEADING, words::GIT_NOT_HERE));
    }
    if !allowed_here(&loaded) {
        return Err(back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::GIT_NOT_HERE.to_string(),
        ));
    }
    Ok(loaded)
}

/// What was typed into the form, checked. `Err` lists what to fix.
struct Typed {
    repository: Repository,
    branch: String,
    path: String,
    read_token: String,
    every: Option<i64>,
}

fn typed(answers: &crate::web::form::FormAnswers) -> Result<Typed, String> {
    let kind =
        HostKind::from_key(answers.get("git_kind").unwrap_or("")).unwrap_or(HostKind::Forgejo);
    let repository = Repository::parse(kind, answers.get("repository").unwrap_or(""));
    let branch = answers.get("branch").unwrap_or("").trim().to_string();
    let path = answers
        .get("path")
        .unwrap_or("")
        .trim()
        .trim_matches('/')
        .to_string();
    let read_token = answers.get("read_token").unwrap_or("").trim().to_string();
    let every = match answers.get("how").unwrap_or("") {
        "hook" => Ok(None),
        minutes => minutes
            .parse::<i64>()
            .ok()
            .filter(|minutes| git::EVERY_CHOICES.contains(minutes))
            .map(Some)
            .ok_or(()),
    };
    let mut problems = Vec::new();
    if repository.is_none() {
        problems.push(words::GIT_BAD_REPO);
    }
    if !gitpublish::branch_ok(&branch) {
        problems.push(words::GIT_BAD_BRANCH);
    }
    if !gitpublish::folder_ok(&path) {
        problems.push(words::GIT_BAD_PATH);
    }
    if read_token.len() > 200 || !read_token.bytes().all(|b| b.is_ascii_graphic()) {
        problems.push(words::GIT_BAD_TOKEN);
    }
    if every.is_err() {
        problems.push(words::GIT_BAD_HOW);
    }
    match (repository, every, problems.is_empty()) {
        (Some(repository), Ok(every), true) => Ok(Typed {
            repository,
            branch,
            path,
            read_token,
            every,
        }),
        _ => Err(problems.join(crate::machines::words::SPACE)),
    }
}

/// Why saving stopped without a database error.
enum NotSaved {
    NoRandom,
}

/// `POST /admin/stack/git`: sets a stack's Git source up (or changes it),
/// shows the webhook's secret once, and fetches the first version for
/// review.
pub async fn save(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let loaded = match posted_stack(&context, &who, &answers).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let typed = match typed(&answers) {
        Ok(typed) => typed,
        Err(problems) => return back(&loaded.machine.id, &loaded.place, false, problems),
    };
    let Some(secret) = gitpublish::new_secret() else {
        return server_error(crate::auth::AuthError::Interrupted);
    };
    let sealer = context.state.auth.git_sealer();
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let (machine, place, machine_name) = (
        loaded.machine.id.clone(),
        loaded.place.clone(),
        loaded.machine.name.clone(),
    );
    let shown = typed.repository.shown();
    let sealed_from = secret.clone();
    let saved = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let old = git::of_stack(&transaction, &machine, &place)?;
            let id = git::save(
                &transaction,
                &git::Setup {
                    machine: &machine,
                    place: &place,
                    repository: &typed.repository,
                    branch: &typed.branch,
                    path: &typed.path,
                    every_minutes: typed.every,
                    set_by: admin.account_id().get(),
                },
                &[],
                None,
            )?;
            // Sealed for this source's id, so it opens nowhere else.
            let Ok(sealed_secret) = sealer.seal(id, git::SECRET, &sealed_from) else {
                return Ok(Err(NotSaved::NoRandom));
            };
            // A token is only ever sent to the repository it was typed for:
            // an empty field keeps the old one only for the same repository.
            let token = if typed.read_token.is_empty() {
                old.filter(|old| old.repository == typed.repository)
                    .and_then(|old| old.read_token)
            } else {
                match sealer.seal(id, git::READ_TOKEN, &typed.read_token) {
                    Ok(sealed) => Some(sealed),
                    Err(_) => return Ok(Err(NotSaved::NoRandom)),
                }
            };
            git::store_sealed(&transaction, id, &sealed_secret, token.as_deref())?;
            record_admin_change(
                &transaction,
                at,
                &admin,
                Event::SettingChanged,
                words::LOG_SUBJECT,
                Some((
                    &machine_name,
                    &words::log_git(words::GIT_LOG_SET_UP, &place.name, &shown, "saved"),
                )),
                from,
            )?;
            transaction.commit()?;
            Ok(Ok(id))
        })
        .await;
    let id = match saved {
        Err(error) => return server_error(crate::auth::AuthError::Db(error)),
        Ok(Err(NotSaved::NoRandom)) => return server_error(crate::auth::AuthError::Interrupted),
        Ok(Ok(id)) => id,
    };
    let hook = hook_address(&context, id).await;
    // The first version, fetched now for review; why not, when it fails.
    let review = first_review(&context, &who, &loaded, id).await;
    let ui = Ui::current();
    let title = words::GIT_SAVED_TITLE;
    let main = html! {
        h1 { (title) }
        p.notice.notice-important role="note" { (words::GIT_SECRET_ONCE) }
        dl {
            dt { (words::GIT_HOOK_ADDRESS) }
            dd { code { (hook) } }
            dt { (words::GIT_HOOK_SECRET) }
            dd { code.key { (secret) } }
        }
        @match &review {
            Ok(token) => {
                p { a.button href=([ADMIN_STACK_REVIEW, "?draft=", token].concat()) { (words::GIT_REVIEW) } }
            }
            Err(why) => p.notice.notice-important role="alert" { (why) },
        }
        p { a href=(stack_address(&loaded.machine.id, &loaded.place)) { (words::CANCEL) } }
    };
    page_titled(&ui, title, review.is_err(), main)
}

/// Downloads a source's version and keeps it as a draft for the review
/// page, which then offers Approve and deploy. Marks a first version as
/// waiting, so the stack's page offers the review later too.
async fn first_review(
    context: &Context,
    who: &TwoStepAdminSession,
    loaded: &Loaded,
    id: i64,
) -> Result<String, String> {
    let state = &context.state;
    let found = state.db.read(move |db| git::by_id(db, id)).await;
    let Ok(Some(source)) = found else {
        return Err(words::GIT_RESULT_GONE.to_string());
    };
    let version = fetch(state, &source).await?;
    let ready = git::ready_files(&version.files, &source.place, version.rootless)
        .map_err(|why| words::git_held_convert(&why))?;
    let hub = machines::Hub::new(state.db.clone());
    let before = hub
        .stack_files(&loaded.machine.id, &loaded.place)
        .await
        .map_err(|answer| machines::words::answer(&answer).1)?;
    if source.approved_hash.is_none() {
        let hash = version.hash.clone();
        let at = now();
        let _ = state
            .db
            .call(move |db| {
                git::hold(db, id, &hash, words::GIT_HELD_FIRST)?;
                git::note_check(db, id, at, words::GIT_RESULT_HELD)
            })
            .await;
    }
    let draft = Draft {
        account: who.account_id().get(),
        machine: loaded.machine.id.clone(),
        place: loaded.place.clone(),
        files: git::merge(&before, &ready),
        before,
        remove: Vec::new(),
        expect: loaded.marks(),
        source: Source::Git,
        template: None,
        stop_first: Vec::new(),
        git: Some(GitVersion {
            source: id,
            hash: version.hash,
            powers: git::power_lines(&ready),
        }),
    };
    drafts::keep(draft).ok_or_else(|| words::DRAFT_GONE.to_string())
}

/// A version downloaded from a source.
struct Fetched {
    files: Vec<StackFile>,
    hash: Vec<u8>,
    rootless: bool,
}

async fn fetch(state: &AppState, source: &StackGit) -> Result<Fetched, String> {
    let token = source.read_token.as_ref().and_then(|sealed| {
        state
            .auth
            .git_sealer()
            .open(source.id, git::READ_TOKEN, sealed)
    });
    let bytes = gitpublish::download_at_most(
        &source.repository,
        &source.branch,
        token.as_deref(),
        None,
        git::MAX_STACK_ARCHIVE,
    )
    .await
    .map_err(|failed| words::git_result_download(&failed.to_string()))?;
    let path = source.path.clone();
    let kind = source.place.kind;
    let files = tokio::task::spawn_blocking(move || git::files_from_zip(&bytes, &path, kind))
        .await
        .map_err(|_| words::git_result_files("interrupted"))?
        .map_err(|refused| words::git_result_files(&words::git_refused(&refused)))?;
    let machine = source.machine.clone();
    let rootless = state
        .db
        .read(move |db| store::seat_of(db, &machine))
        .await
        .ok()
        .flatten()
        .is_some_and(|seat| seat.rootless);
    Ok(Fetched {
        hash: git::version_hash(&files),
        files,
        rootless,
    })
}

/// `POST /admin/stack/git/review`: fetches the newest version again (its
/// text is never kept) for the review page.
pub async fn review(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let loaded = match posted_stack(&context, &who, &answers).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let (machine, place) = (loaded.machine.id.clone(), loaded.place.clone());
    let found = context
        .state
        .db
        .read(move |db| git::of_stack(db, &machine, &place))
        .await;
    let Ok(Some(source)) = found else {
        return back(
            &loaded.machine.id,
            &loaded.place,
            false,
            words::GIT_RESULT_GONE.to_string(),
        );
    };
    match first_review(&context, &who, &loaded, source.id).await {
        Ok(token) => redirect(&[ADMIN_STACK_REVIEW, "?draft=", &token].concat()),
        Err(why) => back(&loaded.machine.id, &loaded.place, false, why),
    }
}

/// `POST /admin/stack/git/approve`: writes and deploys the reviewed
/// version (put back if it doesn't start), and makes it the approved one.
/// The two-factor code or a passkey each time, like any write (#514).
pub async fn approve(who: TwoStepAdminSession, HighRisk(posted): HighRisk) -> Response {
    let Posted { context, answers } = posted;
    let Some(draft) = drafts::take(answers.get("draft").unwrap_or(""), who.account_id().get())
    else {
        return problem_page(words::REVIEW, words::DRAFT_GONE);
    };
    let Some(version) = draft.git.clone() else {
        return problem_page(words::REVIEW, words::DRAFT_GONE);
    };
    let sent = match send(&context, &who, draft, true, true).await {
        Ok(sent) => sent,
        Err(response) => return response,
    };
    if sent.ok {
        let at = now();
        let noted = context
            .state
            .db
            .call(move |db| {
                git::approve(db, version.source, &version.hash, &version.powers)?;
                git::note_check(db, version.source, at, words::GIT_RESULT_DEPLOYED)
            })
            .await;
        if let Err(error) = noted {
            crate::web::log_problem(&crate::auth::AuthError::Db(error));
        }
    }
    back(&sent.machine, &sent.place, sent.ok, sent.said)
}

/// `POST /admin/stack/git/check`: looks for a new version now. It runs on
/// its own; the stack's page shows how it went.
pub async fn check_now(who: TwoStepAdminSession, posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let loaded = match posted_stack(&context, &who, &answers).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let (machine, place) = (loaded.machine.id.clone(), loaded.place.clone());
    let found = context
        .state
        .db
        .read(move |db| git::of_stack(db, &machine, &place))
        .await;
    if let Ok(Some(source)) = found {
        let state = context.state.clone();
        tokio::spawn(async move { check(&state, source.id).await });
    }
    back(
        &loaded.machine.id,
        &loaded.place,
        true,
        words::GIT_CHECKING.to_string(),
    )
}

/// `POST /admin/stack/git/remove`: no longer deploys from Git. The stack
/// stays as it is.
pub async fn remove(who: TwoStepAdminSession, Confirmed(posted): Confirmed) -> Response {
    let Posted { context, answers } = posted;
    let loaded = match posted_stack(&context, &who, &answers).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let admin = who.as_admin();
    let (from, at) = (context.from, now());
    let (machine, place, name) = (
        loaded.machine.id.clone(),
        loaded.place.clone(),
        loaded.machine.name.clone(),
    );
    let done = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            if let Some(source) = git::of_stack(&transaction, &machine, &place)? {
                git::remove(&transaction, source.id)?;
                record_admin_change(
                    &transaction,
                    at,
                    &admin,
                    Event::SettingChanged,
                    words::LOG_SUBJECT,
                    Some((
                        &name,
                        &words::log_git(
                            words::GIT_LOG_STOPPED,
                            &place.name,
                            &source.repository.shown(),
                            "removed",
                        ),
                    )),
                    from,
                )?;
            }
            transaction.commit()
        })
        .await;
    match done {
        Err(error) => server_error(crate::auth::AuthError::Db(error)),
        Ok(()) => redirect(&stack_address(&loaded.machine.id, &loaded.place)),
    }
}

/// `POST /hooks/stack/{id}`: a Git host's webhook. Only its signature
/// counts; a source that doesn't exist answers the same as a wrong
/// signature. The same limits as Git publishing's webhook.
pub async fn hook(
    Path(id): Path<i64>,
    context: Context,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let refused = || (StatusCode::UNAUTHORIZED, gitpublish::HOOK_REFUSED).into_response();
    // Wrong signatures count against the address, like wrong tokens (#214).
    let (from, at) = (context.from, now());
    match context
        .state
        .db
        .read(move |db| crate::tokens::must_wait(db, from, at))
        .await
    {
        Ok(false) => {}
        Ok(true) => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
    if !git_on(&context).await {
        return refused();
    }
    let found = context.state.db.read(move |db| git::by_id(db, id)).await;
    let Ok(Some(source)) = found else {
        return refused();
    };
    let Some(secret) = context
        .state
        .auth
        .git_sealer()
        .open(id, git::SECRET, &source.hook_secret)
    else {
        return refused();
    };
    // The body is read only for a source that exists and a request that
    // carries a signature (#131).
    if !gitpublish::has_signature(source.repository.kind, &headers) {
        return refused();
    }
    let Ok(body) = axum::body::to_bytes(body, gitpublish::MAX_HOOK_BYTES).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, gitpublish::HOOK_REFUSED).into_response();
    };
    if !gitpublish::signature_ok(source.repository.kind, &headers, &body, &secret) {
        let counted = context
            .state
            .db
            .call(move |db| crate::tokens::wrong_guess(db, from, at))
            .await;
        if let Err(error) = counted {
            crate::web::log_problem(&error);
        }
        return refused();
    }
    match gitpublish::hook_event(&headers) {
        HookEvent::Ping => (StatusCode::OK, "ok\n").into_response(),
        HookEvent::Other => (StatusCode::OK, gitpublish::HOOK_NOT_A_PUSH).into_response(),
        HookEvent::Push => {
            if gitpublish::pushed_branch(&body).as_deref() != Some(source.branch.as_str()) {
                return (StatusCode::OK, gitpublish::HOOK_OTHER_BRANCH).into_response();
            }
            let state = context.state.clone();
            tokio::spawn(async move { check(&state, id).await });
            (StatusCode::ACCEPTED, "checking\n").into_response()
        }
    }
}

/// Looks for due sources every minute, one check at a time.
pub async fn keep_checking(state: AppState) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(60));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let at = now();
        let Ok(due) = state.db.read(move |db| git::due(db, at)).await else {
            continue;
        };
        for id in due {
            check(&state, id).await;
        }
    }
}

/// One check of a source, noted on it however it ends.
pub async fn check(state: &AppState, id: i64) {
    let Ok(_turn) = ONE_AT_A_TIME.acquire().await else {
        return;
    };
    let result = check_once(state, id).await;
    let at = now();
    let noted = state
        .db
        .call(move |db| git::note_check(db, id, at, &result))
        .await;
    if let Err(error) = noted {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

/// Writes an activity entry as the admin who set the source up, and an
/// alert when there is one.
async fn tell(state: &AppState, source: &StackGit, what: String, alert: Option<EventKind>) {
    let (machine, stack, by, at) = (
        source.machine.clone(),
        source.place.name.clone(),
        source.set_by.map(AccountId::new),
        now(),
    );
    let recorded = state
        .db
        .call(move |db| {
            let name = machines::get(db, &machine)?
                .map(|machine| machine.name)
                .unwrap_or_default();
            let entry = crate::auth::Record::new(Event::SettingChanged, by, None)
                .subject(words::LOG_SUBJECT)
                .change(&name, &what);
            crate::auth::record(db, at, entry)?;
            if let Some(kind) = alert {
                let subject: String = words::stack_on(&stack, &name).chars().take(200).collect();
                crate::events::record(db, kind, &subject, at)?;
            }
            Ok(())
        })
        .await;
    if let Err(error) = recorded {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
}

/// One check. Gives a short result for the stack's page.
async fn check_once(state: &AppState, id: i64) -> String {
    let found = state
        .db
        .read(move |db| {
            let Some(source) = git::by_id(db, id)? else {
                return Ok(None);
            };
            let still = gitpublish::still_admin(db, source.set_by)?;
            let loaded = load_stored(db, &source.machine, source.place.clone())?;
            Ok::<_, rusqlite::Error>(Some((source, still, loaded)))
        })
        .await;
    let Ok(Some((source, still, Some(loaded)))) = found else {
        return words::GIT_RESULT_GONE.to_string();
    };
    if loaded.summary.is_none() {
        return words::GIT_RESULT_GONE.to_string();
    }
    if !still {
        return words::GIT_RESULT_STOPPED.to_string();
    }
    if !allowed_here(&loaded) {
        return words::GIT_RESULT_WRITE_OFF.to_string();
    }
    let version = match fetch(state, &source).await {
        Ok(version) => version,
        Err(why) => return why,
    };
    // The approved version, or the one already waiting: the machine isn't
    // asked, nothing is told again.
    if source.approved_hash.as_deref() == Some(version.hash.as_slice())
        || source.held_hash.as_deref() == Some(version.hash.as_slice())
    {
        return words::GIT_RESULT_UNCHANGED.to_string();
    }
    let ready = git::ready_files(&version.files, &source.place, version.rootless);
    let hub = machines::Hub::new(state.db.clone());
    let before = match hub.stack_files(&loaded.machine.id, &loaded.place).await {
        Ok(files) => files,
        Err(answer) => return machines::words::answer(&answer).1,
    };
    let merged = ready.as_ref().ok().map(|ready| git::merge(&before, ready));
    let checks = merged.as_deref().and_then(|merged| loaded.refusal(merged));
    let shown = source.repository.shown();
    match git::decide(&source, &version.hash, &ready, checks.as_deref(), still) {
        Decision::Unchanged => words::GIT_RESULT_UNCHANGED.to_string(),
        Decision::Stopped => words::GIT_RESULT_STOPPED.to_string(),
        Decision::Hold(held) => {
            hold(
                state,
                &source,
                &version.hash,
                &words::git_hold_reason(&held),
            )
            .await;
            words::GIT_RESULT_HELD.to_string()
        }
        Decision::Deploy => {
            let (Ok(ready), Some(merged)) = (ready, merged) else {
                return words::GIT_RESULT_HELD.to_string();
            };
            let request = crate::machines::asks::StackWrite {
                place: source.place.clone(),
                files: git::changed(&before, &merged),
                remove: Vec::new(),
                expect: loaded.marks(),
                deploy: true,
                put_back_on_failure: true,
            };
            match hub
                .stack_write(&loaded.machine.id, request, source.set_by)
                .await
            {
                Ok(done) if done.ok => {
                    let (hash, powers) = (version.hash.clone(), git::power_lines(&ready));
                    let (machine, place, by, at) = (
                        source.machine.clone(),
                        source.place.clone(),
                        source.set_by,
                        now(),
                    );
                    let noted = state
                        .db
                        .call(move |db| {
                            git::approve(db, id, &hash, &powers)?;
                            store::note(db, &machine, &place, Source::Git, None, by, at)
                        })
                        .await;
                    if let Err(error) = noted {
                        crate::web::log_problem(&crate::auth::AuthError::Db(error));
                    }
                    let what = words::log_git(
                        "deployed",
                        &source.place.name,
                        &shown,
                        words::GIT_RESULT_DEPLOYED,
                    );
                    tell(state, &source, what, None).await;
                    words::GIT_RESULT_DEPLOYED.to_string()
                }
                Ok(done) => {
                    let said = done.message.lines().next().unwrap_or("").to_string();
                    // Ghostship's words when it put the last version back.
                    let put_back = done.message.contains(git::GHOSTSHIP_PUT_BACK);
                    let result = words::git_result_failed(&said);
                    if !git::told_already(source.last_result.as_deref(), &result, &said) {
                        let what = words::log_git(
                            words::GIT_LOG_FAILED,
                            &source.place.name,
                            &shown,
                            &said,
                        );
                        let alert = put_back.then_some(EventKind::StackPutBack);
                        tell(state, &source, what, alert).await;
                    }
                    result
                }
                Err(machines::Answer::Refused(why)) => {
                    hold(
                        state,
                        &source,
                        &version.hash,
                        &words::git_held_refused(&why),
                    )
                    .await;
                    words::GIT_RESULT_HELD.to_string()
                }
                Err(answer) => words::git_result_failed(&machines::words::answer(&answer).1),
            }
        }
    }
}

/// Holds a version for an admin: noted on the source, logged and told.
async fn hold(state: &AppState, source: &StackGit, hash: &[u8], reason: &str) {
    let (id, hash, stored) = (source.id, hash.to_vec(), reason.to_string());
    let held = state
        .db
        .call(move |db| git::hold(db, id, &hash, &stored))
        .await;
    if let Err(error) = held {
        crate::web::log_problem(&crate::auth::AuthError::Db(error));
    }
    let what = words::log_git(
        "held",
        &source.place.name,
        &source.repository.shown(),
        reason,
    );
    tell(state, source, what, Some(EventKind::StackWaiting)).await;
}
