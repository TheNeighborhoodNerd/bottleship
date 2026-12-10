//! Stops password and code guessing (f46).
//!
//! Every wrong password and wrong code is written to the database, so the
//! count can't be reset by clearing cookies or skipping the login page (the
//! flaw found in Organizr). Both the password step and the code step are
//! counted, against the account being guessed at and against the address the
//! guesses come from.

use rusqlite::Connection;

/// "No more than `tries` wrong guesses within `within_seconds`."
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub tries: u32,
    pub within_seconds: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Wrong guesses aimed at one account, wherever they come from.
    pub per_account: Limit,
    /// Wrong guesses from one address, whichever accounts they are aimed at.
    pub per_address: Limit,
}

/// Bottleship's guessing limits.
pub fn limits() -> Limits {
    Limits {
        // 2026-11-12: "5 wrong guesses bans that IP". Five wrong tries
        // from one address, at any accounts, stop that address for 15
        // minutes. Real people keep signing in from their own devices,
        // and a stranger can't lock them out from somewhere else.
        per_address: Limit {
            tries: 5,
            within_seconds: 15 * 60,
        },
        // A high backstop against guessing one *password* from many
        // addresses at once. Kept loose, and (#498) it can't be used to
        // lock the owner out of the ways that don't need guessing: it never
        // applies to a passkey, or to an account with two-factor
        // (a wrong password there carries on to the code step, which has its
        // own count, [`code_wait_after`]). A sign-in from home has a higher
        // cap ([`HOME_PER_ACCOUNT`], [`home_gets_higher_account_limit`]).
        // What it still stops is a password sign-in to an account with no
        // two-factor.
        per_account: Limit {
            tries: 50,
            within_seconds: 60 * 60,
        },
    }
}

/// Wrong two-factor codes (recovery codes too) for one account, from any
/// address (#498; the growing wait, 2026-12-09). The first
/// [`FREE_WRONG_CODES`] cost nothing, so a slip of the finger can be put right
/// at once; after that each wrong code doubles the wait before the next is
/// looked at: [`FIRST_CODE_WAIT`] seconds, then twice that and so on, up to
/// [`LONGEST_CODE_WAIT`]. A right code clears the count. Only someone who
/// already has the right password reaches the code step, so a stranger can't
/// use this to lock the owner out. It never applies to a passkey sign-in.
///
/// The wait is silent: a code typed while it lasts (the right one too) gets
/// the ordinary wrong-code answer, like a made-up sign-in's, so the page
/// never shows whether the password was right.
pub const FREE_WRONG_CODES: i64 = 2;
/// The wait after the first wrong code past the free ones.
pub const FIRST_CODE_WAIT: i64 = 30;
/// The longest wait between codes.
pub const LONGEST_CODE_WAIT: i64 = 60 * 60;
/// Wrong codes are remembered this long after the latest one (a day), so an
/// old slip doesn't count against someone for ever.
pub const CODE_MEMORY: i64 = 24 * 60 * 60;
/// The wrong code that emails the owner (three misses means the
/// password is probably known to someone else). Once a run of misses: the
/// count only grows until a right code or a quiet day clears it.
pub const CODES_BEFORE_EMAIL: i64 = 3;

/// The wait, in seconds, after `misses` wrong codes in a row.
pub fn code_wait_after(misses: i64) -> i64 {
    if misses <= FREE_WRONG_CODES {
        return 0;
    }
    let doublings = u32::try_from(misses - FREE_WRONG_CODES - 1).unwrap_or(u32::MAX);
    FIRST_CODE_WAIT
        .checked_mul(2_i64.checked_pow(doublings.min(32)).unwrap_or(i64::MAX))
        .unwrap_or(LONGEST_CODE_WAIT)
        .min(LONGEST_CODE_WAIT)
}

/// The account's wrong codes still remembered ([`CODE_MEMORY`]).
pub fn code_misses(connection: &Connection, subject: &str, now: i64) -> rusqlite::Result<i64> {
    connection.query_row(
        "SELECT COUNT(*) FROM login_failures WHERE subject = ?1 AND at > ?2",
        (subject, now - CODE_MEMORY),
        |row| row.get(0),
    )
}

