//! What kind of machine a host is: the distribution, processor and threads
//! its Ghostship said in the hello, kept as a small piece of text on the
//! machine (empty from an older Ghostship).

use ghostship_proto::HostDetails;
use rusqlite::Connection;

/// The longest a name is kept.
const LONGEST: usize = 80;
/// The most threads or sockets believed.
const MOST: u32 = 4096;

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(LONGEST)
        .collect::<String>()
        .trim()
        .to_string()
}

/// What to store for a hello's details: cleaned and capped.
pub fn to_text(details: &HostDetails) -> String {
    serde_json::to_string(&HostDetails {
        os_name: clean(&details.os_name),
        cpu_model: clean(&details.cpu_model),
        sockets: details.sockets.min(MOST),
        threads: details.threads.min(MOST),
    })
    .unwrap_or_default()
}

/// What this machine's Ghostship said (empty parts from an older one).
pub fn of(db: &Connection, machine: &str) -> rusqlite::Result<HostDetails> {
    let stored: Option<String> = db
        .query_row(
            "SELECT details FROM machines WHERE id = ?1",
            [machine],
            |row| row.get(0),
        )
        .map(Some)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(other),
        })?;
    Ok(stored
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn details_are_cleaned_capped_and_read_back() {
        let said = HostDetails {
            os_name: format!("Debian\n{}", "x".repeat(200)),
            cpu_model: "  Ryzen  ".into(),
            sockets: 1,
            threads: 1_000_000,
        };
        let back: HostDetails = serde_json::from_str(&to_text(&said)).unwrap();
        assert_eq!(back.os_name.chars().count(), LONGEST);
        assert!(!back.os_name.contains('\n'));
        assert_eq!(back.cpu_model, "Ryzen");
        assert_eq!((back.sockets, back.threads), (1, MOST));
    }
}
