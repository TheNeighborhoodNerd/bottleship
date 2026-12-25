//! Links that show the network map to someone without an account (0.0.6).
//! Read-only, and each ends by itself. A guest gets what a device is, how
//! it connects, and (as the admin chose) its name and whether it is online:
//! never an address, a note, a maker, an open port or traffic.

use rusqlite::{Connection, OptionalExtension, params};

use super::Listed;
use crate::auth::{AuthError, MapShareSealer, fingerprint, new_token};

/// How long a link may work, in days.
pub const DAYS: [i64; 3] = [1, 7, 30];
/// Chosen unless the admin picks another.
pub const USUAL_DAYS: i64 = 7;
/// The most links at one time.
pub const MOST: i64 = 50;
/// The longest name of one.
pub const MOST_NAME: usize = 60;
/// The shortest password.
pub const LEAST_PASSWORD: usize = 8;
/// Characters in a link's secret (32 random bytes as hex).
const CODE_CHARS: usize = 64;
/// The longest device name shown to a guest.
const MOST_DEVICE_NAME: usize = 60;

pub mod words {
    pub const SHARE: &str = "Share this map";
    pub const MAKE_TITLE: &str = "Make a link to this map";
    pub const NAME: &str = "Name, only admins see it";
    pub const WORKS_FOR: &str = "Works for";
    pub const PASSWORD: &str = "Password (optional)";
    pub const NAMES: &str = "Device names. Off: only the kind, such as \"Printer\"";
    pub const ONLINE: &str = "Online or offline right now";
    pub const MAKE: &str = "Make the link";
    pub const NEVER: &str = "Anyone with the link can open it. It never shows addresses, notes, makers, open ports or traffic.";
    pub const AT_HOME: &str =
        "Bottleship is for your home network only, so the link works only there.";
    pub const LINKS: &str = "Links you made";
    pub const NONE: &str = "No links yet.";
    pub const COL_NAME: &str = "Name";
    pub const COL_STOPS: &str = "Stops";
    pub const COL_OPENED: &str = "Opened";
    pub const HAS_PASSWORD: &str = "With a password";
    pub const REMOVE: &str = "Remove";
    pub const NOTICE_MADE: &str = "Link made. Copy it from the list below.";
    pub const NOTICE_REMOVED: &str = "Link removed. It has stopped working.";
    pub const NOTICE_REFUSED: &str = "The link wasn't made: it needs a name of up to 60 characters, a password needs 8 or more, and up to 50 links can work at the same time.";

    pub const GUEST_TITLE: &str = "Home network";
    pub const GUEST_LEAD: &str = "Shared with you as a read-only map.";
    pub const GUEST_LIST: &str = "The same map as a list";
    pub const GUEST_EMPTY: &str = "There are no devices on this map yet.";
    pub const GUEST_DRAWN: &str = "The network as a tree, from the internet down";
    pub const GONE_TITLE: &str = "This link doesn't work";
    pub const GONE_BODY: &str =
        "It has stopped, or it was removed. Ask the person who sent it for a new one.";
    pub const ASK_TITLE: &str = "This map has a password";
    pub const ASK_BODY: &str = "The person who sent you the link knows it.";
    pub const ASK_PASSWORD: &str = "Password";
    pub const ASK_OPEN: &str = "Open the map";
    pub const ASK_WRONG: &str = "That isn't the password.";
    pub const DEVICE: &str = "Device";
    pub const OFFLINE: &str = "offline";

    pub fn days(days: i64) -> String {
        if days == 1 {
            "1 day".to_string()
        } else {
            format!("{days} days")
        }
    }

    pub fn times(times: i64) -> String {
        match times {
            0 => "never".to_string(),
            1 => "1 time".to_string(),
            more => format!("{more} times"),
        }
    }

    /// How long until a link stops: hours in its last two days, else days.
    pub fn stops_in(seconds: i64) -> String {
        match (seconds + 1_800) / 3_600 {
            0 => "within the hour".to_string(),
            1 => "in 1 hour".to_string(),
            hours if hours < 48 => format!("in {hours} hours"),
            hours => format!("in {} days", (hours + 12) / 24),
        }
    }

    pub fn guest_stops(when: &str) -> String {
        format!("This link stops on {when}.")
    }

    pub fn made_log(name: &str, lasts: i64) -> String {
        format!(
            "Made a link to the network map, \"{name}\", for {}",
            days(lasts)
        )
    }

    pub fn removed_log(name: &str) -> String {
        format!("Removed the link to the network map \"{name}\"")
    }
}

/// Pieces of the guest page's drawing.
pub mod bits {
    /// A bent line between two places, both ends upright.
    pub fn curve(from: (usize, usize), half: usize, to: (usize, usize)) -> String {
        format!(
            "M{} {}C{} {half},{} {half},{} {}",
            from.0, from.1, from.0, to.0, to.0, to.1
        )
    }