/// How many seconds are left of the account's wait between codes, if any.
pub fn code_wait(
    connection: &Connection,
    subject: &str,
    now: i64,
) -> rusqlite::Result<Option<i64>> {
    let misses = code_misses(connection, subject, now)?;
    let wait = code_wait_after(misses);
    if wait == 0 {
        return Ok(None);
    }
    let latest: Option<i64> = connection.query_row(
        "SELECT MAX(at) FROM login_failures WHERE subject = ?1",
        [subject],
        |row| row.get(0),
    )?;
    Ok(latest
        .map(|latest| latest + wait - now)
        .filter(|left| *left > 0))
}

/// Who the wrong-code count is kept under: the account, apart from its
/// wrong passwords.
pub fn code_subject(account_id: i64) -> String {
    format!("code:{account_id}")
}

/// Wrong passwords for one account an hour that stop a password sign-in
/// *from home* (#498): ten times the limit from outside, so a household
/// never meets it by accident, yet a guesser who got "home" status somehow
/// can't try without end.
pub const HOME_PER_ACCOUNT: Limit = Limit {
    tries: 500,
    within_seconds: 60 * 60,
};

/// The site setting for strict account limits (Settings → Proxy, Home
/// network tab): `"1"` when on. Off by default.
pub const STRICT_SETTING: &str = "strict_account_limits";

/// **The one switch for "home can't be trusted right now" (#498).**
///
/// A password sign-in from home gets the higher per-account cap,
/// [`HOME_PER_ACCOUNT`], instead of the usual [`Limits::per_account`] (the
/// per-address limit applies as always). That is only safe while "home"
/// really means the home network. When addresses look masked (#497: every
/// visitor seems to come from one container gateway address), a "home"
/// visitor can be anyone on the internet, so the higher cap must be off.
/// Whoever wires that check in changes this function (give it the extra
/// input it needs) and nothing else: every password sign-in goes through it.
pub fn home_gets_higher_account_limit(
    at_home: bool,
    addresses_look_masked: bool,
    strict: bool,
) -> bool {
    // 2026-12-09: when every visit seems to come from one container
    // address, "home" can't be told from the internet (#497's check), so
    // it is treated as outside. Passkeys and the server's own commands
    // (`reset-password`, `unblock`) still get an admin in.
    // 2026-12-09: "home" is only as good as the home network check
    // (#421: a tunnel can make every visitor look like the Caddy host), so
    // the Admin may turn on strict account limits ([`STRICT_SETTING`]):
    // then home counts like anywhere else, and only passkeys skip the
    // account's limit.
    at_home && !addresses_look_masked && !strict
}

/// "Forgot your password?" from one address, whatever it is asked for
/// (#415, option 3, 2026-12-03): loose, so one person's tries don't stop
/// everyone else sharing the address (a household, a phone carrier). It
/// still stops one address spraying requests.
pub const FORGOT_PER_ADDRESS: Limit = Limit {
    tries: 20,
    within_seconds: 15 * 60,
};
/// "Forgot your password?" for one account (the address or username typed)
/// from one address: the usual 5 in 15 minutes. Counted per address *and*
/// account, never per account alone: that would let a stranger block
/// someone's recovery from anywhere. An account's mailbox is already kept
/// to 3 reset links an hour.
pub const FORGOT_PER_ADDRESS_AND_ACCOUNT: Limit = Limit {
    tries: 5,
    within_seconds: 15 * 60,
};

pub fn account_subject(account_id: i64) -> String {
    format!("account:{account_id}")
}

/// Who the per-address limit counts a try against.
///
/// An IPv4 address is one household. An IPv6 household is normally given a
/// whole /64 (eighteen billion billion addresses), so counting single IPv6
/// addresses would let one home make endless guesses. IPv6 tries are counted
/// per /64, written like `2001:db8:1:2::/64`.
pub fn address_subject(address: std::net::IpAddr) -> String {
    format!("address:{}", counted_address(address))
}

/// The address, or for IPv6 its /64, as the limits count it.
pub fn counted_address(address: std::net::IpAddr) -> String {
    match address.to_canonical() {
        std::net::IpAddr::V4(v4) => v4.to_string(),
        std::net::IpAddr::V6(v6) => {
            let network = u128::from(v6) & (u128::MAX << 64);
            format!("{}/64", std::net::Ipv6Addr::from(network))
        }
    }
}

