//! Plain-language help for known log lines (#31, 2026-11-24): when a
//! container's log says something common ("address already in use", "no
//! space left on device"), the Logs page explains it under the line.
//!
//! The explanations are written by people and are the same every time:
//! no AI, nothing sent anywhere. History, search and incidents are
//! Turnstone's job, not Bottleship's. Matching is plain text, any case,
//! never a regular expression, so a crafted log line can't make it slow.

use serde::Deserialize;

/// One known kind of log line and what to say about it.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Explanation {
    /// Short and stable, for tests and for a pack to replace a built-in one.
    pub id: String,
    /// The line matches when it holds any of these (any case).
    pub any: Vec<String>,
    /// The heading shown under the line.
    pub title: String,
    /// What it means, in a sentence or two.
    pub means: String,
    /// What to try.
    #[serde(rename = "try")]
    pub to_try: String,
}

/// A pack of explanations, as its JSON file holds it.
#[derive(Debug, Clone, Deserialize)]
pub struct Pack {
    pub explanations: Vec<Explanation>,
}

/// The most explanations a pack may hold, the most words each may match
/// on, and the longest text kept, so matching stays quick.
pub const MAX_EXPLANATIONS: usize = 200;
pub const MAX_WORDS: usize = 12;
pub const MAX_WORD_CHARS: usize = 80;
pub const MAX_TEXT_CHARS: usize = 600;

/// The largest pack file a plugin may bring.
pub const MAX_PACK_BYTES: usize = 256 * 1024;
/// The most explanations one plugin may bring in all its packs (review of
/// #233).
pub const MAX_PER_PLUGIN: usize = 400;

/// Why a pack was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackRefused {
    Unreadable,
    TooMany,
    Bad(String),
}

impl PackRefused {
    /// Plain words for the plugin page.
    pub fn words(&self) -> String {
        match self {
            Self::Unreadable => "not a pack Bottleship can read".to_string(),
            Self::TooMany => format!("more than {MAX_EXPLANATIONS} explanations"),
            Self::Bad(id) => format!(
                "explanation \"{}\" needs an id (a-z, 0-9, -), 1 to {MAX_WORDS} words of 3 to {MAX_WORD_CHARS} characters, and a title, meaning and what to try",
                id.chars().take(40).collect::<String>()
            ),
        }
    }
}

/// Reads and checks a pack. Words are kept lower case.
pub fn read_pack(json: &str) -> Result<Vec<Explanation>, PackRefused> {
    let pack: Pack = serde_json::from_str(json).map_err(|_| PackRefused::Unreadable)?;
    if pack.explanations.len() > MAX_EXPLANATIONS {
        return Err(PackRefused::TooMany);
    }
    let mut out = Vec::with_capacity(pack.explanations.len());
    for mut explanation in pack.explanations {
        let id_ok = !explanation.id.is_empty()
            && explanation.id.len() <= 40
            && explanation
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let words_ok = !explanation.any.is_empty()
            && explanation.any.len() <= MAX_WORDS
            && explanation.any.iter().all(|word| {
                let chars = word.trim().chars().count();
                (3..=MAX_WORD_CHARS).contains(&chars)
            });
        let texts_ok = [&explanation.title, &explanation.means, &explanation.to_try]
            .iter()
            .all(|text| !text.trim().is_empty() && text.chars().count() <= MAX_TEXT_CHARS);
        if !(id_ok && words_ok && texts_ok) {
            return Err(PackRefused::Bad(explanation.id));
        }
        explanation.any = explanation
            .any
            .iter()
            .map(|word| word.trim().to_lowercase())
            .collect();
        out.push(explanation);
    }
    Ok(out)
}

/// Bottleship's own pack.
const BUILT_IN: &str = include_str!("built-in.json");

/// The built-in explanations, read once.
pub fn built_in() -> &'static [Explanation] {
    static READ: std::sync::LazyLock<Vec<Explanation>> =
        std::sync::LazyLock::new(|| read_pack(BUILT_IN).unwrap_or_default());
    &READ
}

