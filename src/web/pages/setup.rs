//! First-run set-up: making the first admin account (roadmap step 4, f02).
//!
//! A fresh Bottleship has no accounts and no default password. The first visitor is
//! sent here, and the account they make becomes the admin. Once an admin
//! exists this page sends everyone to sign in instead, and the back end
//! refuses to make a second "first" admin even if two people race.

use axum::extract::Multipart;
use axum::http::StatusCode;
use axum::response::Response;
use maud::html;

use crate::auth::{
    MAX_USERNAME_CHARS, MIN_PASSWORD_CHARS, NewAccountOutcome, PasswordRefused, SpacesAllowed,
    UsernameRefused,
};
use crate::backup::BackupError;
use crate::backup::archive::ArchiveError;
use crate::backup::lock::{LockError, MAX_PASSPHRASE_BYTES};
use crate::web::form::FormAnswers;
use crate::web::pages::common::{
    HOME, SETUP, SETUP_RESTORE, SIGN_IN, answer, problem_for, redirect, server_error,
    start_session, with_cookie, with_status,
};
use crate::web::pages::two_factor::wait_text;
use crate::web::text::Text;
use crate::web::ui::{
    FileField, InputKind, NoticeKind, Problem, TextField, Ui, file_field, notice, page,
    problem_list, submit_button, text_field,
};
use crate::web::{Context, Posted, now};

/// The framed block that goes in the server's log (and that
/// `bottleship setup-code` prints): the code, and the warning never to
/// forward the port. This is the only place the code is shown (#497).
pub fn setup_code_banner(code: &crate::auth::setup_code::SetupCode) -> String {
    use crate::web::text::Language;
    Text::SetupLogBlock
        .say(Language::English)
        .replacen("{}", &code.to_string(), 1)
}

/// `/setup`, when a visitor opens it.
pub async fn show(context: Context) -> Response {
    match context.state.auth.needs_first_admin().await {
        Err(error) => server_error(error),
        Ok(false) => redirect(SIGN_IN),
        Ok(true) => form(&Ui::current(), "", &[]),
    }
}

/// Checks the typed setup code for a form (#497). `Ok(None)` if it is
/// right, `Ok(Some(problem))` (on `field`) if wrong or missing, `Err` with
/// the whole answer when set-up is over, or this address must wait.
async fn check_code(
    context: &Context,
    typed: &str,
    field: &'static str,
) -> Result<Option<Problem>, Box<Response>> {
    use crate::auth::setup_code::Checked;
    match context.state.auth.needs_first_admin().await {
        Err(error) => return Err(Box::new(server_error(error))),
        Ok(false) => return Err(Box::new(redirect(SIGN_IN))),
        Ok(true) => {}
    }
    match context
        .state
        .auth
        .check_setup_code(typed, context.from, now())
        .await
    {
        Err(error) => Err(Box::new(server_error(error))),
        Ok(Checked::Right) => Ok(None),
        Ok(Checked::Wait(wait_seconds)) => Err(Box::new(with_status(
            StatusCode::TOO_MANY_REQUESTS,
            form(
                &Ui::current(),
                "",
                &[Problem {
                    field,
                    text: wait_text(wait_seconds),
                }],
            ),
        ))),
        Ok(Checked::Wrong) => {
            // The other browser may have finished set-up (using the code up)
            // just now: that is "already set up", not "wrong code".
            match context.state.auth.needs_first_admin().await {
                Ok(false) => Err(Box::new(redirect(SIGN_IN))),
                _ => Ok(Some(Problem {
                    field,
                    text: Text::SetupCodeWrong,
                })),
            }
        }
    }
}