/// Reads an address as typed or as listed by [`counted_address`]
/// (`2001:db8:1:2::/64`). Any address in a /64 stands for the whole block.
pub fn read_counted_address(text: &str) -> Option<std::net::IpAddr> {
    let text = text.trim();
    let address = text.strip_suffix("/64").unwrap_or(text);
    let address: std::net::IpAddr = address.parse().ok()?;
    // "/64" only makes sense after an IPv6 address.
    if address.is_ipv4() && address.to_canonical().is_ipv4() && text.ends_with("/64") {
        return None;
    }
    Some(address)
}

/// How many seconds this subject must wait before another try, if any.
///
/// Reaching the limit (`tries` wrong guesses within the window) is a ban for
/// a whole window, counted from the most recent wrong guess. That is the rule
/// The owner set ("5 wrong guesses bans that IP", for 15 minutes) and what every
/// screen says. Tries refused during a ban are not recorded (callers check
/// this before counting a try), so the ban does not grow, and it ends exactly
/// one window after the last wrong guess.
///
/// (Until 2026-11-17 the wait lasted only until the *oldest* counted failure
/// aged out, so five tries spread over 14 minutes were stopped for about one.
/// Found by the 2026-11-12 build review.)
pub fn wait_needed(
    connection: &Connection,
    subject: &str,
    limit: Limit,
    now: i64,
) -> rusqlite::Result<Option<i64>> {
    if limit.tries == 0 {
        return Ok(None);
    }
    let window_start = now - limit.within_seconds;
    // The most recent wrong guess still inside the window.
    let latest: Option<i64> = connection
        .prepare("SELECT MAX(at) FROM login_failures WHERE subject = ?1 AND at > ?2")?
        .query_row((subject, window_start), |row| row.get(0))?;
    let Some(latest) = latest else {
        return Ok(None);
    };
    // Was the limit reached by that guess: `tries` wrong guesses in the
    // window that ends with it? Counting back from the last guess, not from
    // now, keeps the ban for the whole window.
    let in_window: i64 = connection
        .prepare(
            "SELECT COUNT(*) FROM login_failures
             WHERE subject = ?1 AND at > ?2 AND at <= ?3",
        )?
        .query_row((subject, latest - limit.within_seconds, latest), |row| {
            row.get(0)
        })?;
    if in_window >= i64::from(limit.tries) {
        Ok(Some((latest + limit.within_seconds - now).max(1)))
    } else {
        Ok(None)
    }
}

pub fn record_failure(connection: &Connection, subject: &str, now: i64) -> rusqlite::Result<()> {
    record_aimed_failure(connection, subject, None, now)
}

/// Like [`record_failure`], noting the account the try was aimed at, so a
/// password reset can clear it ([`clear_aimed_at`]).
pub fn record_aimed_failure(
    connection: &Connection,
    subject: &str,
    aimed_at: Option<i64>,
    now: i64,
) -> rusqlite::Result<()> {
    connection
        .prepare("INSERT INTO login_failures (subject, at, account_id) VALUES (?1, ?2, ?3)")?
        .execute((subject, now, aimed_at))?;
    burst_alert(connection, subject, now)
}

/// Raises the "many wrong passwords" event (step 38) the moment an address
/// reaches its limit, or an account gets 20 wrong passwords in an hour.
/// (A right password is counted for a moment too, then taken back, so this
/// can, rarely, fire for a try that turned out right; alerts aren't repeated
/// within six hours.)
fn burst_alert(connection: &Connection, subject: &str, now: i64) -> rusqlite::Result<()> {
    let count = |since: i64| -> rusqlite::Result<i64> {
        connection.query_row(
            "SELECT COUNT(*) FROM login_failures WHERE subject = ?1 AND at > ?2",
            (subject, since),
            |row| row.get(0),
        )
    };
    let limit = limits().per_address;
    if let Some(address) = subject.strip_prefix("address:") {
        if count(now - limit.within_seconds)? == i64::from(limit.tries) {
            crate::events::record(
                connection,
                crate::events::EventKind::FailedSignIns,
                address,
                now,
            )?;
        }
    } else if let Some(account) = subject.strip_prefix("account:")
        && count(now - 60 * 60)? == ACCOUNT_BURST
    {
        let name: Option<String> = connection
            .prepare("SELECT username FROM accounts WHERE id = ?1")?
            .query_row([account], |row| row.get(0))
            .ok();
        if let Some(name) = name {
            crate::events::record(
                connection,
                crate::events::EventKind::FailedSignIns,
                &name,
                now,
            )?;
        }
    }
    Ok(())
}

