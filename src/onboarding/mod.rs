//! Boarding Pass (#428, 2026-12-04), once called onboarding and app access (step 37, `s55`, `f113` and `f114`).
//!
//! An app whose integration file has an `accounts` section can have members'
//! accounts made in it: when they join with an invite that names it, or when
//! they ask and an admin agrees. What Bottleship made is kept
//! (`app_accounts`) so removing the member removes those accounts too.
//! Passwords are sent only to the app the member agreed to and are never
//! kept, except a random one for an approved request, sealed until the
//! member has seen it once.

use rusqlite::{Connection, OptionalExtension};

use crate::auth::{AuthError, WidgetSealer};
use crate::capabilities::{Capability, Holder, allowed};
use crate::db::Db;
use crate::integrations::Integration;
use crate::integrations::registry::{self, Source};
use crate::widgets::apps::Target;

/// An app connection that can make accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppOffer {
    pub connection_id: i64,
    /// The connection's name ("Jellyfin").
    pub name: String,
    /// The address people use to open it, as shown to the member before they
    /// agree: its gate's hostname, else the "address people use" the admin
    /// typed on the connection (Invites P4); empty when it has neither.
    /// Never the address Bottleship itself uses inside the network.
    pub address: String,
    /// A Matrix server: its join and password pages say how to sign in there.
    pub matrix: bool,
}

/// Whether a connection of this kind is a Matrix server.
fn is_matrix(kind: &str) -> bool {
    matches!(kind, "synapse" | "tuwunel")
}

/// Where an app is and how to make accounts in it.
pub struct AppReach {
    pub integration: Integration,
    pub target: Target,
    pub key: String,
    /// The connection's account domain, or empty.
    pub domain: String,
}

/// Names never made in any app: they belong to the app's own admins, to
/// mail and to the system (plan review, 2026-11-19).
const RESERVED_NAMES: [&str; 13] = [
    "admin",
    "administrator",
    "root",
    "postmaster",
    "abuse",
    "hostmaster",
    "webmaster",
    "noreply",
    "no-reply",
    "mailer-daemon",
    "support",
    "security",
    "system",
];

/// A member's name in an app: their Bottleship username in lower case,
/// only `a-z 0-9 . _ -`, 1 to 32 long, not starting with `.` or `-`, no
/// `..`, and not reserved. `None` when it doesn't fit: the app isn't
/// made for them, and the admin is told why (step 45d). Single spaces
/// between words are kept only for apps whose file says `spaces_in_login`
/// (Jellyfin); other apps get the space-free form, "john_smith".
pub fn app_name(username: &str, reserved: &[String], spaces_ok: bool) -> Option<String> {
    let name = if spaces_ok {
        username.to_lowercase()
    } else {
        crate::auth::login_form(username).to_lowercase()
    };
    let shape = (1..=32).contains(&name.len())
        && name.bytes().all(|b| {
            b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || matches!(b, b'.' | b'_' | b'-')
                || (spaces_ok && b == b' ')
        })
        && !name.starts_with(['.', '-', ' '])
        && !name.ends_with(' ')
        && !name.contains("  ")
        && !name.ends_with('.')
        && !name.contains("..");
    let taken = RESERVED_NAMES.contains(&name.as_str())
        || reserved
            .iter()
            .any(|other| other.eq_ignore_ascii_case(&name));
    (shape && !taken).then_some(name)
}

/// The domain made-up emails use: `.invalid` can never be a real domain
/// (RFC 2606), so no mail reaches anyone, and it can't be an address the
/// site's own mail server holds (plan review, 2026-11-19). It is
/// predictable, though: an app that links outside sign-ins by email could
/// match it to an identity provider that lets people claim any address
/// unchecked (review, 2026-11-20; noted in MEMBERS.md).
pub const MADE_UP_EMAIL_DOMAIN: &str = "members.invalid";