/// `/setup`, when the form is sent.
pub async fn submit(posted: Posted) -> Response {
    let Posted { context, answers } = posted;
    let username = answer(&answers, "username").trim().to_string();
    let password = answer(&answers, "password");

    // The setup code first, before the slow password hashing; then every
    // problem at once, before the account exists.
    // A restore is already waiting (it used the code up): nothing to make.
    if crate::backup::restore::is_staged(context.state.db.data_dir()) {
        return redirect(SIGN_IN);
    }
    let mut problems = Vec::new();
    match check_code(&context, answer(&answers, "setup_code"), "setup_code").await {
        Ok(None) => {}
        Ok(Some(problem)) => problems.push(problem),
        Err(response) => return *response,
    }
    // Jellyfin can't be connected before the first admin exists.
    problems.extend(form_problems(
        &username,
        password,
        answer(&answers, "password_again"),
        SpacesAllowed::No,
    ));
    if !problems.is_empty() {
        return form(&Ui::current(), &username, &problems);
    }

    // A restore and the first admin never happen at once: a restore that
    // finished meanwhile wins, and one under way is waited for (see
    // [`restore`]).
    // Never waited for (#497 review): a slow restore must not hold the owner's
    // page up until it times out. The owner is told, and tries again.
    // Two set-ups sent at once (two tabs, a double click) are lined up on
    // their own lock instead, so the second finds the Admin made and goes to
    // sign-in. Only someone who typed the right code gets this far, so a
    // stranger can't hold it.
    let _one_setup = folder_lock(&SETUP_LOCKS, context.state.db.data_dir())
        .lock_owned()
        .await;
    let Ok(_no_restore) = restore_lock(context.state.db.data_dir()).try_lock_owned() else {
        return with_status(
            StatusCode::CONFLICT,
            form(
                &Ui::current(),
                &username,
                &[Problem {
                    field: "setup_code",
                    text: Text::RestoreUnderWay,
                }],
            ),
        );
    };
    if crate::backup::restore::is_staged(context.state.db.data_dir()) {
        return redirect(SIGN_IN);
    }
    let auth = &context.state.auth;
    let created = match auth.create_first_admin(&username, password, now()).await {
        Ok(outcome) => outcome,
        Err(error) => return server_error(error),
    };
    let problem = match created {
        NewAccountOutcome::Created(_) => return sign_in_new_admin(&context, &answers).await,
        NewAccountOutcome::AlreadySetUp => return redirect(SIGN_IN),
        refused => match new_account_problem(refused) {
            Some(problem) => problem,
            None => return redirect(SIGN_IN),
        },
    };
    form(&Ui::current(), &username, &[problem])
}

/// The problem to show for an account that wasn't made, linked to the
/// field it is about. `None` for the outcomes that aren't a problem with
/// what was typed (made, or set-up already over). Shared with the admin's
/// "Add a user" form.
pub fn new_account_problem(outcome: NewAccountOutcome) -> Option<Problem> {
    Some(match outcome {
        NewAccountOutcome::Created(_) | NewAccountOutcome::AlreadySetUp => return None,
        NewAccountOutcome::UsernameTaken => Problem {
            field: "username",
            text: Text::UsernameTaken,
        },
        NewAccountOutcome::UsernameRefused(refused) => Problem {
            field: "username",
            text: match refused {
                UsernameRefused::Empty => Text::UsernameMissing,
                UsernameRefused::TooLong => Text::UsernameTooLong {
                    max: MAX_USERNAME_CHARS,
                },
                UsernameRefused::BadCharacters => Text::UsernameBadCharacters,
                UsernameRefused::SpacesNotAllowed => Text::UsernameSpacesNeedJellyfin,
            },
        },
        NewAccountOutcome::PasswordRefused(refused) => Problem {
            field: "password",
            text: password_problem(refused),
        },
        NewAccountOutcome::CoAdminByAdminOnly => Problem {
            field: "rank",
            text: Text::CoAdminByAdminOnly,
        },
    })
}