    pub fn view(wide: usize, high: usize) -> String {
        format!("0 0 {wide} {high}")
    }

    #[cfg(test)]
    pub const LONG_NAME: &str = "The television in the living room";
    #[cfg(test)]
    pub const LONG_NAME_CUT: &str = "The television i\u{2026}";
}

/// What the admin asked for. `password` is already hashed.
#[derive(Debug)]
pub struct Ask {
    pub name: String,
    pub days: i64,
    pub password: Option<String>,
    pub names: bool,
    pub online: bool,
}

/// A link, as the admin's list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub id: i64,
    pub name: String,
    pub expires_at: i64,
    pub opened: i64,
    pub has_password: bool,
    /// The secret, for the Copy button. `None` if the key file has changed.
    pub code: Option<String>,
}

/// What a guest's link opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub id: i64,
    pub password: Option<String>,
    pub names: bool,
    pub online: bool,
    pub expires_at: i64,
}

/// A name as kept, or `None` when it can't be used.
pub fn clean_name(typed: &str) -> Option<String> {
    let name: String = typed
        .chars()
        .filter(|&c| !c.is_control() && !crate::integrations::devices::invisible(c))
        .collect();
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= MOST_NAME).then(|| name.to_string())
}

/// Makes a link; `false` when it is refused.
pub fn make(
    db: &Connection,
    sealer: &MapShareSealer,
    now: i64,
    ask: &Ask,
) -> Result<bool, AuthError> {
    tidy(db, now)?;
    let working: i64 = db.query_row("SELECT COUNT(*) FROM network_shares", [], |row| row.get(0))?;
    let Some(name) = clean_name(&ask.name) else {
        return Ok(false);
    };
    if !DAYS.contains(&ask.days) || working >= MOST {
        return Ok(false);
    }
    let code = new_token()?;
    let hash = fingerprint(&code);
    let sealed = sealer.seal(&hash, &code)?;
    db.execute(
        "INSERT INTO network_shares
            (name, code_hash, code_sealed, password, show_names, show_online, made_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            name,
            hash,
            sealed,
            ask.password,
            ask.names,
            ask.online,
            now,
            now + ask.days * 86_400
        ],
    )?;
    Ok(true)
}

/// Links that have stopped are gone for good.
fn tidy(db: &Connection, now: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM network_shares WHERE expires_at <= ?1", [now])?;
    Ok(())
}

/// The links that work now, the newest first.
pub fn list(db: &Connection, sealer: &MapShareSealer, now: i64) -> rusqlite::Result<Vec<Share>> {
    let mut ask = db.prepare(
        "SELECT id, name, expires_at, opened, password IS NOT NULL, code_hash, code_sealed
         FROM network_shares WHERE expires_at > ?1 ORDER BY made_at DESC, id DESC",
    )?;
    ask.query_map([now], |row| {
        let (hash, sealed): (Vec<u8>, Vec<u8>) = (row.get(5)?, row.get(6)?);
        Ok(Share {
            id: row.get(0)?,
            name: row.get(1)?,
            expires_at: row.get(2)?,
            opened: row.get(3)?,
            has_password: row.get(4)?,
            code: sealer.open(&hash, &sealed),
        })
    })?
    .collect()
}

/// Removes one; its name if it was there.
pub fn remove(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "DELETE FROM network_shares WHERE id = ?1 RETURNING name",
        [id],
        |row| row.get(0),
    )
    .optional()
}

/// The link a secret belongs to, while it works.
pub fn find(db: &Connection, code: &str, now: i64) -> rusqlite::Result<Option<Found>> {
    if code.len() != CODE_CHARS || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    db.query_row(
        "SELECT id, password, show_names, show_online, expires_at
         FROM network_shares WHERE code_hash = ?1 AND expires_at > ?2",
        params![fingerprint(code), now],
        |row| {
            Ok(Found {
                id: row.get(0)?,
                password: row.get(1)?,
                names: row.get(2)?,
                online: row.get(3)?,
                expires_at: row.get(4)?,
            })
        },
    )
    .optional()
}

pub fn count_opened(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE network_shares SET opened = opened + 1 WHERE id = ?1",
        [id],
    )?;
    Ok(())
}

/// The name a guest may see: the admin's, else what the network calls it
/// without the home's domain. `None` when there is none, or when it holds
/// an address (many devices are named after theirs).
pub fn guest_name(device: &Listed) -> Option<String> {
    let name = match (&device.name, &device.reported) {
        (Some(name), _) => name.as_str(),
        (None, Some(reported)) if holds_address(reported) => return None,
        (None, Some(reported)) => reported.split('.').next().unwrap_or_default(),
        (None, None) => return None,
    }
    .trim();
    (!name.is_empty() && !holds_address(name))
        .then(|| name.chars().take(MOST_DEVICE_NAME).collect())
}