/// A connection's account domain, if it is a plain lower-case host name.
pub fn domain_ok(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// The integration for a kind, if it can make accounts here: a built-in
/// file, or a plugin's that holds `manage_app_accounts` for that kind.
pub fn account_maker(db: &Connection, kind: &str) -> rusqlite::Result<Option<Integration>> {
    for item in registry::available(db)? {
        if !item.on || item.integration.key != kind || item.integration.accounts.is_none() {
            continue;
        }
        let may = match &item.source {
            Source::BuiltIn => true,
            // A form-made file has no way to make accounts.
            Source::Custom => false,
            Source::Plugin(plugin) => allowed(
                db,
                &Holder::Plugin(plugin.clone()),
                Capability::ManageAppAccounts,
                &registry::kind_target(kind),
            )?,
        };
        return Ok(may.then_some(item.integration));
    }
    Ok(None)
}

/// Every app connection that can make accounts.
pub fn offers(db: &Connection) -> rusqlite::Result<Vec<AppOffer>> {
    let rows: Vec<(i64, String, String, String)> = db
        .prepare(
            "SELECT c.id, c.name, c.kind, COALESCE(a.address, c.public_address, '')
             FROM app_connections c
             LEFT JOIN apps a ON a.id = c.app_id ORDER BY c.name, c.id",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = Vec::new();
    for (id, name, kind, address) in rows {
        if account_maker(db, &kind)?.is_some() {
            found.push(AppOffer {
                connection_id: id,
                name,
                address,
                matrix: is_matrix(&kind),
            });
        }
    }
    Ok(found)
}

/// Saves which apps an invite makes accounts in (only ones that can).
pub fn set_invite_apps(db: &Connection, invite: i64, apps: &[i64]) -> rusqlite::Result<()> {
    let can: Vec<i64> = offers(db)?
        .iter()
        .map(|offer| offer.connection_id)
        .collect();
    for app in apps.iter().filter(|app| can.contains(app)) {
        db.execute(
            "INSERT OR IGNORE INTO invite_apps (invite_id, connection_id) VALUES (?1, ?2)",
            (invite, app),
        )?;
    }
    Ok(())
}

/// Replaces the apps an invite makes accounts in and what it chose for each
/// (an invite edited in place). Accounts already made are not touched.
pub fn replace_invite_apps(
    db: &Connection,
    invite: i64,
    apps: &[i64],
    options: &[(i64, Vec<(String, String)>)],
) -> rusqlite::Result<()> {
    db.execute("DELETE FROM invite_apps WHERE invite_id = ?1", [invite])?;
    db.execute(
        "DELETE FROM invite_app_options WHERE invite_id = ?1",
        [invite],
    )?;
    set_invite_apps(db, invite, apps)?;
    for (connection, chosen) in options {
        set_invite_options(db, invite, *connection, chosen)?;
    }
    Ok(())
}

/// The apps an invite makes accounts in (that still can).
pub fn invite_apps(db: &Connection, invite: i64) -> rusqlite::Result<Vec<AppOffer>> {
    let named: Vec<i64> = db
        .prepare("SELECT connection_id FROM invite_apps WHERE invite_id = ?1")?
        .query_map([invite], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(offers(db)?
        .into_iter()
        .filter(|offer| named.contains(&offer.connection_id))
        .collect())
}

/// What an invite may choose for one app's accounts, for the make form.
#[derive(Debug, Clone)]
pub struct AppChoices {
    pub connection_id: i64,
    pub name: String,
    pub choices: Vec<crate::integrations::AccountChoice>,
    /// The app can say which libraries an account opens.
    pub libraries: bool,
}

/// The apps that can make accounts and let an invite choose something for
/// them (Jellyfin: downloads, live TV, devices, libraries).
pub fn app_choices(db: &Connection) -> rusqlite::Result<Vec<AppChoices>> {
    let rows: Vec<(i64, String, String)> = db
        .prepare("SELECT id, name, kind FROM app_connections ORDER BY name, id")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = Vec::new();
    for (connection_id, name, kind) in rows {
        let options = account_maker(db, &kind)?
            .and_then(|integration| integration.accounts)
            .and_then(|accounts| accounts.options);
        if let Some(options) = options {
            found.push(AppChoices {
                connection_id,
                name,
                libraries: options.libraries.is_some(),
                choices: options.choices,
            });
        }
    }
    Ok(found)
}

/// Saves what an invite chose for one app's accounts, replacing an earlier
/// choice. Only for apps the invite names; the values are checked again
/// when they are sent (see [`crate::integrations::apply_options`]).
pub fn set_invite_options(
    db: &Connection,
    invite: i64,
    connection: i64,
    chosen: &[(String, String)],
) -> rusqlite::Result<()> {
    let named: bool = db
        .prepare("SELECT 1 FROM invite_apps WHERE invite_id = ?1 AND connection_id = ?2")?
        .exists((invite, connection))?;
    if !named {
        return Ok(());
    }
    for (key, value) in chosen {
        db.execute(
            "INSERT OR REPLACE INTO invite_app_options (invite_id, connection_id, key, value)
             VALUES (?1, ?2, ?3, ?4)",
            (invite, connection, key, value),
        )?;
    }
    Ok(())
}

/// What a new invite starts with for each app, as (connection, key, value):
/// the choices an admin saved as the defaults.
pub fn invite_defaults(db: &Connection) -> rusqlite::Result<Vec<(i64, String, String)>> {
    db.prepare("SELECT connection_id, key, value FROM connection_invite_defaults")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

/// Saves `chosen` as what new invites start with for one app, replacing the
/// earlier defaults; an empty list puts the app's own defaults back.
pub fn set_invite_defaults(
    db: &Connection,
    connection: i64,
    chosen: &[(String, String)],
) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM connection_invite_defaults WHERE connection_id = ?1",
        [connection],
    )?;
    for (key, value) in chosen {
        db.execute(
            "INSERT INTO connection_invite_defaults (connection_id, key, value)
             SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM app_connections WHERE id = ?1)",
            (connection, key, value),
        )?;
    }
    Ok(())
}

/// The apps each invite makes accounts in, as (invite, app name), for the
/// list of waiting invites.
pub fn apps_by_invite(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT a.invite_id, c.name FROM invite_apps a
         JOIN app_connections c ON c.id = a.connection_id ORDER BY c.name",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// The apps an invite named and each stored choice as (connection, key, value).
pub type InviteTemplate = (Vec<i64>, Vec<(i64, String, String)>);

/// What invite `invite` named and chose, to fill the make form again.
pub fn invite_template(db: &Connection, invite: i64) -> rusqlite::Result<InviteTemplate> {
    let apps = db
        .prepare("SELECT connection_id FROM invite_apps WHERE invite_id = ?1")?
        .query_map([invite], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let options = db
        .prepare("SELECT connection_id, key, value FROM invite_app_options WHERE invite_id = ?1")?
        .query_map([invite], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((apps, options))
}

/// What the invite a member joined with chose for their account in an app.
pub fn invite_options(
    db: &Connection,
    account: i64,
    connection: i64,
) -> rusqlite::Result<Vec<(String, String)>> {
    db.prepare(
        "SELECT o.key, o.value FROM invite_app_options o
         JOIN invite_uses u ON u.invite_id = o.invite_id
         WHERE u.account_id = ?1 AND o.connection_id = ?2 ORDER BY o.key",
    )?
    .query_map((account, connection), |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// How to reach a connection to make or remove accounts.
pub fn reach(
    db: &Connection,
    sealer: &WidgetSealer,
    connection: i64,
) -> rusqlite::Result<Option<AppReach>> {
    let kind: Option<String> = db
        .prepare("SELECT kind FROM app_connections WHERE id = ?1")?
        .query_row([connection], |row| row.get(0))
        .optional()?;
    let Some(kind) = kind else {
        return Ok(None);
    };
    let Some(integration) = account_maker(db, &kind)? else {
        return Ok(None);
    };
    let Some((target, key)) = crate::connections::target(db, sealer, connection)? else {
        return Ok(None);
    };
    let key = key.ok().flatten().unwrap_or_default();
    let domain: Option<String> = db
        .prepare("SELECT account_domain FROM app_connections WHERE id = ?1")?
        .query_row([connection], |row| row.get(0))
        .optional()?
        .flatten();
    Ok(Some(AppReach {
        integration,
        target,
        key,
        domain: domain
            .filter(|domain| domain_ok(domain))
            .unwrap_or_default(),
    }))
}

/// Makes an account in an app and keeps a note of it. Gives the problem's
/// Makes a member's account in an app and keeps a note of it. Gives the
/// problem's words if it couldn't, or whether the app was sent the password
/// (not for apps that invite by email, like Vaultwarden: no password is
/// shown to the member then; review, 2026-11-20). The name made there is the member's
/// username in lower case, checked by [`app_name`]; the email is their
/// confirmed one, else a made-up `.invalid` one (step 45d).
pub async fn make_account(
    db: &Db,
    sealer: &WidgetSealer,
    account: i64,
    username: &str,
    password: &str,
    connection: i64,
    now: i64,
) -> Result<Result<bool, String>, AuthError> {
    let sealer = sealer.clone();
    let found = db
        .read(move |db| {
            let email: Option<(Option<String>, bool)> = db
                .prepare("SELECT email, email_confirmed FROM accounts WHERE id = ?1")?
                .query_row([account], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            Ok((reach(db, &sealer, connection)?, email))
        })
        .await
        .map_err(AuthError::Db)?;
    let (Some(reach), email) = found else {
        return Ok(Err(GONE.to_string()));
    };
    let accounts = reach.integration.accounts.as_ref();
    let reserved = accounts
        .map(|accounts| accounts.reserved.as_slice())
        .unwrap_or(&[]);
    let spaces_ok = accounts.is_some_and(|accounts| accounts.spaces_in_login);
    let Some(name) = app_name(username, reserved, spaces_ok) else {
        return Ok(Err(crate::widgets::Problem::NameUnfit.to_stored()));
    };
    let confirmed = email
        .and_then(|(email, confirmed)| email.filter(|_| confirmed))
        .filter(|email| !email.is_empty());
    if accounts.is_some_and(|accounts| accounts.confirmed_email_only) && confirmed.is_none() {
        return Ok(Err(crate::widgets::Problem::EmailNeeded.to_stored()));
    }
    // A made-up address never has a space: "john_smith@members.invalid".
    let email = confirmed.unwrap_or_else(|| {
        [
            crate::auth::login_form(&name).as_str(),
            "@",
            MADE_UP_EMAIL_DOMAIN,
        ]
        .concat()
    });
    // `{domain}` only when the connection has one: a file that uses it with
    // none set is refused rather than making `name@`.
    let uses_domain = accounts.is_some_and(|accounts| {
        accounts.create.path.contains("{domain}")
            || accounts
                .login
                .as_deref()
                .is_some_and(|login| login.contains("{domain}"))
            || accounts
                .create
                .domain_id
                .as_ref()
                .is_some_and(|domain| domain.body.contains("{domain}"))
            || accounts
                .create
                .body
                .as_deref()
                .is_some_and(|body| body.contains("{domain}"))
            || accounts
                .create
                .body_form
                .as_ref()
                .is_some_and(|form| form.values().any(|value| value.contains("{domain}")))
    });
    if uses_domain && reach.domain.is_empty() {
        return Ok(Err(crate::widgets::Problem::DomainNeeded.to_stored()));
    }
    let values = crate::integrations::AccountValues {
        username: &name,
        password,
        email: &email,
        domain: &reach.domain,
    };
    match crate::integrations::make_account(&reach.integration, &reach.target, &reach.key, &values)
        .await
    {
        Err(problem) => {
            if problem == crate::widgets::Problem::Changed {
                eprintln!(
                    "Making an app account for {username} changed an account already in the app; nothing was kept. See Settings → App access."
                );
            }
            Ok(Err(problem.to_stored()))
        }
        Ok(app_id) => {
            // What the invite chose for this account (downloads, libraries):
            // applied before anything is kept. If the app refuses, the
            // account is taken away again and the member is told it failed,
            // so nobody is left with more than the invite gave.
            let chosen = db
                .read(move |db| invite_options(db, account, connection))
                .await
                .map_err(AuthError::Db)?;
            if !chosen.is_empty()
                && accounts.is_some_and(|accounts| accounts.options.is_some())
                && let Err(problem) = crate::integrations::apply_options(
                    &reach.integration,
                    &reach.target,
                    &reach.key,
                    &app_id,
                    &chosen,
                )
                .await
            {
                let _ = crate::integrations::remove_account(
                    &reach.integration,
                    &reach.target,
                    &reach.key,
                    &app_id,
                    &name,
                )
                .await;
                return Ok(Err(problem.to_stored()));
            }
            let sent_password =
                accounts.is_some_and(|accounts| {
                    accounts
                        .create
                        .body
                        .as_deref()
                        .is_some_and(|body| body.contains("{password}"))
                        || accounts.create.body_form.as_ref().is_some_and(|form| {
                            form.values().any(|value| value.contains("{password}"))
                        })
                });
            let username = username.to_string();
            // What the member signs in with: their email (Immich), the
            // file's own `login` (a mailbox is `name@domain`), or the name.
            let login = match accounts {
                Some(accounts) if accounts.needs_email => email,
                Some(accounts) if accounts.login.is_some() => accounts
                    .login
                    .as_deref()
                    .unwrap_or_default()
                    .replace("{username}", &name)
                    .replace("{domain}", &reach.domain),
                _ => name,
            };
            db.call(move |db| {
                // An app may hand an id out again once its account is
                // deleted: a note still holding this id is about an account
                // that is gone, so it goes (it must never lock this one).
                db.execute(
                    "DELETE FROM app_accounts WHERE connection_id = ?1 AND app_id = ?2",
                    (connection, &app_id),
                )?;
                db.execute(
                    "INSERT INTO app_accounts (account_id, username, connection_id, app_id, made_at, app_login)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    (account, &username, connection, &app_id, now, &login),
                )
            })
            .await
            .map_err(AuthError::Db)?;
            Ok(Ok(sent_password))
        }
    }
}

/// An account by its username, exactly as typed when joining.
pub const ACCOUNT_BY_NAME: &str = "SELECT id FROM accounts WHERE username = ?1";

/// An app account that couldn't be made when the member joined: kept as a
/// failed request, so the admin sees it and can make it.
pub fn note_failed_join(
    db: &Connection,
    account: i64,
    connection: i64,
    problem: &str,
    now: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO app_requests (account_id, connection_id, asked_at, state, decided_at, problem)
         VALUES (?1, ?2, ?3, 'failed', ?3, ?4)",
        (account, connection, now, problem),
    )?;
    Ok(())
}

/// The words for "the app or its connection is gone".
pub const GONE: &str = "gone";

/// One account Bottleship made in an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeAccount {
    pub id: i64,
    pub account_id: Option<i64>,
    pub username: String,
    pub connection_id: i64,
    pub app_name: String,
    pub state: String,
    pub problem: Option<String>,
    /// What the member signs in with there (the mailbox address).
    pub login: String,
}

fn made_accounts(db: &Connection, filter: &str, value: i64) -> rusqlite::Result<Vec<MadeAccount>> {
    db.prepare(&format!(
        "SELECT a.id, a.account_id, a.username, a.connection_id, c.name, a.state, a.problem,
                COALESCE(a.app_login, a.username)
         FROM app_accounts a JOIN app_connections c ON c.id = a.connection_id
         WHERE {filter} ORDER BY c.name, a.id"
    ))?
    .query_map([value], |row| {
        Ok(MadeAccount {
            id: row.get(0)?,
            account_id: row.get(1)?,
            username: row.get(2)?,
            connection_id: row.get(3)?,
            app_name: row.get(4)?,
            state: row.get(5)?,
            problem: row.get(6)?,
            login: row.get(7)?,
        })
    })?
    .collect()
}

/// A member's app accounts.
pub fn accounts_of(db: &Connection, account: i64) -> rusqlite::Result<Vec<MadeAccount>> {
    made_accounts(db, "a.account_id = ?1", account)
}

/// Accounts that couldn't be removed (their member is gone).
pub fn failed_removals(db: &Connection) -> rusqlite::Result<Vec<MadeAccount>> {
    made_accounts(
        db,
        "(a.state = 'remove_failed' OR a.account_id IS NULL) AND a.state != 'lock_by_hand' AND ?1 = ?1",
        0,
    )
}

/// Accounts an admin still has to lock by hand in the app (the key can't).
/// They stay across restarts until an admin presses Done.
pub fn lock_todos(db: &Connection) -> rusqlite::Result<Vec<MadeAccount>> {
    made_accounts(db, "a.state = 'lock_by_hand' AND ?1 = ?1", 0)
}

/// An admin says a kept account is locked: the to-do goes, logged under the
/// admin who pressed Done. Gives false if there was no such to-do.
pub fn lock_done(
    db: &Connection,
    id: i64,
    now: i64,
    actor: Option<i64>,
    from: std::net::IpAddr,
) -> rusqlite::Result<bool> {
    let todo = lock_todos(db)?.into_iter().find(|todo| todo.id == id);
    let Some(todo) = todo else {
        return Ok(false);
    };
    db.execute(
        "DELETE FROM app_accounts WHERE id = ?1 AND state = 'lock_by_hand'",
        [id],
    )?;
    log(
        db,
        now,
        actor,
        from,
        &log_words(&todo.login, &todo.app_name),
        LOCK_DONE,
    )?;
    Ok(true)
}

/// How removing an app account went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Gone from the app; the note went.
    Removed,
    /// The app couldn't; the note stays marked, to try again.
    Failed,
    /// Bottleship can't lock it: the admin has a to-do (nothing was sent).
    ByHand,
}

impl Removal {
    /// Everything done, nothing left for an admin.
    pub fn done(self) -> bool {
        self == Self::Removed
    }
}

/// Removes one account Bottleship made: gone from the app, the note goes;
/// otherwise the note stays, marked, with the problem. Logged under `actor`.
pub async fn remove_account(
    db: &Db,
    sealer: &WidgetSealer,
    made: &MadeAccount,
    actor: Option<i64>,
    from: std::net::IpAddr,
) -> Result<Removal, AuthError> {
    let (connection, sealer) = (made.connection_id, sealer.clone());
    let found = db
        .read(move |db| reach(db, &sealer, connection))
        .await
        .map_err(AuthError::Db)?;
    let by_hand = found.as_ref().is_some_and(|reach| {
        reach.integration.accounts.as_ref().is_some_and(|accounts| {
            accounts.remove.style == crate::integrations::RemoveStyle::ByHand
        })
    });
    let result = match found {
        None => Err(GONE.to_string()),
        // Nothing is sent: the key can only make accounts.
        Some(_) if by_hand => Ok(()),
        Some(reach) => {
            let app_id: String = {
                let id = made.id;
                db.read(move |db| {
                    db.query_row(
                        "SELECT app_id FROM app_accounts WHERE id = ?1",
                        [id],
                        |row| row.get(0),
                    )
                })
                .await
                .map_err(AuthError::Db)?
            };
            // The name as the app was given it (see `app_name`).
            let spaces_ok = reach
                .integration
                .accounts
                .as_ref()
                .is_some_and(|accounts| accounts.spaces_in_login);
            let name_there = if spaces_ok {
                made.username.to_lowercase()
            } else {
                crate::auth::login_form(&made.username).to_lowercase()
            };
            crate::integrations::remove_account(
                &reach.integration,
                &reach.target,
                &reach.key,
                &app_id,
                &name_there,
            )
            .await
            .map_err(|problem| problem.to_stored())
        }
    };
    let id = made.id;
    let removal = match (&result, by_hand) {
        (Ok(()), true) => Removal::ByHand,
        (Ok(()), false) => Removal::Removed,
        (Err(_), _) => Removal::Failed,
    };
    let words = log_words(&made.username, &made.app_name);
    let now = jiff::Timestamp::now().as_second();
    db.call(move |db| {
        let outcome = match &result {
            Ok(()) if by_hand => {
                // Kept, as a to-do that survives restarts.
                db.execute(
                    "UPDATE app_accounts SET state = 'lock_by_hand', problem = NULL WHERE id = ?1",
                    [id],
                )?;
                LOCK_BY_HAND
            }
            Ok(()) => {
                db.execute("DELETE FROM app_accounts WHERE id = ?1", [id])?;
                REMOVED
            }
            Err(problem) => {
                db.execute(
                    "UPDATE app_accounts SET state = 'remove_failed', problem = ?1 WHERE id = ?2",
                    (problem, id),
                )?;
                REMOVE_FAILED
            }
        };
        log(db, now, actor, from, &words, outcome)
    })
    .await
    .map_err(AuthError::Db)?;
    Ok(removal)
}

/// Every person's app accounts as app names, in name order: which apps each
/// has an account in (any state: a kept or half-removed account is still
/// there).
pub fn app_names_by_account(
    db: &Connection,
) -> rusqlite::Result<std::collections::HashMap<i64, Vec<String>>> {
    let mut by: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
    let mut statement = db.prepare(
        "SELECT DISTINCT a.account_id, c.name FROM app_accounts a
           JOIN app_connections c ON c.id = a.connection_id
          WHERE a.account_id IS NOT NULL ORDER BY c.name",
    )?;
    for row in statement.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })? {
        let (account, name) = row?;
        by.entry(account).or_default().push(name);
    }
    Ok(by)
}

/// The invite a person came in with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteOf {
    /// When it was made (seconds).
    pub made_at: i64,
    /// Who made it, while that account exists.
    pub maker: Option<String>,
    /// Over: used up, cancelled or out of time, so it is in the Ended list.
    pub ended: bool,
}

/// The invite each person joined with. People added by hand have none.
pub fn invites_of_accounts(
    db: &Connection,
    now: i64,
) -> rusqlite::Result<std::collections::HashMap<i64, InviteOf>> {
    let mut by = std::collections::HashMap::new();
    let mut statement = db.prepare(
        "SELECT u.account_id, i.made_at, (SELECT username FROM accounts WHERE id = i.made_by),
                i.used_at IS NOT NULL OR i.cancelled_at IS NOT NULL OR i.expires_at <= ?1
           FROM invite_uses u JOIN invites i ON i.id = u.invite_id
          WHERE u.account_id IS NOT NULL ORDER BY u.used_at, u.rowid",
    )?;
    for row in statement.query_map([now], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            InviteOf {
                made_at: row.get(1)?,
                maker: row.get(2)?,
                ended: row.get(3)?,
            },
        ))
    })? {
        let (account, invite) = row?;
        by.insert(account, invite);
    }
    Ok(by)
}