/// Every problem with a new account's form: the name, the password, and
/// the two passwords matching. Shared with the admin's "Add a user" form.
pub fn form_problems(
    username: &str,
    password: &str,
    again: &str,
    spaces: SpacesAllowed,
) -> Vec<Problem> {
    let (name_refused, password_refused) =
        crate::auth::new_account_problems(username, password, spaces);
    let mut problems = Vec::new();
    if let Some(refused) = name_refused {
        problems.extend(new_account_problem(NewAccountOutcome::UsernameRefused(
            refused,
        )));
    }
    if let Some(refused) = password_refused {
        problems.push(Problem {
            field: "password",
            text: password_problem(refused),
        });
    }
    if password != again {
        problems.push(Problem {
            field: "password_again",
            text: Text::PasswordsDiffer,
        });
    }
    problems
}

/// The words for a new password that breaks a rule.
pub fn password_problem(refused: PasswordRefused) -> Text {
    match refused {
        PasswordRefused::TooShort => Text::PasswordTooShort {
            min: MIN_PASSWORD_CHARS,
        },
        PasswordRefused::TooLong => Text::PasswordTooLong,
        PasswordRefused::SameAsUsername => Text::PasswordSameAsUsername,
    }
}

/// The admin was just made. Signs them straight in, so there is no second
/// screen asking for the password they typed a moment ago.
async fn sign_in_new_admin(context: &Context, answers: &FormAnswers) -> Response {
    use crate::auth::LoginOutcome;

    let outcome = context
        .state
        .auth
        .start_login(
            answer(answers, "username"),
            answer(answers, "password"),
            context.from,
            now(),
        )
        .await;
    match outcome {
        Ok(LoginOutcome::LoggedIn(done)) => {
            match start_session(
                context,
                &done,
                context.token.as_ref(),
                crate::privacy::places::Way::Password,
            )
            .await
            {
                // The new admin arrives where everyone will: the homepage.
                Ok(cookie) => with_cookie(redirect(HOME), &cookie),
                Err(error) => server_error(error),
            }
        }
        // Not expected on a fresh install, but if so the account exists and
        // the sign-in screen can take it from here.
        Ok(
            LoginOutcome::CodeNeeded { .. }
            | LoginOutcome::SetUpNeeded { .. }
            | LoginOutcome::PasskeyNeeded
            | LoginOutcome::WrongUsernameOrPassword
            | LoginOutcome::TooManyTries { .. }
            | LoginOutcome::AccountBlocked { .. }
            | LoginOutcome::AccessEnded,
        ) => redirect(SIGN_IN),
        Err(error) => server_error(error),
    }
}