/// An IP address (also with dashes, as in `192-0-2-7`) or a hardware
/// address, alone or inside a longer name.
fn holds_address(name: &str) -> bool {
    let splits = |c: char| !c.is_alphanumeric();
    if name
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '/' | '%'))
        .any(|part| part.parse::<std::net::IpAddr>().is_ok())
    {
        return true;
    }
    // Four numbers of a byte in a row.
    let mut in_a_row = 0;
    for part in name.split(splits) {
        // The last may have letters after it, as in `192.0.2.7x`.
        let ends = |c: char| !c.is_ascii_digit();
        if in_a_row == 3
            && part
                .split(ends)
                .next()
                .is_some_and(|start| start.parse::<u8>().is_ok())
        {
            return true;
        }
        let digits = part.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        in_a_row = if digits.parse::<u8>().is_ok() {
            // `ip192-0-2-7`: letters may only stand before the first.
            if digits.len() == part.len() {
                in_a_row + 1
            } else {
                1
            }
        } else {
            0
        };
    }
    // Twelve hexadecimal digits in a row, however they are split.
    let mut hex = 0;
    for c in name.chars() {
        if c.is_ascii_hexdigit() {
            hex += 1;
            if hex == 12 {
                return true;
            }
        } else if !matches!(c, ':' | '-' | '_' | '.') {
            hex = 0;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut db).unwrap();
        db
    }

    fn ask(days: i64) -> Ask {
        Ask {
            name: " For the installer ".to_string(),
            days,
            password: None,
            names: true,
            online: false,
        }
    }

    #[test]
    fn a_link_works_until_it_stops_or_is_removed() {
        let db = db();
        let sealer = MapShareSealer::for_tests();
        assert!(make(&db, &sealer, NOW, &ask(7)).unwrap());
        let made = list(&db, &sealer, NOW).unwrap().remove(0);
        assert_eq!(made.name, "For the installer");
        let code = made.code.unwrap();
        assert!(find(&db, &code, NOW + 7 * 86_400 - 1).unwrap().is_some());
        assert_eq!(find(&db, &code, NOW + 7 * 86_400).unwrap(), None);
        assert!(remove(&db, made.id).unwrap().is_some());
        assert_eq!(find(&db, &code, NOW).unwrap(), None);
    }

    #[test]
    fn a_link_always_ends_and_there_are_only_so_many() {
        let db = db();
        let sealer = MapShareSealer::for_tests();
        for days in [0, -1, 2, 31, 9_999] {
            assert!(!make(&db, &sealer, NOW, &ask(days)).unwrap());
        }
        for _ in 0..MOST {
            assert!(make(&db, &sealer, NOW, &ask(1)).unwrap());
        }
        assert!(!make(&db, &sealer, NOW, &ask(1)).unwrap());
        // Those that stopped make room.
        assert!(make(&db, &sealer, NOW + 86_400, &ask(1)).unwrap());
    }

    #[test]
    fn the_secret_is_not_in_the_database_as_it_is() {
        let db = db();
        let sealer = MapShareSealer::for_tests();
        make(&db, &sealer, NOW, &ask(1)).unwrap();
        let code = list(&db, &sealer, NOW).unwrap().remove(0).code.unwrap();
        let (hash, sealed): (Vec<u8>, Vec<u8>) = db
            .query_row(
                "SELECT code_hash, code_sealed FROM network_shares",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        for kept in [hash, sealed] {
            assert!(!String::from_utf8_lossy(&kept).contains(&code));
        }
        // Another key file: the list still shows, without the secret.
        let other = MapShareSealer::for_tests();
        assert_eq!(list(&db, &other, NOW).unwrap()[0].code, None);
    }

    #[test]
    fn the_time_left_is_said_in_hours_or_days() {
        for (seconds, said) in [
            (600, "within the hour"),
            (3_600, "in 1 hour"),
            (86_390, "in 24 hours"),
            (7 * 86_400 - 5, "in 7 days"),
            (30 * 86_400, "in 30 days"),
        ] {
            assert_eq!(words::stops_in(seconds), said);
        }
    }

    #[test]
    fn names_that_hold_an_address_are_not_shown() {
        for name in [
            "192.0.2.7",
            "192-0-2-7",
            "ip192-0-2-7",
            "Printer (192.0.2.7)",
            "Printer 192.0.2.7:80",
            "192.0.2.7x",
            "nas,192,0,2,7",
            "2001:db8::7",
            "02:00:5e:00:53:01",
            "ESP-02005e005301",
            "02005E005301",
        ] {
            assert!(holds_address(name), "{name}");
        }
        for name in [
            "Printer",
            "Desk PC 2",
            "attic-nas",
            "Pixel 9",
            "cafe",
            "tv-4-2",
            "Desk 1.2.3",
        ] {
            assert!(!holds_address(name), "{name}");
        }
    }
}