/// How many invites still waiting would also make an account in this app.
pub fn waiting_invites_using(db: &Connection, connection: i64, now: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT COUNT(*) FROM invite_apps a JOIN invites i ON i.id = a.invite_id
          WHERE a.connection_id = ?1 AND i.used_at IS NULL
            AND i.cancelled_at IS NULL AND i.expires_at > ?2",
        (connection, now),
        |row| row.get(0),
    )
}

/// Whether Bottleship can set a new password in this app's account (the
/// app's file has a password call).
pub fn password_supported(db: &Connection, connection: i64) -> rusqlite::Result<bool> {
    let kind: Option<String> = db
        .prepare("SELECT kind FROM app_connections WHERE id = ?1")?
        .query_row([connection], |row| row.get(0))
        .optional()?;
    let Some(kind) = kind else {
        return Ok(false);
    };
    Ok(account_maker(db, &kind)?
        .and_then(|integration| integration.accounts)
        .is_some_and(|accounts| accounts.password.is_some()))
}

/// How setting a new password in one app account went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewPassword {
    /// Set in the app. The password is for the admin to see once; Bottleship
    /// keeps nothing of it.
    Set(String),
    /// This app has no way to do it, or its connection is gone.
    NotPossible,
    /// The app refused or could not be reached: the problem's words.
    Failed(String),
}