/// Wrong passwords for one account in an hour that raise an alert.
const ACCOUNT_BURST: i64 = 20;

/// Counts a try *before* it is checked, so that tries arriving at the same
/// moment can't all pass the "how many so far" question before any of them
/// is written down. Returns the row, so a try that turns out to be right can
/// be taken back with [`refund`].
pub fn charge(
    connection: &Connection,
    subject: &str,
    aimed_at: Option<i64>,
    now: i64,
) -> rusqlite::Result<i64> {
    record_aimed_failure(connection, subject, aimed_at, now)?;
    Ok(connection.last_insert_rowid())
}

/// Takes back a try counted by [`charge`] that turned out to be right.
pub fn refund(connection: &Connection, row: i64) -> rusqlite::Result<()> {
    connection
        .prepare("DELETE FROM login_failures WHERE rowid = ?1")?
        .execute([row])?;
    Ok(())
}

/// Wrong invite codes are counted per address on their own count, apart
/// from wrong passwords (2026-11-15): they never stop anyone signing in.
pub fn invite_subject(address: std::net::IpAddr) -> String {
    format!("invite-{}", address_subject(address))
}

/// Taken usernames tried with a good invite code, per address. A looser
/// count than wrong codes, so a family joining from one home is never
/// stopped by a clash or two, yet one code can't be used to list who has an
/// account.
pub fn invite_name_subject(address: std::net::IpAddr) -> String {
    format!("invite-name-{}", address_subject(address))
}

/// 20 taken names in 15 minutes.
pub fn invite_name_limit() -> Limit {
    Limit {
        tries: 20,
        within_seconds: 15 * 60,
    }
}

/// How long an address is stopped by any of its counts (password, invite
/// code, invite name, token or "forgot your password"): the longest wait.
/// `counted` is the address as
/// [`counted_address`] writes it.
pub fn blocked_wait(
    connection: &Connection,
    counted: &str,
    now: i64,
) -> rusqlite::Result<Option<i64>> {
    let per_address = limits().per_address;
    let counts = [
        (format!("address:{counted}"), per_address),
        (format!("invite-address:{counted}"), per_address),
        (
            format!("invite-name-address:{counted}"),
            invite_name_limit(),
        ),
        (format!("token-address:{counted}"), crate::tokens::GUESSES),
        (format!("forgot-address:{counted}"), FORGOT_PER_ADDRESS),
        (format!("setup-code-address:{counted}"), per_address),
    ];
    let mut longest = None;
    for (subject, limit) in counts {
        if let Some(wait) = wait_needed(connection, &subject, limit, now)? {
            longest = longest.max(Some(wait));
        }
    }
    // "Forgot" for one account from this address (#415): the address is
    // stopped for that account only, but it is listed so an admin can lift it.
    for subject in forgot_for_subjects(connection, counted, now)? {
        if let Some(wait) = wait_needed(connection, &subject, FORGOT_PER_ADDRESS_AND_ACCOUNT, now)?
        {
            longest = longest.max(Some(wait));
        }
    }
    Ok(longest)
}

/// This address's recent per-account "forgot" counts (#415).
fn forgot_for_subjects(
    connection: &Connection,
    counted: &str,
    now: i64,
) -> rusqlite::Result<Vec<String>> {
    connection
        .prepare(
            "SELECT DISTINCT subject FROM login_failures
             WHERE subject LIKE 'forgot-for:%' AND subject LIKE '%|address:' || ?1
               AND at > ?2",
        )?
        .query_map(
            (counted, now - FORGOT_PER_ADDRESS_AND_ACCOUNT.within_seconds),
            |row| row.get(0),
        )?
        .collect()
}