fn form(ui: &Ui, username: &str, problems: &[Problem]) -> Response {
    let main = html! {
        (problem_list(ui, problems))
        h1 { (ui.t(Text::SetupTitle)) }
        section.notice.notice-important #never-forward {
            p {
                strong { (ui.t(Text::SetupNeverForwardLead)) }
                (' ')
                (ui.t(Text::SetupNeverForward))
            }
        }
        p { (ui.t(Text::SetupIntro)) }
        (notice(ui, NoticeKind::Important, Text::SetupFirstComesFirst))
        p { (ui.t(Text::SetupSecondStepLater)) }
        p { (ui.t(Text::SetupPlainHttp)) }

        p { (ui.t(Text::SetupFindCode)) }

        form method="post" action=(SETUP) novalidate {
            (text_field(ui, &TextField {
                name: "setup_code",
                label: Text::SetupCodeLabel,
                hint: Some(Text::SetupCodeHint),
                value: "",
                problem: problem_for(problems, "setup_code"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(ui, &TextField {
                name: "username",
                label: Text::UsernameLabel,
                hint: Some(Text::UsernameHintNew { max: MAX_USERNAME_CHARS }),
                value: username,
                problem: problem_for(problems, "username"),
                autocomplete: "username",
                input: InputKind::Username,
            }))
            (text_field(ui, &TextField {
                name: "password",
                label: Text::PasswordLabel,
                hint: Some(Text::PasswordHintNew { min: MIN_PASSWORD_CHARS }),
                value: "",
                problem: problem_for(problems, "password"),
                autocomplete: "new-password",
                input: InputKind::Password,
            }))
            (text_field(ui, &TextField {
                name: "password_again",
                label: Text::PasswordAgainLabel,
                hint: None,
                value: "",
                problem: problem_for(problems, "password_again"),
                autocomplete: "new-password",
                input: InputKind::Password,
            }))
            (submit_button(ui, Text::CreateAdminButton))
        }

        h2 #restore-heading { (ui.t(Text::SetupRestoreHeading)) }
        p { (ui.t(Text::SetupRestoreIntro)) }
        // The passphrase comes before the file, so Bottleship has it when the
        // file starts to arrive and can check the backup as it comes in.
        form method="post" action=(SETUP_RESTORE) enctype="multipart/form-data" novalidate {
            // First, so Bottleship has it before any of the file arrives.
            (text_field(ui, &TextField {
                name: "restore_setup_code",
                label: Text::SetupCodeLabel,
                hint: None,
                value: "",
                problem: problem_for(problems, "restore_setup_code"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            (text_field(ui, &TextField {
                name: "passphrase",
                label: Text::RestorePassphraseLabel,
                hint: None,
                value: "",
                problem: problem_for(problems, "passphrase"),
                autocomplete: "current-password",
                input: InputKind::Password,
            }))
            (file_field(ui, &FileField {
                name: "backup",
                label: Text::RestoreFileLabel,
                hint: Some(Text::RestoreFileHint),
                problem: problem_for(problems, "backup"),
                accept: ".bottleship-backup",
            }))
            (submit_button(ui, Text::RestoreButton))
        }
    };
    page(ui, Text::SetupTitle, !problems.is_empty(), main)
}

/// The longest setup code box read (a code is 14 characters).
const MAX_CODE_BYTES: usize = 64;

/// How long the first box (the setup code) of a restore may take to arrive.
const CODE_READ_TIME: std::time::Duration = std::time::Duration::from_secs(30);

/// One restore at a time per data folder (they share the staging folder).
/// Keyed by the folder, so Bottleships in one process (the tests) don't hold
/// each other up.
fn restore_lock(data_dir: &std::path::Path) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    folder_lock(&RESTORE_LOCKS, data_dir)
}

/// Locks kept per data folder.
type FolderLocks =
    std::sync::Mutex<Vec<(std::path::PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>)>>;

/// One restore at a time per data folder.
static RESTORE_LOCKS: FolderLocks = std::sync::Mutex::new(Vec::new());

/// One first-admin set-up at a time per data folder.
static SETUP_LOCKS: FolderLocks = std::sync::Mutex::new(Vec::new());

/// `data_dir`'s lock in `table`, made on first use.
fn folder_lock(
    table: &FolderLocks,
    data_dir: &std::path::Path,
) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let Ok(mut locks) = table.lock() else {
        return std::sync::Arc::default();
    };
    if let Some((_, lock)) = locks.iter().find(|(folder, _)| folder == data_dir) {
        return lock.clone();
    }
    let lock = std::sync::Arc::<tokio::sync::Mutex<()>>::default();
    locks.push((data_dir.to_path_buf(), lock.clone()));
    lock
}

/// `POST /setup/restore`: a fresh Bottleship takes a backup instead of a first
/// admin (step 14). Refused, before any of the file is read, once Bottleship has
/// accounts. The backup is checked as it arrives and unpacked beside the
/// data in use; once it all passed, Bottleship starts again and puts it in place
/// (2026-11-14: no restore over a running Bottleship).
pub async fn restore(context: Context, mut multipart: Multipart) -> Response {
    match context.state.auth.needs_first_admin().await {
        Err(error) => return server_error(error),
        Ok(false) => return redirect(SIGN_IN),
        Ok(true) => {}
    }
    // Wrong passphrases count against the address (5 per 15 minutes), as the
    // file can be guessed at here with nothing else in the way.
    match context.state.auth.restore_wait(context.from, now()).await {
        Err(error) => return server_error(error),
        Ok(Some(wait_seconds)) => {
            return with_status(
                StatusCode::TOO_MANY_REQUESTS,
                form(
                    &Ui::current(),
                    "",
                    &[Problem {
                        field: "passphrase",
                        text: wait_text(wait_seconds),
                    }],
                ),
            );
        }
        Ok(None) => {}
    }
    // The setup code is the first box. It is read under a short time limit
    // and checked before anything else, and before the restore lock is
    // taken, so a stranger without the code (or with a slow body) can never
    // hold up the owner (#497).
    let first = tokio::time::timeout(CODE_READ_TIME, async {
        match multipart.next_field().await {
            Ok(Some(field)) if field.name() == Some("restore_setup_code") => {
                read_small(field, MAX_CODE_BYTES).await
            }
            _ => Some(String::new()),
        }
    })
    .await;
    let typed_code = match first {
        Ok(Some(text)) => text,
        // Too long, unreadable, or too slow: not the code.
        Ok(None) | Err(_) => return restore_problem("restore_setup_code", Text::SetupCodeWrong),
    };
    match check_code(&context, &typed_code, "restore_setup_code").await {
        Ok(None) => {}
        Ok(Some(problem)) => return restore_problem(problem.field, problem.text),
        Err(response) => return *response,
    }
    // Only now the lock; never waited for.
    let Ok(_only_one) = restore_lock(context.state.db.data_dir()).try_lock_owned() else {
        return restore_problem("restore_setup_code", Text::RestoreUnderWay);
    };
    let mut passphrase = String::new();
    let staged = loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break None,
            Err(_) => break None,
        };
        match field.name() {
            Some("passphrase") => match read_small(field, MAX_PASSPHRASE_BYTES).await {
                Some(text) => passphrase = text,
                None => return restore_problem("passphrase", Text::BackupPassphraseTooLong),
            },
            Some("backup") if field.file_name().is_some_and(|name| !name.is_empty()) => {
                if passphrase.is_empty() {
                    return restore_problem("passphrase", Text::RestorePassphraseMissing);
                }
                break Some(stage_from(&context, field, std::mem::take(&mut passphrase)).await);
            }
            _ => {}
        }
    };
    match staged {
        None if passphrase.is_empty() => {
            restore_problem("passphrase", Text::RestorePassphraseMissing)
        }
        None => restore_problem("backup", Text::RestoreFileMissing),
        // An admin was made while the backup arrived: it isn't replaced.
        Some(Ok(())) => match context.state.auth.needs_first_admin().await {
            Ok(true) => {
                // Used up only now that a restore is staged: a wrong
                // passphrase leaves the code for the next try.
                if let Err(error) = context.state.auth.use_up_setup_code().await {
                    return server_error(error);
                }
                context.state.backups.ask_for_restart();
                restored()
            }
            other => {
                let data_dir = context.state.db.data_dir();
                if let Err(error) = crate::backup::restore::discard_staged(data_dir) {
                    crate::backup::log_failure(&BackupError::Io(error));
                }
                match other {
                    Err(error) => server_error(error),
                    Ok(_) => redirect(SIGN_IN),
                }
            }
        },
        Some(Err(error)) => match restore_refusal(&error) {
            Some((field, text)) => {
                if matches!(
                    error,
                    BackupError::Lock(LockError::WrongPassphraseOrDamaged)
                ) && let Err(error) =
                    context.state.auth.restore_failed(context.from, now()).await
                {
                    return server_error(error);
                }
                restore_problem(field, text)
            }
            None => {
                crate::backup::log_failure(&error);
                server_error(match error {
                    BackupError::Db(error) => crate::auth::AuthError::Db(error),
                    BackupError::Io(error) => crate::auth::AuthError::Files(error),
                    _ => crate::auth::AuthError::Interrupted,
                })
            }
        },
    }
}

/// A form box's text, read piece by piece; `None` if longer than `most`
/// bytes (this form has no overall size limit, for the backup file).
async fn read_small(mut field: axum::extract::multipart::Field<'_>, most: usize) -> Option<String> {
    let mut bytes = Vec::new();
    while let Ok(Some(piece)) = field.chunk().await {
        if bytes.len() + piece.len() > most {
            return None;
        }
        bytes.extend_from_slice(&piece);
    }
    String::from_utf8(bytes).ok()
}

/// Unlocks, checks and unpacks the file as it arrives, on a helper thread
/// that reads what this side hands it.
async fn stage_from(
    context: &Context,
    mut field: axum::extract::multipart::Field<'_>,
    passphrase: String,
) -> Result<(), BackupError> {
    let (pieces, arriving) = tokio::sync::mpsc::channel(8);
    let data_dir = context.state.db.data_dir().to_path_buf();
    let hashing = context.state.backups.hashing_gate();
    let staging = tokio::task::spawn_blocking(move || {
        let reader = Arriving {
            pieces: arriving,
            piece: axum::body::Bytes::new(),
        };
        crate::backup::restore::stage(
            &data_dir,
            std::io::BufReader::new(reader),
            &passphrase,
            false,
            now(),
            &hashing,
        )
    });
    while let Ok(Some(piece)) = field.chunk().await {
        // The helper stopped early (a wrong passphrase, say): stop sending.
        if pieces.send(piece).await.is_err() {
            break;
        }
    }
    drop(pieces);
    staging
        .await
        .map_err(|_| BackupError::Interrupted)?
        .map(|_note| ())
}

/// The arriving file, read on the helper thread. Ends when the sender is
/// done.
struct Arriving {
    pieces: tokio::sync::mpsc::Receiver<axum::body::Bytes>,
    piece: axum::body::Bytes,
}

impl std::io::Read for Arriving {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.piece.is_empty() {
            match self.pieces.blocking_recv() {
                Some(piece) => self.piece = piece,
                None => return Ok(0),
            }
        }
        let take = self.piece.len().min(out.len());
        out[..take].copy_from_slice(&self.piece.split_to(take));
        Ok(take)
    }
}

/// What to tell the person about a backup that was refused, and which box
/// it is about. `None` for failures that aren't about the backup.
fn restore_refusal(error: &BackupError) -> Option<(&'static str, Text)> {
    Some(match error {
        BackupError::Lock(LockError::WrongPassphraseOrDamaged) => {
            ("passphrase", Text::RestoreWrongPassphrase)
        }
        BackupError::Lock(LockError::NotABackup) => ("backup", Text::RestoreNotABackup),
        BackupError::Lock(LockError::CutShort) => ("backup", Text::RestoreCutShort),
        BackupError::Archive(error) if error.is_cut_short() => ("backup", Text::RestoreCutShort),
        BackupError::Newer { .. } => ("backup", Text::RestoreNewer),
        BackupError::NoSpace { .. } | BackupError::NoSpaceToUnpack { .. } => {
            ("backup", Text::RestoreNoSpace)
        }
        BackupError::Archive(ArchiveError::Damaged(_) | ArchiveError::WrongContents(_))
        | BackupError::Incomplete(_) => ("backup", Text::RestoreDamaged),
        _ => return None,
    })
}

fn restore_problem(field: &'static str, text: Text) -> Response {
    form(&Ui::current(), "", &[Problem { field, text }])
}

/// Shown once a backup is staged, as Bottleship starts again with it.
fn restored() -> Response {
    let ui = Ui::current();
    let main = html! {
        h1 { (ui.t(Text::RestoringTitle)) }
        (notice(&ui, NoticeKind::Done, Text::RestoringBody))
        p { a href=(SIGN_IN) { (ui.t(Text::GoToSignIn)) } }
    };
    page(&ui, Text::RestoringTitle, false, main)
}