/// Sets a new random password in one account Bottleship made, for an admin
/// to read out once. Logged under `actor` (never with the password).
pub async fn set_new_password(
    db: &Db,
    sealer: &WidgetSealer,
    made: &MadeAccount,
    actor: Option<i64>,
    from: std::net::IpAddr,
) -> Result<NewPassword, AuthError> {
    let (connection, sealer) = (made.connection_id, sealer.clone());
    let found = db
        .read(move |db| reach(db, &sealer, connection))
        .await
        .map_err(AuthError::Db)?;
    let Some(reach) = found else {
        return Ok(NewPassword::NotPossible);
    };
    if made.state != "made"
        || reach
            .integration
            .accounts
            .as_ref()
            .is_none_or(|accounts| accounts.password.is_none())
    {
        return Ok(NewPassword::NotPossible);
    }
    let app_id: String = {
        let id = made.id;
        db.read(move |db| {
            db.query_row(
                "SELECT app_id FROM app_accounts WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
        })
        .await
        .map_err(AuthError::Db)?
    };
    let password = new_password().ok_or(AuthError::Interrupted)?;
    let result = crate::integrations::set_account_password(
        &reach.integration,
        &reach.target,
        &reach.key,
        &app_id,
        &password,
    )
    .await;
    let words = log_words(&made.username, &made.app_name);
    let now = jiff::Timestamp::now().as_second();
    let outcome = if result.is_ok() {
        PASSWORD_SET
    } else {
        PASSWORD_FAILED
    };
    db.call(move |db| log(db, now, actor, from, &words, outcome))
        .await
        .map_err(AuthError::Db)?;
    Ok(match result {
        Ok(()) => NewPassword::Set(password),
        Err(problem) => NewPassword::Failed(problem.to_stored()),
    })
}

/// Log words for how it went.
pub const MADE: &str = "made";
pub const REMOVED: &str = "removed";
pub const REMOVE_FAILED: &str = "remove failed";
pub const LOCK_BY_HAND: &str = "to lock by hand";
pub const LOCK_DONE: &str = "locked by hand";
pub const MAKE_FAILED: &str = "make failed";
pub const PASSWORD_SET: &str = "new password";
pub const PASSWORD_FAILED: &str = "new password failed";

/// A random password for an account Bottleship makes: 20 letters and digits
/// with no look-alikes, easy to type on a TV. Every letter equally likely
/// (bytes past a whole number of rounds are thrown away).
pub fn new_password() -> Option<String> {
    const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let fair = 256 - 256 % LETTERS.len();
    let mut out = String::with_capacity(20);
    while out.len() < 20 {
        for byte in crate::auth::random_bytes::<32>().ok()? {
            if usize::from(byte) < fair && out.len() < 20 {
                out.push(LETTERS[usize::from(byte) % LETTERS.len()] as char);
            }
        }
    }
    Some(out)
}

/// Writes an activity log entry about an app account (never a password).
pub fn log(
    db: &Connection,
    now: i64,
    actor: Option<i64>,
    from: std::net::IpAddr,
    words: &str,
    result: &str,
) -> rusqlite::Result<()> {
    crate::auth::record_token_use(
        db,
        now,
        crate::auth::Event::SettingChanged,
        actor,
        from,
        LOG_SUBJECT,
        Some((result, words)),
    )
}

/// The sealing purpose of a made account's one-time password.
pub const REQUEST_PASSWORD: &str = "app-request";

/// Makes a member's account in an app with a new random password, kept
/// sealed (as a "made" request) until they have seen it once. Used when
/// joining with an invite: the member's Bottleship password never goes to
/// an app (review, 2026-11-18: an ungated app's weaker sign-in would have
/// let it be guessed there).
#[allow(clippy::too_many_arguments)]
pub async fn make_with_new_password(
    db: &Db,
    widget_sealer: &WidgetSealer,
    git_sealer: &crate::auth::GitSealer,
    account: i64,
    username: &str,
    connection: i64,
    from: std::net::IpAddr,
    now: i64,
) -> Result<bool, AuthError> {
    let password = new_password().ok_or(AuthError::Interrupted)?;
    let made = make_account(
        db,
        widget_sealer,
        account,
        username,
        &password,
        connection,
        now,
    )
    .await?;
    let request = db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_requests (account_id, connection_id, asked_at, state, decided_at)
                 VALUES (?1, ?2, ?3, 'working', ?3)",
                (account, connection, now),
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .map_err(AuthError::Db)?;
    let (state, sealed, problem) = match made {
        Ok(true) => {
            let sealed = git_sealer
                .seal(request, REQUEST_PASSWORD, &password)
                .map_err(|_| AuthError::Interrupted)?;
            ("made", Some(sealed), None)
        }
        Ok(false) => ("made", None, None),
        Err(problem) => ("failed", None, Some(problem)),
    };
    let ok = state == "made";
    let words = [username, " → ", &connection.to_string()].concat();
    db.call(move |db| {
        decide(
            db,
            request,
            state,
            sealed.as_deref(),
            problem.as_deref(),
            now,
        )?;
        log(
            db,
            now,
            Some(account),
            from,
            &words,
            if ok { MADE } else { MAKE_FAILED },
        )
    })
    .await
    .map_err(AuthError::Db)?;
    Ok(ok)
}

/// Claims a request before making its account, so two admins can't both
/// make it (review, 2026-11-18). Gives false if it wasn't open or failed.
pub fn claim(db: &Connection, request: i64) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "UPDATE app_requests SET state = 'working' WHERE id = ?1 AND state IN ('open', 'failed')",
        [request],
    )? == 1)
}