/// Every address (as [`counted_address`] writes it) with a recent failure on
/// any of the five counts, for the blocked list and `bottleship unblock all`.
pub fn addresses_with_failures(connection: &Connection, now: i64) -> rusqlite::Result<Vec<String>> {
    let window = limits()
        .per_address
        .within_seconds
        .max(invite_name_limit().within_seconds)
        .max(crate::tokens::GUESSES.within_seconds);
    let from = now - window;
    let subjects = connection
        .prepare(
            "SELECT DISTINCT subject FROM login_failures
             WHERE (subject LIKE 'address:%' OR subject LIKE 'invite-address:%'
                    OR subject LIKE 'invite-name-address:%'
                    OR subject LIKE 'token-address:%'
                    OR subject LIKE 'forgot-address:%'
                    OR subject LIKE 'setup-code-address:%'
                    OR subject LIKE 'forgot-for:%') AND at > ?1",
        )?
        .query_map([from], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut found: Vec<String> = subjects
        .iter()
        .filter_map(|subject| {
            subject
                .split_once("address:")
                .map(|(_, rest)| rest.to_string())
        })
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// Forgets all five counts for an address (an admin lifted its block).
pub fn clear_address(connection: &Connection, counted: &str) -> rusqlite::Result<()> {
    clear(connection, &format!("address:{counted}"))?;
    clear(connection, &format!("invite-address:{counted}"))?;
    clear(connection, &format!("invite-name-address:{counted}"))?;
    clear(connection, &format!("token-address:{counted}"))?;
    clear(connection, &format!("forgot-address:{counted}"))?;
    clear(connection, &format!("setup-code-address:{counted}"))?;
    connection
        .prepare(
            "DELETE FROM login_failures
             WHERE subject LIKE 'forgot-for:%' AND subject LIKE '%|address:' || ?1",
        )?
        .execute([counted])?;
    Ok(())
}

/// Forgets a subject's failures (after a completed login).
pub fn clear(connection: &Connection, subject: &str) -> rusqlite::Result<()> {
    connection
        .prepare("DELETE FROM login_failures WHERE subject = ?1")?
        .execute([subject])?;
    Ok(())
}

/// Forgets every wrong try aimed at this account, whatever address it came
/// from (after the account's password was reset by email). Tries aimed at
/// other accounts, or at names with no account, still count.
pub fn clear_aimed_at(connection: &Connection, account_id: i64) -> rusqlite::Result<()> {
    connection
        .prepare("DELETE FROM login_failures WHERE account_id = ?1")?
        .execute([account_id])?;
    Ok(())
}

/// Who the "Forgot your password?" limit counts a request against: the
/// address, counted apart from wrong passwords, so asking for help never
/// locks anyone out of signing in, and being locked out never stops anyone
/// asking for help.
pub fn forgot_subject(address: std::net::IpAddr) -> String {
    format!("forgot-{}", address_subject(address))
}

/// The "Forgot your password?" count for one account (`typed`: the email
/// address or username as matched, already normalised) from one address.
/// The account is kept only as a short hash, so the list of tries never
/// holds email addresses or names. Written so the address reads like the
/// other counts' (`…address:<counted>`).
pub fn forgot_for_subject(typed: &str, address: std::net::IpAddr) -> String {
    use sha2::Digest;
    let hash = crate::auth::hex(&sha2::Sha256::digest(typed.as_bytes()));
    format!("forgot-for:{}|{}", &hash[..16], address_subject(address))
}

/// How long "Forgot your password?" for `typed` from `address` must wait:
/// the longer of the address's own count and the count for this account
/// from this address (#415).
pub fn forgot_wait(
    connection: &Connection,
    typed: Option<&str>,
    address: std::net::IpAddr,
    now: i64,
) -> rusqlite::Result<Option<i64>> {
    let mut longest = wait_needed(
        connection,
        &forgot_subject(address),
        FORGOT_PER_ADDRESS,
        now,
    )?;
    if let Some(typed) = typed {
        let pair = wait_needed(
            connection,
            &forgot_for_subject(typed, address),
            FORGOT_PER_ADDRESS_AND_ACCOUNT,
            now,
        )?;
        longest = longest.max(pair);
    }
    Ok(longest)
}

/// Counts one "Forgot your password?" request: against the address, and
/// when it named an account, against that account from this address.
pub fn record_forgot(
    connection: &Connection,
    typed: Option<&str>,
    address: std::net::IpAddr,
    now: i64,
) -> rusqlite::Result<()> {
    record_failure(connection, &forgot_subject(address), now)?;
    if let Some(typed) = typed {
        record_failure(connection, &forgot_for_subject(typed, address), now)?;
    }
    Ok(())
}

/// Who wrong tries at a *chosen* setup code (`BOTTLESHIP_SETUP_CODE`, #497)
/// are counted against: the address, apart from sign-ins, so a stranger's
/// wrong passwords never make the owner wait for the setup page.
pub fn setup_code_subject(address: std::net::IpAddr) -> String {
    format!("setup-code-{}", address_subject(address))
}

/// Who the first-run "restore from a backup" limit counts wrong passphrases
/// against: the address, counted apart from wrong passwords and "forgot".
pub fn restore_subject(address: std::net::IpAddr) -> String {
    format!("restore-{}", address_subject(address))
}

/// Deletes failures too old to count against anyone.
pub fn forget_old(connection: &Connection, now: i64) -> rusqlite::Result<()> {
    let limits = limits();
    let longest = limits
        .per_account
        .within_seconds
        .max(limits.per_address.within_seconds)
        .max(crate::tokens::GUESSES.within_seconds);
    // Two windows, not one: a ban lasts a whole window after the last wrong
    // try, and deciding that counts back one more window from it
    // (`wait_needed`). Forgetting after one window let the oldest try age out
    // and lifted the ban early (2026-11-17 review).
    // Wrong two-factor codes are remembered longer ([`CODE_MEMORY`], #498):
    // the doubling wait counts them for a day.
    connection
        .prepare(
            "DELETE FROM login_failures WHERE at <= ?1 AND (subject NOT LIKE 'code:%' OR at <= ?2)",
        )?
        .execute([now - 2 * longest, now - CODE_MEMORY])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn database() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(include_str!("../../migrations/0002_accounts.sql"))
            .unwrap();
        // From migration 0020 (which needs later tables to run whole).
        connection
            .execute_batch("ALTER TABLE login_failures ADD COLUMN account_id INTEGER;")
            .unwrap();
        connection
    }

    #[test]
    fn a_reset_clears_only_the_tries_aimed_at_that_account() {
        let db = database();
        record_aimed_failure(&db, "address:192.168.104.1", Some(1), 100).unwrap();
        record_aimed_failure(&db, "address:192.168.104.1", Some(2), 101).unwrap();
        record_failure(&db, "address:192.168.104.1", 102).unwrap();
        clear_aimed_at(&db, 1).unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM login_failures", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 2);
    }

    const THREE_IN_A_MINUTE: Limit = Limit {
        tries: 3,
        within_seconds: 60,
    };

    #[test]
    fn tries_under_the_limit_need_no_wait() {
        let db = database();
        record_failure(&db, "account:1", 100).unwrap();
        record_failure(&db, "account:1", 101).unwrap();
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 102).unwrap(),
            None
        );
    }

    #[test]
    fn reaching_the_limit_is_a_ban_for_a_whole_window_from_the_last_try() {
        let db = database();
        for at in [100, 110, 120] {
            record_failure(&db, "account:1", at).unwrap();
        }
        // The last wrong try was at 120, so the ban ends at 180: a full
        // minute after it, not a minute after the first try.
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 130).unwrap(),
            Some(50)
        );
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 179).unwrap(),
            Some(1)
        );
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 180).unwrap(),
            None
        );
    }

    #[test]
    fn tidying_old_tries_never_lifts_a_ban_early() {
        let db = database();
        let per_account = limits().per_account;
        let window = per_account.within_seconds;
        // The limit reached over most of a window, as from many addresses.
        let tries = i64::from(per_account.tries);
        let step = (window - 60) / tries;
        for n in 0..tries {
            record_failure(&db, "account:1", n * step).unwrap();
        }
        let last = (tries - 1) * step;
        // Just after the first try left the window, the tidy-up that runs
        // before every sign-in must not lift the ban.
        let check_at = window + 1;
        forget_old(&db, check_at).unwrap();
        assert_eq!(
            wait_needed(&db, "account:1", per_account, check_at).unwrap(),
            Some(last + window - check_at)
        );
        // It ends one window after the last try.
        let after = last + window;
        forget_old(&db, after).unwrap();
        assert_eq!(
            wait_needed(&db, "account:1", per_account, after).unwrap(),
            None
        );
    }

    #[test]
    fn slow_guessing_is_stopped_for_the_whole_window_too() {
        let db = database();
        // Three tries spread over 50 seconds of a one-minute window.
        for at in [100, 125, 150] {
            record_failure(&db, "account:1", at).unwrap();
        }
        // At 165 the first try is old, but the ban runs to 210.
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 165).unwrap(),
            Some(45)
        );
        // Two tries in a window are not enough.
        let db = database();
        for at in [100, 150] {
            record_failure(&db, "account:1", at).unwrap();
        }
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 151).unwrap(),
            None
        );
    }

    #[test]
    fn subjects_are_counted_separately() {
        let db = database();
        for at in [100, 110, 120] {
            record_failure(&db, "account:1", at).unwrap();
        }
        assert_eq!(
            wait_needed(&db, "account:2", THREE_IN_A_MINUTE, 130).unwrap(),
            None
        );
        assert_eq!(
            wait_needed(&db, "address:192.168.1.20", THREE_IN_A_MINUTE, 130).unwrap(),
            None
        );
    }

    #[test]
    fn clearing_forgives_one_subject_only() {
        let db = database();
        for at in [100, 110, 120] {
            record_failure(&db, "account:1", at).unwrap();
            record_failure(&db, "address:192.168.104.9", at).unwrap();
        }
        clear(&db, "account:1").unwrap();
        assert_eq!(
            wait_needed(&db, "account:1", THREE_IN_A_MINUTE, 130).unwrap(),
            None
        );
        assert!(
            wait_needed(&db, "address:192.168.104.9", THREE_IN_A_MINUTE, 130)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn old_failures_are_deleted() {
        let db = database();
        let longest = limits()
            .per_account
            .within_seconds
            .max(limits().per_address.within_seconds);
        // Kept for two windows (a ban looks back one more from the last try).
        record_failure(&db, "account:1", 0).unwrap();
        record_failure(&db, "account:1", 2 * longest + 50).unwrap();
        forget_old(&db, 2 * longest + 60).unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM login_failures", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 1);
    }

    #[test]
    fn ipv6_tries_are_counted_per_household_block() {
        let one: std::net::IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let same_home: std::net::IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
        let next_door: std::net::IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(address_subject(one), "address:2001:db8:1:2::/64");
        assert_eq!(address_subject(one), address_subject(same_home));
        assert_ne!(address_subject(one), address_subject(next_door));
        // IPv4, also when written the IPv6 way, stays one address.
        let v4: std::net::IpAddr = "::ffff:203.0.113.9".parse().unwrap();
        assert_eq!(address_subject(v4), "address:203.0.113.9");
        // What the list shows can be read back to unblock it.
        assert_eq!(
            read_counted_address("2001:db8:1:2::/64"),
            Some("2001:db8:1:2::".parse().unwrap())
        );
        assert_eq!(
            read_counted_address(" 192.168.1.5 "),
            Some("192.168.1.5".parse().unwrap())
        );
        assert_eq!(read_counted_address("192.168.1.5/64"), None);
        assert_eq!(read_counted_address("all"), None);
    }

    #[test]
    fn the_chosen_limits_are_usable() {
        let limits = limits();
        for limit in [limits.per_account, limits.per_address] {
            assert!(limit.tries >= 1, "zero tries would switch the limit off");
            assert!(limit.within_seconds >= 1);
        }
    }

    #[test]
    fn token_blocks_appear_in_blocked_wait_and_addresses_with_failures() {
        let db = database();
        let v4 = "198.51.100.7";
        let v6_counted = counted_address("2001:db8:4:5::99".parse().unwrap());
        let v4_subject = format!("token-address:{v4}");
        let v6_subject = format!("token-address:{v6_counted}");

        for i in 0..9 {
            record_failure(&db, &v4_subject, 1000 + i).unwrap();
        }
        assert_eq!(blocked_wait(&db, v4, 1010).unwrap(), None);

        record_failure(&db, &v4_subject, 1009).unwrap();
        let wait = blocked_wait(&db, v4, 1010).unwrap();
        assert_eq!(wait, Some(crate::tokens::GUESSES.within_seconds - 1));

        for i in 0..10 {
            record_failure(&db, &v6_subject, 1000 + i).unwrap();
        }
        assert!(blocked_wait(&db, &v6_counted, 1010).unwrap().is_some());

        let found = addresses_with_failures(&db, 1010).unwrap();
        assert_eq!(found, vec![v4.to_string(), v6_counted.clone()]);

        clear_address(&db, v4).unwrap();
        assert_eq!(blocked_wait(&db, v4, 1010).unwrap(), None);
        assert!(blocked_wait(&db, &v6_counted, 1010).unwrap().is_some());
    }

    #[test]
    fn forgot_password_blocks_appear_in_the_list_and_are_cleared_with_it() {
        let db = database();
        let v4 = "198.51.100.8";
        let subject = format!("forgot-address:{v4}");

        for i in 0..19 {
            record_failure(&db, &subject, 2000 + i).unwrap();
        }
        assert_eq!(blocked_wait(&db, v4, 2030).unwrap(), None);
        assert!(
            addresses_with_failures(&db, 2030)
                .unwrap()
                .contains(&v4.to_string())
        );

        // The twentieth try in the window blocks it, and the list shows it.
        record_failure(&db, &subject, 2019).unwrap();
        assert!(blocked_wait(&db, v4, 2030).unwrap().is_some());

        // An admin lifting the block forgets the forgot-password count too.
        clear_address(&db, v4).unwrap();
        assert_eq!(blocked_wait(&db, v4, 2030).unwrap(), None);
        assert!(
            !addresses_with_failures(&db, 2030)
                .unwrap()
                .contains(&v4.to_string())
        );
    }

    #[test]
    fn forgot_is_counted_per_account_from_an_address_so_others_there_can_still_ask() {
        let db = database();
        let home: std::net::IpAddr = "198.51.100.9".parse().unwrap();
        let elsewhere: std::net::IpAddr = "203.0.113.4".parse().unwrap();
        for i in 0..5 {
            assert_eq!(
                forgot_wait(&db, Some("sam@example.com"), home, 3000 + i).unwrap(),
                None
            );
            record_forgot(&db, Some("sam@example.com"), home, 3000 + i).unwrap();
        }
        // Sam's account is stopped from this address...
        assert!(
            forgot_wait(&db, Some("sam@example.com"), home, 3010)
                .unwrap()
                .is_some()
        );
        // ...but someone else at the same address can still ask for theirs,
        // and a stranger elsewhere never stopped Sam from anywhere else.
        assert_eq!(
            forgot_wait(&db, Some("alex@example.com"), home, 3010).unwrap(),
            None
        );
        assert_eq!(
            forgot_wait(&db, Some("sam@example.com"), elsewhere, 3010).unwrap(),
            None
        );
        // The account isn't kept in plain words.
        let kept: Vec<String> = db
            .prepare("SELECT subject FROM login_failures")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            kept.iter().all(|subject| !subject.contains("sam")),
            "{kept:?}"
        );
        // Listed under its address, and lifted with it.
        let counted = counted_address(home);
        assert!(
            addresses_with_failures(&db, 3010)
                .unwrap()
                .contains(&counted)
        );
        assert!(blocked_wait(&db, &counted, 3010).unwrap().is_some());
        clear_address(&db, &counted).unwrap();
        assert_eq!(
            forgot_wait(&db, Some("sam@example.com"), home, 3010).unwrap(),
            None
        );
        // The address as a whole stops at 20, whatever is asked.
        for i in 0..20 {
            record_forgot(&db, Some(&format!("person{i}@example.com")), home, 3100 + i).unwrap();
        }
        assert!(
            forgot_wait(&db, Some("new@example.com"), home, 3130)
                .unwrap()
                .is_some()
        );
        assert!(forgot_wait(&db, None, home, 3130).unwrap().is_some());
    }
}