/// Every explanation to use: the built-in ones in their order (specific
/// first), a switched-on plugin's explanation taking the place of a
/// built-in one with its id, then plugins' other explanations last, so a
/// plugin's broad word never hides a more specific built-in one (review of
/// #233). A pack that no longer reads is skipped.
pub fn all(db: &rusqlite::Connection) -> rusqlite::Result<Vec<Explanation>> {
    let packs: Vec<Vec<u8>> = db
        .prepare(
            "SELECT f.data FROM plugin_files f JOIN plugins p ON p.key = f.plugin
             WHERE f.kind = 'log_help' AND p.enabled = 1 ORDER BY p.key, f.path",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found: Vec<Explanation> = built_in().to_vec();
    let mut replaced: Vec<String> = Vec::new();
    for pack in packs {
        let Some(read) = std::str::from_utf8(&pack)
            .ok()
            .and_then(|json| read_pack(json).ok())
        else {
            continue;
        };
        for explanation in read {
            match found.iter().position(|kept| kept.id == explanation.id) {
                // The first plugin to replace a built-in one wins.
                Some(at) if !replaced.contains(&explanation.id) => {
                    replaced.push(explanation.id.clone());
                    found[at] = explanation;
                }
                Some(_) => {}
                None => found.push(explanation),
            }
        }
    }
    Ok(found)
}

/// The first explanation that fits `line`, if any. The pack lists the
/// specific ones before the general ones, so the most helpful one wins.
pub fn explain<'a>(explanations: &'a [Explanation], line: &str) -> Option<&'a Explanation> {
    let lower = line.to_lowercase();
    explanations.iter().find(|explanation| {
        explanation
            .any
            .iter()
            .any(|word| lower.contains(word.as_str()))
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_built_in_pack_reads_and_its_ids_are_unique() {
        let all = read_pack(BUILT_IN).expect("built-in pack");
        assert!(all.len() >= 15, "{}", all.len());
        let mut ids: Vec<&str> = all.iter().map(|e| e.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
    }

    #[test]
    fn common_lines_are_explained() {
        let all = built_in();
        let id = |line: &str| explain(all, line).map(|e| e.id.as_str());
        assert_eq!(
            id("listen tcp 0.0.0.0:8080: bind: address already in use"),
            Some("port-in-use")
        );
        assert_eq!(
            id("write /data/db: No space left on device"),
            Some("disk-full")
        );
        assert_eq!(
            id("dial tcp 192.168.104.5:5432: connect: connection refused"),
            Some("connection-refused")
        );
        assert_eq!(
            id("open /config/app.db: permission denied"),
            Some("permission-denied")
        );
        assert_eq!(
            id("exec /app: exec format error"),
            Some("wrong-architecture")
        );
        assert_eq!(id("Server started on port 8080"), None);
        // Review of #230: no match inside ordinary words, and the more
        // specific entry wins.
        assert_eq!(id("loaded ItemFileCache from disk"), None);
        assert_eq!(id("mounting overlayfs: rofs layer"), None);
        assert_eq!(
            id("psql: could not connect to server: Connection refused"),
            Some("database-not-ready")
        );
    }

    #[test]
    fn bad_packs_are_refused() {
        assert_eq!(read_pack("not json"), Err(PackRefused::Unreadable));
        let short =
            r#"{"explanations":[{"id":"x","any":["ab"],"title":"t","means":"m","try":"t"}]}"#;
        assert_eq!(read_pack(short), Err(PackRefused::Bad("x".into())));
        let caps =
            r#"{"explanations":[{"id":"Bad","any":["abc"],"title":"t","means":"m","try":"t"}]}"#;
        assert_eq!(read_pack(caps), Err(PackRefused::Bad("Bad".into())));
        let fine = r#"{"explanations":[{"id":"mine","any":["MY ERROR"],"title":"t","means":"m","try":"t"}]}"#;
        let read = read_pack(fine).unwrap();
        assert_eq!(read[0].any, ["my error"]);
    }
}