/// One request, as the admin and the member see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: i64,
    pub account_id: i64,
    pub username: String,
    pub connection_id: i64,
    pub app_name: String,
    pub state: String,
    pub asked_at: i64,
    pub problem: Option<String>,
    pub has_password: bool,
    /// What the member signs in to the app with, once it's made (step 45d).
    pub app_login: Option<String>,
    /// The app is a Matrix server.
    pub matrix: bool,
}

fn requests_where(db: &Connection, filter: &str, value: i64) -> rusqlite::Result<Vec<Request>> {
    db.prepare(&format!(
        "SELECT r.id, r.account_id, a.username, r.connection_id, c.name, r.state, r.asked_at,
                r.problem, r.password_sealed IS NOT NULL,
                (SELECT m.app_login FROM app_accounts m
                 WHERE m.account_id = r.account_id AND m.connection_id = r.connection_id
                 ORDER BY m.id DESC LIMIT 1),
                c.kind
         FROM app_requests r JOIN accounts a ON a.id = r.account_id
         JOIN app_connections c ON c.id = r.connection_id
         WHERE {filter} ORDER BY r.asked_at, r.id"
    ))?
    .query_map([value], |row| {
        Ok(Request {
            id: row.get(0)?,
            account_id: row.get(1)?,
            username: row.get(2)?,
            connection_id: row.get(3)?,
            app_name: row.get(4)?,
            state: row.get(5)?,
            asked_at: row.get(6)?,
            problem: row.get(7)?,
            has_password: row.get(8)?,
            app_login: row.get(9)?,
            matrix: is_matrix(&row.get::<_, String>(10)?),
        })
    })?
    .collect()
}

