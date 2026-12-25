//! The account and session helpers `Auth` uses (#138: split out of
//! `auth/service.rs`, unchanged). Private to `service`.

use super::*;

/// A hash of a throwaway random password, made once, used to spend the same
/// time on unknown usernames as on real ones.
pub(super) fn decoy_hash() -> Option<&'static str> {
    static DECOY: OnceLock<Option<String>> = OnceLock::new();
    DECOY
        .get_or_init(|| {
            let throwaway = secrets::new_token().ok()?;
            password::hash_password(&throwaway).ok()
        })
        .as_deref()
}

/// Every rule a new account's name and password break, checked without the
/// database, so a form can show all its problems at once. (Creating the
/// account checks them again, and also that the name is free.)
pub fn new_account_problems(
    username: &str,
    password: &str,
    spaces: SpacesAllowed,
) -> (Option<UsernameRefused>, Option<PasswordRefused>) {
    let username = username.trim();
    (
        check_username(username, spaces).err(),
        password::check_new_password(username, password).err(),
    )
}

pub(in crate::auth) fn check_username(
    username: &str,
    spaces: SpacesAllowed,
) -> Result<(), UsernameRefused> {
    if username.is_empty() {
        return Err(UsernameRefused::Empty);
    }
    if username.chars().count() > MAX_USERNAME_CHARS {
        return Err(UsernameRefused::TooLong);
    }
    // Only the ordinary space (U+0020) can ever be allowed: a no-break or
    // ideographic space, or a tab, would make a second "John Smith".
    if username.chars().any(|character| {
        (character != ' ' && character.is_whitespace())
            || character.is_control()
            || is_invisible(character)
    }) {
        return Err(UsernameRefused::BadCharacters);
    }
    if username.contains(' ') {
        if spaces == SpacesAllowed::No {
            return Err(UsernameRefused::SpacesNotAllowed);
        }
        // Pages show a run of spaces as one, so "John  Smith" and
        // "John Smith " would pass for "John Smith".
        if username.starts_with(' ') || username.ends_with(' ') || username.contains("  ") {
            return Err(UsernameRefused::BadCharacters);
        }
    }
    // Letters from one writing system (#17): "Sаm" with a Cyrillic "а"
    // would pass for "Sam". Japanese mixing its own scripts is one system.
    if !unicode_security::MixedScript::is_single_script(username) {
        return Err(UsernameRefused::BadCharacters);
    }
    Ok(())
}