/// Requests in one state.
pub fn requests_of_state(db: &Connection, state: &str) -> rusqlite::Result<Vec<Request>> {
    let all = requests_where(db, "?1 = ?1", 0)?;
    Ok(all
        .into_iter()
        .filter(|request| request.state == state)
        .collect())
}

/// One request.
pub fn request(db: &Connection, id: i64) -> rusqlite::Result<Option<Request>> {
    Ok(requests_where(db, "r.id = ?1", id)?.into_iter().next())
}

/// What the activity log calls these.
pub const LOG_SUBJECT: &str = "app account";

/// The log's words for a request: who and which app.
pub fn log_words(username: &str, app: &str) -> String {
    [username, " → ", app].concat()
}

/// Open requests, oldest first.
pub fn open_requests(db: &Connection) -> rusqlite::Result<Vec<Request>> {
    requests_where(db, "r.state = 'open' AND ?1 = ?1", 0)
}

/// A member's requests.
pub fn requests_of(db: &Connection, account: i64) -> rusqlite::Result<Vec<Request>> {
    requests_where(db, "r.account_id = ?1", account)
}

/// A member asks for an account in an app they have none in. Gives false if
/// they can't (already have one, already asked, or the app can't).
pub fn ask(db: &Connection, account: i64, connection: i64, now: i64) -> rusqlite::Result<bool> {
    let can = offers(db)?
        .iter()
        .any(|offer| offer.connection_id == connection);
    let has = !accounts_of(db, account)?
        .iter()
        .all(|made| made.connection_id != connection);
    // One waiting request per app, a failed one included (the admin can make
    // that one).
    let open = requests_of(db, account)?.iter().any(|request| {
        request.connection_id == connection
            && matches!(request.state.as_str(), "open" | "working" | "failed")
    });
    if !can || has || open {
        return Ok(false);
    }
    db.execute(
        "INSERT INTO app_requests (account_id, connection_id, asked_at) VALUES (?1, ?2, ?3)",
        (account, connection, now),
    )?;
    Ok(true)
}

/// Records how a request ended.
pub fn decide(
    db: &Connection,
    request: i64,
    state: &str,
    password_sealed: Option<&[u8]>,
    problem: Option<&str>,
    now: i64,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE app_requests SET state = ?1, decided_at = ?2, password_sealed = ?3, problem = ?4
         WHERE id = ?5 AND state IN ('open', 'failed', 'working')",
        (state, now, password_sealed, problem, request),
    )?;
    Ok(())
}

/// The member has seen their one-time password: it goes.
pub fn forget_password(
    db: &Connection,
    request: i64,
    account: i64,
) -> rusqlite::Result<Option<Vec<u8>>> {
    let sealed: Option<Option<Vec<u8>>> = db
        .prepare("SELECT password_sealed FROM app_requests WHERE id = ?1 AND account_id = ?2")?
        .query_row((request, account), |row| row.get(0))
        .optional()?;
    db.execute(
        "UPDATE app_requests SET password_sealed = NULL WHERE id = ?1 AND account_id = ?2",
        (request, account),
    )?;
    Ok(sealed.flatten())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn names_in_apps_are_lower_case_plain_and_never_reserved() {
        assert_eq!(app_name("Robin", &[], false).as_deref(), Some("robin"));
        assert_eq!(
            app_name("robin.smith-2_x", &[], false).as_deref(),
            Some("robin.smith-2_x")
        );
        for bad in [
            "",
            "admin",
            "Admin",
            "ROOT",
            "postmaster",
            "robin@home",
            "a/b",
            ".robin",
            "-robin",
            "robin.",
            "ro..bin",
            "Zoë",
            "名前",
            "robin:x",
            "robin%2F",
        ] {
            assert_eq!(app_name(bad, &[], false), None, "{bad}");
        }
        assert_eq!(app_name(&"x".repeat(33), &[], false), None);
        assert_eq!(app_name("guest", &["Guest".to_string()], false), None);
        // Spaces (Jellyfin names, 2026-12-13): kept only where the app takes
        // them, otherwise the space-free form.
        assert_eq!(
            app_name("John Smith", &[], true).as_deref(),
            Some("john smith")
        );
        assert_eq!(
            app_name("John Smith", &[], false).as_deref(),
            Some("john_smith")
        );
    }

    #[test]
    fn account_domains_are_plain_host_names() {
        for good in [
            "example.com",
            "matrix.example.com",
            "a-b.example",
            "localhost",
        ] {
            assert!(domain_ok(good), "{good}");
        }
        for bad in [
            "",
            "Example.com",
            "-a.com",
            "a-.com",
            "a..com",
            "a.com/x",
            "a.com:8448",
            "a com",
            ".com",
        ] {
            assert!(!domain_ok(bad), "{bad}");
        }
    }

    #[test]
    fn request_passwords_are_long_and_plain() {
        let one = new_password().unwrap();
        assert_eq!(one.len(), 20);
        assert!(
            one.chars()
                .all(|c| c.is_ascii_alphanumeric() && !"0O1lIi".contains(c))
        );
        assert_ne!(one, new_password().unwrap());
    }

    // ----- Stalwart mailboxes (step 45, f132) --------------------------------

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A pretend Stalwart: a domain query finds domain `b`; anything else
    /// makes account `k`. Counts the requests.
    async fn pretend_stalwart() -> (String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 16384];
                let n = tcp.read(&mut buffer).await.unwrap_or(0);
                counted.fetch_add(1, Ordering::SeqCst);
                let request = String::from_utf8_lossy(&buffer[..n]).to_string();
                let body = if request.contains("x:Domain/query") {
                    r#"{"methodResponses":[["x:Domain/query",{"ids":["b"]},"c1"]]}"#
                } else {
                    r#"{"methodResponses":[["x:Account/set",{"created":{"new":{"id":"k"}}},"c1"]]}"#
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tcp.write_all(reply.as_bytes()).await;
            }
        });
        (format!("http://127.0.0.1:{port}"), count)
    }

    struct Setup {
        db: Db,
        sealer: WidgetSealer,
        connection: i64,
        requests: Arc<AtomicUsize>,
        _folder: tempfile::TempDir,
    }

    async fn setup(kind: &str, domain: Option<&str>) -> Setup {
        let folder = tempfile::tempdir().unwrap();
        let db = crate::db::open(&crate::config::Config::with_data_dir(folder.path()))
            .await
            .unwrap();
        let sealer = WidgetSealer::for_tests();
        let (address, requests) = pretend_stalwart().await;
        let (kind, domain, sealer2) =
            (kind.to_string(), domain.map(str::to_string), sealer.clone());
        let connection = db
            .call(move |db| {
                db.execute(
                    "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, rank)
                     VALUES (1, 'Robin1234', 'robin1234', 'hash', 'member', 10, 'user')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO app_connections (name, kind, address, created_at, account_domain)
                     VALUES ('Mail', ?1, ?2, 1, ?3)",
                    (&kind, &address, &domain),
                )?;
                let id = db.last_insert_rowid();
                let sealed = sealer2.seal_connection(id, "the-key").unwrap();
                db.execute(
                    "UPDATE app_connections SET secret = ?1, secret_for = ?2 WHERE id = ?3",
                    (&sealed, &address, id),
                )?;
                Ok(id)
            })
            .await
            .unwrap();
        Setup {
            db,
            sealer,
            connection,
            requests,
            _folder: folder,
        }
    }

    #[tokio::test]
    async fn a_mailbox_shows_its_address_and_needs_no_confirmed_email() {
        let setup = setup("stalwart", Some("example.org")).await;
        // The member has no email at all, and still gets a mailbox.
        let made = make_account(
            &setup.db,
            &setup.sealer,
            1,
            "Robin1234",
            "pw-1234567",
            setup.connection,
            100,
        )
        .await
        .unwrap();
        assert_eq!(made, Ok(true));
        let kept = setup.db.read(|db| accounts_of(db, 1)).await.unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].login, "robin1234@example.org");
        assert_eq!(kept[0].state, "made");
        let app_id: String = setup
            .db
            .read(|db| db.query_row("SELECT app_id FROM app_accounts", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(app_id, "k");
        // It is offered as an app that can make accounts.
        let offered = setup.db.read(offers).await.unwrap();
        assert_eq!(offered.len(), 1);
    }

    #[tokio::test]
    async fn an_id_handed_out_again_drops_the_old_note() {
        let setup = setup("stalwart", Some("example.org")).await;
        make_account(
            &setup.db,
            &setup.sealer,
            1,
            "Robin1234",
            "pw-1234567",
            setup.connection,
            100,
        )
        .await
        .unwrap()
        .unwrap();
        setup
            .db
            .call(|db| {
                db.execute(
                    "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, rank)
                     VALUES (2, 'Nora', 'nora', 'hash', 'member', 10, 'user')",
                    [],
                )
            })
            .await
            .unwrap();
        // The pretend Stalwart hands out id `k` again: Robin's note is about
        // an account that is gone, so it must never lock Nora's.
        make_account(
            &setup.db,
            &setup.sealer,
            2,
            "Nora",
            "pw-1234567",
            setup.connection,
            101,
        )
        .await
        .unwrap()
        .unwrap();
        let rows: Vec<(Option<i64>, String)> = setup
            .db
            .read(|db| {
                db.prepare("SELECT account_id, app_id FROM app_accounts")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .await
            .unwrap();
        assert_eq!(rows, vec![(Some(2), "k".to_string())]);
    }

    #[tokio::test]
    async fn a_mailbox_needs_the_account_domain_and_reserved_names_get_none() {
        let setup = setup("stalwart", None).await;
        let made = make_account(
            &setup.db,
            &setup.sealer,
            1,
            "Robin1234",
            "pw-1234567",
            setup.connection,
            100,
        )
        .await
        .unwrap();
        assert_eq!(made, Err("domain_needed".to_string()));
        assert_eq!(
            setup.requests.load(Ordering::SeqCst),
            0,
            "nothing was asked"
        );
        let setup = setup_again("example.org").await;
        for name in ["postmaster", "Info", "BOTTLESHIP", "dmarc", "admin"] {
            let made = make_account(
                &setup.db,
                &setup.sealer,
                1,
                name,
                "pw-1234567",
                setup.connection,
                100,
            )
            .await
            .unwrap();
            assert_eq!(made, Err("name_unfit".to_string()), "{name}");
        }
        assert_eq!(
            setup.requests.load(Ordering::SeqCst),
            0,
            "nothing was asked"
        );
    }

    async fn setup_again(domain: &str) -> Setup {
        setup("stalwart", Some(domain)).await
    }

    fn removal_of(
        setup: &Setup,
        made: &MadeAccount,
    ) -> impl std::future::Future<Output = Result<Removal, AuthError>> {
        let (db, sealer, made) = (setup.db.clone(), setup.sealer.clone(), made.clone());
        async move { remove_account(&db, &sealer, &made, Some(1), "127.0.0.1".parse().unwrap()).await }
    }

    #[tokio::test]
    async fn removing_with_the_create_only_kind_sends_nothing_and_leaves_a_to_do() {
        let setup = setup("stalwart", Some("example.org")).await;
        make_account(
            &setup.db,
            &setup.sealer,
            1,
            "Robin1234",
            "pw-1234567",
            setup.connection,
            100,
        )
        .await
        .unwrap()
        .unwrap();
        let before = setup.requests.load(Ordering::SeqCst);
        let made = setup
            .db
            .read(|db| accounts_of(db, 1))
            .await
            .unwrap()
            .remove(0);
        assert_eq!(removal_of(&setup, &made).await.unwrap(), Removal::ByHand);
        assert_eq!(
            setup.requests.load(Ordering::SeqCst),
            before,
            "no request at all"
        );
        // The to-do is there, not among the failed removals, and stays.
        let (todos, failed) = setup
            .db
            .read(|db| Ok((lock_todos(db)?, failed_removals(db)?)))
            .await
            .unwrap();
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].login, "robin1234@example.org");
        assert_eq!(todos[0].state, "lock_by_hand");
        assert!(failed.is_empty());
        // Even once the member is gone (the row's account empties).
        setup
            .db
            .call(|db| db.execute("UPDATE app_accounts SET account_id = NULL", []))
            .await
            .unwrap();
        assert_eq!(setup.db.read(lock_todos).await.unwrap().len(), 1);
        assert!(setup.db.read(failed_removals).await.unwrap().is_empty());
        // Done closes it, and it is logged under the admin who pressed it.
        let id = todos[0].id;
        let closed = setup
            .db
            .call(move |db| lock_done(db, id, 200, Some(1), "127.0.0.1".parse().unwrap()))
            .await
            .unwrap();
        assert!(closed);
        assert!(setup.db.read(lock_todos).await.unwrap().is_empty());
        let again = setup
            .db
            .call(move |db| lock_done(db, id, 201, Some(1), "127.0.0.1".parse().unwrap()))
            .await
            .unwrap();
        assert!(!again, "a second Done finds nothing");
        let logged: i64 = setup
            .db
            .read(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM activity WHERE actor_id = 1 AND subject = 'app account'
                       AND before = 'locked by hand' AND after LIKE 'robin1234@example.org%'",
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(logged, 1);
    }

    #[tokio::test]
    async fn a_name_kept_after_a_by_hand_removal_is_refused_when_the_member_comes_back() {
        // Stalwart still has the mailbox: the create comes back taken.
        let setup = setup("stalwart", Some("example.org")).await;
        // Swap the pretend app for one that says taken.
        let address = {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut tcp, _)) = listener.accept().await {
                    let mut buffer = vec![0u8; 16384];
                    let n = tcp.read(&mut buffer).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..n]).to_string();
                    let body = if request.contains("x:Domain/query") {
                        r#"{"methodResponses":[["x:Domain/query",{"ids":["b"]},"c1"]]}"#
                    } else {
                        r#"{"methodResponses":[["x:Account/set",{"notCreated":{"new":{"type":"primaryKeyViolation","properties":["email"],"objectId":{"object":"Account","id":"k"}}}},"c1"]]}"#
                    };
                    let reply = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = tcp.write_all(reply.as_bytes()).await;
                }
            });
            format!("http://127.0.0.1:{port}")
        };
        let (connection, sealer) = (setup.connection, setup.sealer.clone());
        setup
            .db
            .call(move |db| {
                let sealed = sealer.seal_connection(connection, "the-key").unwrap();
                db.execute(
                    "UPDATE app_connections SET address = ?1, secret = ?2, secret_for = ?1 WHERE id = ?3",
                    (&address, &sealed, connection),
                )
            })
            .await
            .unwrap();
        let made = make_account(
            &setup.db,
            &setup.sealer,
            1,
            "Robin1234",
            "pw-1234567",
            setup.connection,
            100,
        )
        .await
        .unwrap();
        assert_eq!(made, Err("taken".to_string()));
        // The admin's page words say why, plainly: a kept mailbox.
        let words = crate::widgets::Problem::from_stored("taken")
            .text()
            .say(crate::web::text::Language::English);
        assert!(
            words.contains("removed before") && words.contains("kept"),
            "{words}"
        );
        // Nothing was kept as the member's.
        assert!(
            setup
                .db
                .read(|db| accounts_of(db, 1))
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn the_new_state_survives_the_migration_from_older_rows() {
        // The table is rebuilt for the new state: rows from before are kept.
        let mut connection = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate_to(&mut connection, 69).unwrap();
        connection
            .execute_batch(
                "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at, rank)
                    VALUES (1, 'robin', 'robin', 'h', 'member', 1, 'user');
                 INSERT INTO app_connections (name, kind, address, created_at)
                    VALUES ('Mail', 'stalwart', 'http://127.0.0.1:1', 1);
                 INSERT INTO app_accounts (account_id, username, connection_id, app_id, made_at, state, problem, app_login)
                    VALUES (1, 'robin', 1, 'k', 5, 'remove_failed', 'refused', 'robin@example.org');",
            )
            .unwrap();
        crate::db::migrate(&mut connection).unwrap();
        let row: (String, String, String) = connection
            .query_row(
                "SELECT state, problem, app_login FROM app_accounts",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            row,
            (
                "remove_failed".into(),
                "refused".into(),
                "robin@example.org".into()
            )
        );
        connection
            .execute("UPDATE app_accounts SET state = 'lock_by_hand'", [])
            .unwrap();
        assert!(
            connection
                .execute("UPDATE app_accounts SET state = 'bogus'", [])
                .is_err()
        );
    }
}