/// Characters that show as nothing, or change how what's around them shows:
/// Unicode's default-ignorable code points and the other invisible format
/// characters (zero-width spaces and joiners, bidi controls, the soft
/// hyphen, variation selectors, tags). "Sam" with a zero-width space after it
/// looks like "Sam" (audit 2026-11-30, #390).
pub(in crate::auth) fn is_invisible(character: char) -> bool {
    matches!(
        u32::from(character),
        0x00AD
            | 0x034F
            | 0x061C
            | 0x0600..=0x0605
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// A name's look-alike-proof form (#17): the same for names that look the
/// same, whatever the case, the Unicode form (an "ö" as one character or
/// two), or the look-alike letters used (Unicode's TR39 "skeleton").
pub(in crate::auth) fn look_alike_key(username: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    // Invisible characters are left out first, so a name stored before they
    // were refused still counts as taken by its look-alike (#390).
    // Spaces go too, so "John Smith" and "JohnSmith" count as the same name.
    let visible: String = username
        .chars()
        .filter(|c| !is_invisible(*c) && *c != ' ')
        .collect();
    let folded: String = visible.nfkc().collect::<String>().to_lowercase();
    unicode_security::skeleton(&folded).collect()
}

/// Who the guessing limits count a guessed name against when no account has
/// it. Cut short so a flood of enormous made-up names can't fill the table.
pub(in crate::auth) fn name_subject(key: &str) -> String {
    let short: String = key.chars().take(MAX_USERNAME_CHARS * 2).collect();
    format!("name:{short}")
}

/// The form a typed name is looked up by. Ends are trimmed and any run of
/// whitespace becomes one space, so "John Smith " and "john  smith" find
/// "John Smith" (no stored name has doubled or end spaces).
pub(in crate::auth) fn username_key(username: &str) -> String {
    tidy_spaces_any(username).to_lowercase()
}

/// `name` with its ends trimmed and every run of whitespace made one
/// ordinary space.
fn tidy_spaces_any(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A username's space-free form, for places a space would break: a made-up
/// email address and logins in apps that don't take spaces ("John Smith"
/// becomes "John_Smith").
pub fn login_form(username: &str) -> String {
    username.replace(' ', "_")
}

/// A service's name with ordinary spaces tidied: ends trimmed and runs of
/// U+0020 made one. Other space characters are left for
/// [`check_username`] to refuse.
pub(in crate::auth) fn tidy_spaces(name: &str) -> String {
    name.split(' ')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(in crate::auth) fn role_text(role: Role) -> &'static str {
    match role {
        Role::Admin => "admin",
        Role::Member => "member",
    }
}

pub(super) fn admin_exists(db: &Connection) -> rusqlite::Result<bool> {
    db.prepare("SELECT EXISTS (SELECT 1 FROM accounts WHERE role = 'admin')")?
        .query_row([], |row| row.get(0))
}

/// Reads (id, role, has confirmed two-factor) from a row.
pub(super) fn account_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    let role: String = row.get(1)?;
    let confirmed: bool = row.get(2)?;
    Ok(Account {
        id: AccountId::new(row.get(0)?),
        // The table only allows these two values; anything else is treated
        // as the weaker one.
        role: if role == "admin" {
            Role::Admin
        } else {
            Role::Member
        },
        second_step: if confirmed {
            SecondStep::SetUp
        } else {
            SecondStep::NotSetUp
        },
        has_passkey: row.get(3)?,
    })
}

pub(super) const ACCOUNT_COLUMNS: &str = "a.id, a.role,
     EXISTS (SELECT 1 FROM second_steps s
             WHERE s.account_id = a.id AND s.confirmed_at IS NOT NULL),
     EXISTS (SELECT 1 FROM passkeys p
             WHERE p.account_id = a.id
               AND p.domain = (SELECT value FROM settings WHERE key = 'caddy_domain')),
     a.username, a.password_hash";

pub(super) fn full_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AccountRow> {
    Ok(AccountRow {
        account: account_from_row(row)?,
        username: row.get(4)?,
        password_hash: row.get(5)?,
    })
}

/// Looks an account up by its lower-cased username, and by nothing else.
pub(in crate::auth) fn account_by_key(
    db: &Connection,
    key: &str,
) -> rusqlite::Result<Option<AccountRow>> {
    db.prepare(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM accounts a WHERE a.username_key = ?1"
    ))?
    .query_row([key], full_row)
    .optional()
}

pub(in crate::auth) fn account_row_by_id(
    db: &Connection,
    id: AccountId,
) -> rusqlite::Result<Option<AccountRow>> {
    db.prepare(&format!(
        "SELECT {ACCOUNT_COLUMNS} FROM accounts a WHERE a.id = ?1"
    ))?
    .query_row([id.get()], full_row)
    .optional()
}

pub(in crate::auth) fn account_by_id(
    db: &Connection,
    id: AccountId,
) -> rusqlite::Result<Option<Account>> {
    Ok(account_row_by_id(db, id)?.map(|row| row.account))
}

pub(in crate::auth) fn read_exposure(db: &Connection) -> Result<Exposure, AuthError> {
    let value: Option<String> = db
        .prepare("SELECT value FROM settings WHERE key = ?1")?
        .query_row([EXPOSURE_SETTING], |row| row.get(0))
        .optional()?;
    // Only the exact word "online" means online. A missing or odd value
    // falls back to the mode that refuses outside visitors.
    Ok(match value.as_deref() {
        Some("online") => Exposure::Online,
        _ => Exposure::HomeNetworkOnly,
    })
}

pub(super) fn write_setting(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((key, value))?;
    Ok(())
}

pub(super) fn write_exposure(db: &Connection, exposure: Exposure) -> Result<(), AuthError> {
    let value = match exposure {
        Exposure::Online => "online",
        Exposure::HomeNetworkOnly => "home",
    };
    db.prepare(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET
             value = excluded.value,
             updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
    )?
    .execute((EXPOSURE_SETTING, value))?;
    Ok(())
}

pub(in crate::auth) fn address_wait(
    db: &Connection,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<Option<i64>> {
    limits::wait_needed(
        db,
        &address_subject(from),
        limits::limits().per_address,
        now,
    )
}

// Where a person is already signed in as the account (changing the password
// or email, removing two-factor, confirming with a passkey, linking an app),
// only the address's limit applies, never the account's wrong-password count
// (#498): a stranger can fill that count from anywhere, and it must not stop
// the owner's own security actions.

/// Counts a password try against the account and the address before the
/// slow check runs (see [`limits::charge`]). Give the rows to
/// [`refund_failures`] if the password turns out right.
pub(in crate::auth) fn charge_failures(
    db: &Connection,
    id: AccountId,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<[i64; 2]> {
    Ok([
        limits::charge(db, &account_subject(id.get()), Some(id.get()), now)?,
        limits::charge(db, &address_subject(from), Some(id.get()), now)?,
    ])
}

pub(in crate::auth) fn refund_failures(db: &Connection, charged: [i64; 2]) -> rusqlite::Result<()> {
    for row in charged {
        limits::refund(db, row)?;
    }
    Ok(())
}

pub(in crate::auth) fn record_failures(
    db: &Connection,
    id: AccountId,
    from: IpAddr,
    now: i64,
) -> rusqlite::Result<()> {
    limits::record_aimed_failure(db, &account_subject(id.get()), Some(id.get()), now)?;
    limits::record_aimed_failure(db, &address_subject(from), Some(id.get()), now)
}

pub(in crate::auth) fn store_pending(
    db: &Connection,
    account: AccountId,
    needs: &str,
    now: i64,
) -> Result<String, AuthError> {
    let token = secrets::new_token()?;
    db.prepare(
        "INSERT INTO pending_logins (token_hash, account_id, needs, expires_at)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute((
        secrets::fingerprint(&token),
        account.get(),
        needs,
        now + PENDING_LOGIN_SECONDS,
    ))?;
    Ok(token)
}

/// The account behind a half-finished login, if the token is known, of the
/// right kind and not too old.
pub(super) fn pending_account(
    db: &Connection,
    pending_hash: &[u8],
    needs: &str,
    now: i64,
) -> rusqlite::Result<Option<Account>> {
    let id: Option<i64> = db
        .prepare(
            "SELECT account_id FROM pending_logins
             WHERE token_hash = ?1 AND needs = ?2 AND expires_at > ?3",
        )?
        .query_row((pending_hash, needs, now), |row| row.get(0))
        .optional()?;
    match id {
        Some(id) => account_by_id(db, AccountId::new(id)),
        None => Ok(None),
    }
}

/// How many separate ways an account has through the second step (#498): each
/// passkey, the code app, and its recovery codes while any is unused.
pub(in crate::auth) fn second_step_ways(db: &Connection, id: AccountId) -> rusqlite::Result<usize> {
    let count = |sql: &str| -> rusqlite::Result<i64> {
        db.prepare(sql)?.query_row([id.get()], |row| row.get(0))
    };
    let passkeys = count("SELECT COUNT(*) FROM passkeys WHERE account_id = ?1")?;
    let app = count(
        "SELECT COUNT(*) FROM second_steps WHERE account_id = ?1 AND confirmed_at IS NOT NULL",
    )?;
    let codes =
        count("SELECT COUNT(*) FROM recovery_codes WHERE account_id = ?1 AND used_at IS NULL")?;
    let ways = passkeys + app + i64::from(app > 0 && codes > 0);
    Ok(usize::try_from(ways).unwrap_or(0))
}

/// The account behind a half-finished sign-in waiting for its code, and
/// whether that sign-in was made up for a wrong password over the limit
/// (#498: it never accepts any code).
pub(super) fn pending_code_account(
    db: &Connection,
    pending_hash: &[u8],
    now: i64,
) -> rusqlite::Result<Option<(Account, bool)>> {
    let found: Option<(i64, String)> = db
        .prepare(
            "SELECT account_id, needs FROM pending_logins
             WHERE token_hash = ?1 AND needs IN ('code', 'code_decoy') AND expires_at > ?2",
        )?
        .query_row((pending_hash, now), |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    match found {
        Some((id, needs)) => {
            Ok(account_by_id(db, AccountId::new(id))?
                .map(|account| (account, needs == "code_decoy")))
        }
        None => Ok(None),
    }
}

/// Stores a finished sign-in and writes "signed in" to the activity log.
/// Adds an account row and returns its id. The name must already be checked
/// and known to be free.
pub(in crate::auth) fn insert_account(
    db: &Connection,
    username: &str,
    hash: &str,
    role: Role,
    member_rank: &str,
    now: i64,
) -> rusqlite::Result<AccountId> {
    db.prepare(
        "INSERT INTO accounts (username, username_key, password_hash, role, rank, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute((
        username,
        username_key(username),
        hash,
        role_text(role),
        member_rank,
        now,
    ))?;
    let id = AccountId::new(db.last_insert_rowid());
    crate::events::record(db, crate::events::EventKind::MemberJoined, username, now)?;
    Ok(id)
}

/// Whether an account already has this name (capitals ignored).
/// Whether the name, or one that looks the same (#17), is taken. Every name
/// is compared: a homelab has tens of accounts, not millions.
pub(in crate::auth) fn name_taken(db: &Connection, username: &str) -> rusqlite::Result<bool> {
    let wanted = look_alike_key(username);
    let mut statement = db.prepare("SELECT username FROM accounts")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let existing: String = row.get(0)?;
        if look_alike_key(&existing) == wanted {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Stores the session a finished sign-in earns. Needs the proof that the
/// account's access is open ([`access_ends::check`], made in this same
/// transaction), and refuses a proof for another account.
pub(in crate::auth) fn store_session(
    db: &Connection,
    done: LoginComplete,
    open: access_ends::AccessOpen,
    from: IpAddr,
    now: i64,
) -> Result<LoggedIn, AuthError> {
    if open.account() != done.account_id() {
        return Err(AuthError::Interrupted);
    }
    activity::record(
        db,
        now,
        Record::new(Event::SignedIn, Some(done.account_id()), Some(from)),
    )?;
    // An admin from somewhere new raises an alert (step 38).
    if done.account.role == Role::Admin {
        let id = done.account_id().get();
        let username: String = db
            .prepare("SELECT username FROM accounts WHERE id = ?1")?
            .query_row([id], |row| row.get(0))?;
        crate::alerts::admin_signed_in(db, id, &username, from, now)?;
    }
    let token = secrets::new_token()?;
    db.prepare(
        "INSERT INTO sessions
             (token_hash, account_id, passed_second_step, created_at, last_seen_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
    )?
    .execute((
        secrets::fingerprint(&token),
        done.account_id().get(),
        done.passed_second_step,
        now,
        now + SESSION_MAX_SECONDS,
    ))?;
    Ok(LoggedIn {
        token,
        session: done.into_session(),
    })
}

pub(super) struct LiveSession {
    pub(super) account: Account,
    pub(super) session: Session,
}

/// Finds a session by its token's fingerprint and decides what it grants
/// right now. The account's role is read fresh each time, so a demoted admin
/// loses admin pages at once.
pub(super) fn live_session(
    db: &Connection,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<LiveSession>, AuthError> {
    let found: Option<(i64, i64, bool, i64)> = db
        .prepare(
            "SELECT id, account_id, passed_second_step, last_seen_at FROM sessions
             WHERE token_hash = ?1 AND expires_at > ?2 AND last_seen_at > ?3",
        )?
        .query_row((token_hash, now, now - SESSION_IDLE_SECONDS), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    let Some((session_id, account_id, passed_second_step, last_seen_at)) = found else {
        return Ok(None);
    };
    let Some(account) = account_by_id(db, AccountId::new(account_id))? else {
        return Ok(None);
    };
    // Access that has ended ends every session of the account at once, not
    // only this one (#315).
    if access_ends::access_ended(db, account.id, now)? {
        end_all_sessions(db, account.id.get())?;
        return Ok(None);
    }

    let id = account.id;
    let session = match (account.role, passed_second_step) {
        (Role::Admin, true) => Session::TwoStepAdmin(TwoStepAdminSession { account: id }),
        (Role::Admin, false) => {
            // A password-only admin session must not survive Bottleship going
            // online. End it, so the admin logs in again with two-factor.
            if read_exposure(db)? == Exposure::Online {
                db.prepare("DELETE FROM sessions WHERE id = ?1")?
                    .execute([session_id])?;
                return Ok(None);
            }
            Session::Admin(AdminSession { account: id })
        }
        (Role::Member, _) => Session::Member(UserSession { account: id }),
    };

    if now - last_seen_at >= LAST_SEEN_STEP_SECONDS {
        db.prepare("UPDATE sessions SET last_seen_at = ?1 WHERE id = ?2")?
            .execute((now, session_id))?;
    }
    Ok(Some(LiveSession { account, session }))
}

/// What [`live_session`] would answer, if it would write nothing: `None`
/// when it would (the "last seen" is due, or the session must end), so the
/// caller asks the writer instead.
pub(super) fn session_if_nothing_to_write(
    db: &Connection,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<Option<Session>>, AuthError> {
    let found: Option<(i64, bool, i64)> = db
        .prepare(
            "SELECT account_id, passed_second_step, last_seen_at FROM sessions
             WHERE token_hash = ?1 AND expires_at > ?2 AND last_seen_at > ?3",
        )?
        .query_row((token_hash, now, now - SESSION_IDLE_SECONDS), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?;
    let Some((account_id, passed_second_step, last_seen_at)) = found else {
        return Ok(Some(None));
    };
    if now - last_seen_at >= LAST_SEEN_STEP_SECONDS {
        return Ok(None);
    }
    let Some(account) = account_by_id(db, AccountId::new(account_id))? else {
        return Ok(Some(None));
    };
    // Ended access: ask the writer, which ends all the account's sessions.
    if access_ends::access_ended(db, account.id, now)? {
        return Ok(None);
    }
    let id = account.id;
    Ok(Some(Some(match (account.role, passed_second_step) {
        (Role::Admin, true) => Session::TwoStepAdmin(TwoStepAdminSession { account: id }),
        (Role::Admin, false) => {
            if read_exposure(db)? == Exposure::Online {
                return Ok(None);
            }
            Session::Admin(AdminSession { account: id })
        }
        (Role::Member, _) => Session::Member(UserSession { account: id }),
    })))
}

/// Puts a password Bottleship made in place of someone's own, in one go: they
/// must choose their own at next sign-in, every browser and half-finished
/// sign-in of theirs ends, and their wrong tries are forgotten. Two-factor
/// is left alone.
pub(super) fn put_temporary_password(
    db: &Connection,
    account: AccountId,
    hash: &str,
    now: i64,
    entry: Record<'_>,
) -> rusqlite::Result<()> {
    let id = account.get();
    db.prepare("UPDATE accounts SET password_hash = ?1, must_change_password = 1 WHERE id = ?2")?
        .execute((hash, id))?;
    end_all_sessions(db, id)?;
    // A password reset by an admin means a member's account may have been
    // taken: its passkeys go too (someone could have added their own). An
    // admin's stay, like their two-factor code: removing their only second
    // step would let whoever reset the password set up their own.
    forget_member_passkeys(db, id)?;
    db.prepare("DELETE FROM pending_logins WHERE account_id = ?1")?
        .execute([id])?;
    limits::clear(db, &account_subject(id))?;
    limits::clear(db, &limits::code_subject(id))?;
    // They have a new password now: no admin needs to act on an alert.
    crate::auth::email::settle_alerts(db, account, now)?;
    activity::record(db, now, entry)
}

pub(in crate::auth) fn end_all_sessions(db: &Connection, account: i64) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM sessions WHERE account_id = ?1")?
        .execute([account])?;
    Ok(())
}

/// Removes a member's passkeys after a password reset (an admin's stay:
/// see `put_temporary_password`).
pub(in crate::auth) fn forget_member_passkeys(
    db: &Connection,
    account: i64,
) -> rusqlite::Result<()> {
    let admin: bool = db.query_row(
        "SELECT role = 'admin' FROM accounts WHERE id = ?1",
        [account],
        |row| row.get(0),
    )?;
    if admin {
        return Ok(());
    }
    forget_passkeys(db, account)
}

/// Removes every passkey of an account (the server's two-factor reset, or a
/// member's password reset).
pub(in crate::auth) fn forget_passkeys(db: &Connection, account: i64) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM passkeys WHERE account_id = ?1")?
        .execute([account])?;
    db.prepare("DELETE FROM passkey_ceremonies WHERE account_id = ?1")?
        .execute([account])?;
    Ok(())
}

/// No session may keep saying "passed a second step" for an account that no
/// longer has one: neither a confirmed code nor a passkey for this address.
/// Run after removing either (#133).
pub(crate) fn downgrade_without_second_step(db: &Connection, account: i64) -> rusqlite::Result<()> {
    db.prepare(
        "UPDATE sessions SET passed_second_step = 0 WHERE account_id = ?1
           AND NOT EXISTS (SELECT 1 FROM second_steps s WHERE s.account_id = ?1
                 AND s.confirmed_at IS NOT NULL)
           AND NOT EXISTS (SELECT 1 FROM passkeys p WHERE p.account_id = ?1
                 AND p.domain = (SELECT value FROM settings WHERE key = 'caddy_domain'))",
    )?
    .execute([account])?;
    Ok(())
}

pub(super) fn forget_second_step(db: &Connection, account: i64) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM second_steps WHERE account_id = ?1")?
        .execute([account])?;
    db.prepare("DELETE FROM recovery_codes WHERE account_id = ?1")?
        .execute([account])?;
    Ok(())
}

pub(super) fn seal_owner(account: AccountId) -> Vec<u8> {
    format!("second-step:{}", account.get()).into_bytes()
}

pub(super) fn start_set_up(
    db: &Connection,
    key: &SecretKey,
    account: AccountId,
    now: i64,
) -> Result<SetUpStart, AuthError> {
    let Some(row) = account_row_by_id(db, account)? else {
        return Ok(SetUpStart::Expired);
    };
    if row.account.second_step == SecondStep::SetUp {
        return Ok(SetUpStart::AlreadySetUp);
    }
    let secret = TotpSecret::generate()?;
    let sealed = key.seal(secret.as_bytes(), &seal_owner(account))?;
    // Starting again replaces an earlier, unfinished attempt.
    db.prepare(
        "INSERT INTO second_steps (account_id, secret_sealed, confirmed_at, last_used_step, created_at)
         VALUES (?1, ?2, NULL, 0, ?3)
         ON CONFLICT (account_id) DO UPDATE SET
             secret_sealed = excluded.secret_sealed,
             confirmed_at = NULL,
             last_used_step = 0,
             created_at = excluded.created_at",
    )?
    .execute((account.get(), sealed, now))?;
    Ok(SetUpStart::Started(SetUpDetails {
        secret,
        username: row.username,
    }))
}

pub(super) fn set_up_in_progress(
    db: &Connection,
    key: &SecretKey,
    account: AccountId,
    now: i64,
) -> Result<Option<SetUpDetails>, AuthError> {
    let Some(row) = account_row_by_id(db, account)? else {
        return Ok(None);
    };
    let sealed: Option<Vec<u8>> = db
        .prepare(
            "SELECT secret_sealed FROM second_steps
             WHERE account_id = ?1 AND confirmed_at IS NULL AND created_at > ?2",
        )?
        .query_row((account.get(), now - PENDING_LOGIN_SECONDS), |found| {
            found.get(0)
        })
        .optional()?;
    let Some(sealed) = sealed else {
        return Ok(None);
    };
    let opened = key.open(&sealed, &seal_owner(account))?;
    let secret = TotpSecret::from_bytes(&opened).ok_or(AuthError::SealedSecretUnreadable)?;
    Ok(Some(SetUpDetails {
        secret,
        username: row.username,
    }))
}

pub(super) enum Confirmed {
    Yes {
        proof: CodeAccepted,
        recovery_codes: Vec<String>,
    },
    No(NotConfirmed),
}

pub(super) enum NotConfirmed {
    WrongCode,
    TooManyTries(i64),
    NothingToConfirm,
}

impl<T> From<NotConfirmed> for SetUpConfirm<T> {
    fn from(outcome: NotConfirmed) -> Self {
        match outcome {
            NotConfirmed::WrongCode => Self::WrongCode,
            NotConfirmed::TooManyTries(wait_seconds) => Self::TooManyTries { wait_seconds },
            NotConfirmed::NothingToConfirm => Self::NothingToConfirm,
        }
    }
}

/// Checks the first code from a newly set-up app. On success two-factor is
/// switched on and the recovery codes are made.
pub(super) fn confirm_set_up(
    db: &Connection,
    key: &SecretKey,
    account: AccountId,
    typed: &str,
    from: IpAddr,
    now: i64,
) -> Result<Confirmed, AuthError> {
    let waiting: bool = db
        .prepare(
            "SELECT EXISTS (SELECT 1 FROM second_steps
                            WHERE account_id = ?1 AND confirmed_at IS NULL AND created_at > ?2)",
        )?
        .query_row((account.get(), now - PENDING_LOGIN_SECONDS), |row| {
            row.get(0)
        })?;
    if !waiting {
        return Ok(Confirmed::No(NotConfirmed::NothingToConfirm));
    }
    if let Some(wait) = address_wait(db, from, now)? {
        return Ok(Confirmed::No(NotConfirmed::TooManyTries(wait)));
    }
    // A recovery code can't confirm a set-up: none exist yet.
    let Some(proof) = check_code(db, key, account, typed, now, false)? else {
        record_failures(db, account, from, now)?;
        return Ok(Confirmed::No(NotConfirmed::WrongCode));
    };

    db.prepare("UPDATE second_steps SET confirmed_at = ?1 WHERE account_id = ?2")?
        .execute((now, account.get()))?;
    activity::record(
        db,
        now,
        Record::new(Event::TwoFactorOn, Some(account), Some(from)),
    )?;
    db.prepare("DELETE FROM recovery_codes WHERE account_id = ?1")?
        .execute([account.get()])?;
    let recovery_codes = totp::new_recovery_codes()?;
    for code in &recovery_codes {
        db.prepare("INSERT INTO recovery_codes (account_id, code_hash) VALUES (?1, ?2)")?
            .execute((
                account.get(),
                secrets::fingerprint(&totp::normalise_recovery_code(code)),
            ))?;
    }
    Ok(Confirmed::Yes {
        proof,
        recovery_codes,
    })
}

/// Checks a typed second-step code against what is stored for the account.
///
/// `confirmed` says which kind of set-up to check against: a finished one
/// (logging in; recovery codes count too) or one waiting for its first code.
/// A used code is marked used before the proof is handed back.
pub(in crate::auth) fn check_code(
    db: &Connection,
    key: &SecretKey,
    account: AccountId,
    typed: &str,
    now: i64,
    confirmed: bool,
) -> Result<Option<CodeAccepted>, AuthError> {
    if totp::looks_like_app_code(typed) {
        let stored: Option<(Vec<u8>, i64)> = if confirmed {
            db.prepare(
                "SELECT secret_sealed, last_used_step FROM second_steps
                 WHERE account_id = ?1 AND confirmed_at IS NOT NULL",
            )?
            .query_row([account.get()], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
        } else {
            db.prepare(
                "SELECT secret_sealed, last_used_step FROM second_steps
                 WHERE account_id = ?1 AND confirmed_at IS NULL AND created_at > ?2",
            )?
            .query_row((account.get(), now - PENDING_LOGIN_SECONDS), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?
        };
        let Some((sealed, last_used_step)) = stored else {
            return Ok(None);
        };
        let opened = key.open(&sealed, &seal_owner(account))?;
        let secret = TotpSecret::from_bytes(&opened).ok_or(AuthError::SealedSecretUnreadable)?;
        let Some(step) = secret.check(typed, now, last_used_step) else {
            return Ok(None);
        };
        db.prepare("UPDATE second_steps SET last_used_step = ?1 WHERE account_id = ?2")?
            .execute((step, account.get()))?;
        return Ok(Some(CodeAccepted::for_account(account)));
    }

    if !confirmed {
        return Ok(None);
    }
    let used = db
        .prepare(
            "UPDATE recovery_codes SET used_at = ?1
             WHERE account_id = ?2 AND code_hash = ?3 AND used_at IS NULL",
        )?
        .execute((
            now,
            account.get(),
            secrets::fingerprint(&totp::normalise_recovery_code(typed)),
        ))?;
    Ok((used == 1).then(|| CodeAccepted::for_account(account)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invisible_character_never_makes_a_new_name() {
        assert_eq!(look_alike_key("Sam\u{200B}"), look_alike_key("sam"));
        assert_eq!(look_alike_key("S\u{2060}a\u{FE0F}m"), look_alike_key("sam"));
        assert!(is_invisible('\u{202E}') && is_invisible('\u{00AD}'));
        assert!(!is_invisible('a') && !is_invisible('\u{0308}') && !is_invisible('日'));
    }

    #[test]
    fn spaces_only_with_jellyfin_one_at_a_time_between_words() {
        use SpacesAllowed::{No, SingleBetweenWords as Yes};
        assert_eq!(check_username("John Smith", Yes), Ok(()));
        assert_eq!(
            check_username("John Smith", No),
            Err(UsernameRefused::SpacesNotAllowed)
        );
        for bad in [" John Smith", "John Smith ", "John  Smith"] {
            assert_eq!(
                check_username(bad, Yes),
                Err(UsernameRefused::BadCharacters),
                "{bad:?}"
            );
        }
        // Other space characters would make a second "John Smith".
        for bad in ["John\u{00A0}Smith", "John\u{3000}Smith", "John\tSmith"] {
            for spaces in [Yes, No] {
                assert_eq!(
                    check_username(bad, spaces),
                    Err(UsernameRefused::BadCharacters),
                    "{bad:?}"
                );
            }
        }
        assert_eq!(check_username("Jos\u{e9} Garc\u{ed}a", Yes), Ok(()));
        assert_eq!(
            check_username("\u{5c71}\u{7530} \u{592a}\u{90ce}", Yes),
            Ok(())
        );
        let long = format!("{} {}", "a".repeat(31), "b".repeat(32));
        assert_eq!(long.chars().count(), 64);
        assert_eq!(check_username(&long, Yes), Ok(()));
        assert_eq!(
            check_username(&format!("{long}c"), Yes),
            Err(UsernameRefused::TooLong)
        );
        assert_eq!(check_username("Robin", No), Ok(()));
    }

    #[test]
    fn a_space_never_makes_a_new_name() {
        assert_eq!(look_alike_key("John Smith"), look_alike_key("JohnSmith"));
        assert_eq!(look_alike_key("john smith"), look_alike_key("JOHNSMITH"));
    }

    #[test]
    fn typed_spacing_finds_the_name() {
        let stored = username_key("John Smith");
        for typed in ["John Smith ", " john  smith", "JOHN SMITH", "John\tSmith"] {
            assert_eq!(username_key(typed), stored, "{typed:?}");
        }
    }

    #[test]
    fn service_names_are_tidied_and_logins_lose_spaces() {
        assert_eq!(tidy_spaces("  John   Smith "), "John Smith");
        assert_eq!(tidy_spaces("John Smith"), "John Smith");
        // Other space characters stay, for the check to refuse.
        assert_eq!(tidy_spaces("John\u{00A0}Smith"), "John\u{00A0}Smith");
        assert_eq!(login_form("John Smith"), "John_Smith");
        assert_eq!(login_form("Robin"), "Robin");
    }
}
