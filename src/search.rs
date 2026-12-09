//! Search (step 48, 64g, f162): finding boards, apps, pages and settings by
//! name, and search engines by keyword (`!ddg cats`).
//!
//! What can be found is decided elsewhere: everything searched comes from
//! lists already filtered by [`crate::access`], so search can't show a name
//! the person couldn't open. This module matches words and keeps the engines.

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension, params};

use crate::auth::{AdminSession, AuthError, Event, record_admin_change};
use crate::db::Db;

/// Most engines kept.
pub const MAX_ENGINES: i64 = 100;
pub const MAX_NAME_CHARS: usize = 64;
pub const MAX_KEYWORD_CHARS: usize = 8;
pub const MAX_TEMPLATE_BYTES: usize = 500;
/// Longest search, in characters; the rest is left off.
pub const MAX_QUERY_CHARS: usize = 200;
/// Most boards looked through for what is on them.
pub const MAX_BOARDS: usize = 50;
/// Most found in each group.
pub const MAX_PER_GROUP: usize = 8;

/// One search engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub id: i64,
    pub name: String,
    pub keyword: String,
    pub template: String,
    pub is_default: bool,
}

impl Engine {
    /// How it is typed: `!ddg cats`.
    pub fn typed(&self, words: &str) -> String {
        format!("!{} {words}", self.keyword).trim_end().to_string()
    }

    /// The engine's own front page, for a keyword with no words yet.
    pub fn front_page(&self) -> String {
        crate::boards::faces::frame_origin(&self.template).unwrap_or_default()
    }

    /// The address that searches for `words`.
    pub fn address(&self, words: &str) -> String {
        self.template.replace("%s", &encoded(words))
    }
}

/// `words` as they go in an address: everything but plain letters, digits
/// and `-._~` written as `%XX`.
fn encoded(words: &str) -> String {
    let mut out = String::new();
    for byte in words.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// What an admin typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineForm {
    pub name: String,
    pub keyword: String,
    pub template: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineRefused {
    Name,
    Keyword,
    KeywordTaken,
    Template,
    /// Google or YouTube, which Bottleship doesn't offer.
    Google,
    TooMany,
}

impl EngineRefused {
    pub fn field(self) -> &'static str {
        match self {
            Self::Name | Self::TooMany => "name",
            Self::Keyword | Self::KeywordTaken => "keyword",
            Self::Template | Self::Google => "template",
        }
    }
}

/// Checks and tidies an engine, all problems at once.
pub fn check(form: &EngineForm) -> Result<EngineForm, Vec<EngineRefused>> {
    let mut refused = Vec::new();
    let name = form.name.trim().to_string();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        refused.push(EngineRefused::Name);
    }
    let keyword = form.keyword.trim().trim_start_matches('!').to_lowercase();
    if keyword.is_empty()
        || keyword.len() > MAX_KEYWORD_CHARS
        || !keyword
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    {
        refused.push(EngineRefused::Keyword);
    }
    let template = form.template.trim().to_string();
    // The words may go anywhere but the machine's name, which must be plain.
    let fits = template.len() <= MAX_TEMPLATE_BYTES
        && template.contains("%s")
        && crate::boards::faces::frame_origin(&template).is_some();
    if !fits {
        refused.push(EngineRefused::Template);
    } else if is_google(&template) {
        refused.push(EngineRefused::Google);
    }
    if refused.is_empty() {
        Ok(EngineForm {
            name,
            keyword,
            template,
            is_default: form.is_default,
        })
    } else {
        Err(refused)
    }
}

/// Whether an engine's address is Google's or YouTube's (any of Google's
/// country domains too). Bottleship doesn't offer them (2026-11-25: "I
/// don't support google"), whether typed in Settings or brought in by an
/// import.
pub fn is_google(template: &str) -> bool {
    let Some(origin) = crate::boards::faces::frame_origin(template) else {
        return false;
    };
    let host = origin.split_once("://").map_or("", |(_, host)| host);
    // An IPv6 address in brackets is never Google's name.
    if host.starts_with('[') {
        return false;
    }
    let host = host
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_end_matches('.');
    let labels: Vec<&str> = host.split('.').collect();
    labels
        .iter()
        .any(|label| matches!(*label, "google" | "youtube"))
        || host == "youtu.be"
        || host.ends_with(".youtu.be")
}

/// Takes out every Google and YouTube engine (migration 93): the two that
/// migration 89 added and any added since. Run in the migration's transaction.
pub(crate) fn remove_google(transaction: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let engines: Vec<(i64, String)> = {
        let mut statement = transaction.prepare("SELECT id, template FROM search_engines")?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (id, template) in engines {
        if is_google(&template) {
            transaction.execute("DELETE FROM search_engines WHERE id = ?1", params![id])?;
        }
    }
    Ok(())
}

/// What a search asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked<'a> {
    Nothing,
    /// `!ddg cats`: an engine's keyword (or the start of one) and the words.
    Engine {
        keyword: String,
        words: &'a str,
    },
    /// `#plex`: boards and apps only.
    Things(&'a str),
    /// `>mail`: settings pages only.
    Settings(&'a str),
    Everything(&'a str),
}

/// Reads what was typed.
pub fn read(typed: &str) -> Asked<'_> {
    let typed = typed.trim();
    if let Some(rest) = typed.strip_prefix('!') {
        let (keyword, words) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        return Asked::Engine {
            keyword: keyword.to_lowercase(),
            words: words.trim(),
        };
    }
    if let Some(rest) = typed.strip_prefix('#') {
        return Asked::Things(rest.trim());
    }
    if let Some(rest) = typed.strip_prefix('>') {
        return Asked::Settings(rest.trim());
    }
    if typed.is_empty() {
        Asked::Nothing
    } else {
        Asked::Everything(typed)
    }
}

/// How well `name` fits `words`: 0 is best, `None` doesn't fit. Every word
/// typed must be in the name. No words: everything fits.
pub fn rank(name: &str, words: &str) -> Option<u8> {
    let name = name.to_lowercase();
    let words = words.to_lowercase();
    let all_in = words.split_whitespace().all(|word| name.contains(word));
    if !all_in {
        return None;
    }
    let whole = words.trim();
    Some(if name == whole {
        0
    } else if name.starts_with(whole) {
        1
    } else if name
        .split(|c: char| !c.is_alphanumeric())
        .any(|part| words.split_whitespace().any(|word| part.starts_with(word)))
    {
        2
    } else {
        3
    })
}

/// The best of `all` for `words`, best first; equals stay in their order.
pub fn best<T>(all: Vec<T>, words: &str, name: impl Fn(&T) -> &str) -> Vec<T> {
    let mut ranked: Vec<(u8, T)> = all
        .into_iter()
        .filter_map(|one| rank(name(&one), words).map(|rank| (rank, one)))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked
        .into_iter()
        .take(MAX_PER_GROUP)
        .map(|(_, one)| one)
        .collect()
}

/// The engines, kept in Bottleship's database.
#[derive(Clone)]
pub struct Engines {
    db: Db,
}

fn read_all(db: &Connection) -> rusqlite::Result<Vec<Engine>> {
    db.prepare(
        "SELECT id, name, keyword, template, is_default FROM search_engines
         ORDER BY is_default DESC, name COLLATE NOCASE, id",
    )?
    .query_map([], |row| {
        Ok(Engine {
            id: row.get(0)?,
            name: row.get(1)?,
            keyword: row.get(2)?,
            template: row.get(3)?,
            is_default: row.get(4)?,
        })
    })?
    .collect()
}

/// Writes a checked engine: a new one, or `id`'s. `Ok(Ok(false))`: gone.
pub(crate) fn write(
    db: &Connection,
    id: Option<i64>,
    form: &EngineForm,
) -> rusqlite::Result<Result<bool, Vec<EngineRefused>>> {
    let taken: Option<i64> = db
        .query_row(
            "SELECT id FROM search_engines WHERE keyword = ?1",
            [&form.keyword],
            |row| row.get(0),
        )
        .optional()?;
    if taken.is_some() && taken != id {
        return Ok(Err(vec![EngineRefused::KeywordTaken]));
    }
    if id.is_none() {
        let count: i64 =
            db.query_row("SELECT COUNT(*) FROM search_engines", [], |row| row.get(0))?;
        if count >= MAX_ENGINES {
            return Ok(Err(vec![EngineRefused::TooMany]));
        }
    } else if let Some(id) = id
        && db
            .query_row("SELECT 1 FROM search_engines WHERE id = ?1", [id], |_| {
                Ok(())
            })
            .optional()?
            .is_none()
    {
        return Ok(Ok(false));
    }
    if form.is_default {
        db.execute("UPDATE search_engines SET is_default = 0", [])?;
    }
    let values = params![form.name, form.keyword, form.template, form.is_default, id];
    let changed = match id {
        Some(_) => db.execute(
            "UPDATE search_engines SET name = ?1, keyword = ?2, template = ?3, is_default = ?4
             WHERE id = ?5",
            values,
        )?,
        None => db.execute(
            "INSERT INTO search_engines (name, keyword, template, is_default)
             SELECT ?1, ?2, ?3, ?4 WHERE ?5 IS NULL",
            values,
        )?,
    };
    Ok(Ok(changed == 1))
}

impl Engines {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn list(&self) -> Result<Vec<Engine>, AuthError> {
        self.db.read(read_all).await.map_err(AuthError::Db)
    }

    /// Adds an engine, or saves `id`'s. `Ok(Ok(false))`: it is gone.
    pub async fn save(
        &self,
        who: &AdminSession,
        id: Option<i64>,
        form: &EngineForm,
        from: IpAddr,
        now: i64,
    ) -> Result<Result<bool, Vec<EngineRefused>>, AuthError> {
        let form = match check(form) {
            Ok(form) => form,
            Err(refused) => return Ok(Err(refused)),
        };
        let who = who.clone();
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let outcome = write(&transaction, id, &form)?;
                if outcome == Ok(true) {
                    record_admin_change(
                        &transaction,
                        now,
                        &who,
                        Event::SearchEnginesChanged,
                        &form.name,
                        Some(("", form.template.as_str())),
                        from,
                    )?;
                }
                transaction.commit()?;
                Ok(outcome)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Removes an engine; `false` when it was gone.
    pub async fn remove(
        &self,
        who: &AdminSession,
        id: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let who = who.clone();
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let name: Option<String> = transaction
                    .query_row(
                        "DELETE FROM search_engines WHERE id = ?1 RETURNING name",
                        [id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(name) = &name {
                    record_admin_change(
                        &transaction,
                        now,
                        &who,
                        Event::SearchEnginesChanged,
                        name,
                        Some((name.as_str(), "")),
                        from,
                    )?;
                }
                transaction.commit()?;
                Ok(name.is_some())
            })
            .await
            .map_err(AuthError::Db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_read() {
        assert_eq!(read("  "), Asked::Nothing);
        assert_eq!(
            read("!YT  two cats "),
            Asked::Engine {
                keyword: "yt".to_string(),
                words: "two cats"
            }
        );
        assert_eq!(
            read("!"),
            Asked::Engine {
                keyword: String::new(),
                words: ""
            }
        );
        assert_eq!(read("# plex"), Asked::Things("plex"));
        assert_eq!(read(">mail"), Asked::Settings("mail"));
        assert_eq!(read(" plex "), Asked::Everything("plex"));
    }

    #[test]
    fn names_are_ranked_and_every_word_must_fit() {
        assert_eq!(rank("Plex", "plex"), Some(0));
        assert_eq!(rank("Plex Web", "plex"), Some(1));
        assert_eq!(rank("My Plex", "plex"), Some(2));
        assert_eq!(rank("Duplex", "plex"), Some(3));
        assert_eq!(rank("Home Assistant", "assistant home"), Some(2));
        assert_eq!(rank("Home", "home assistant"), None);
        assert_eq!(rank("anything", ""), Some(1));
        let names = vec!["Duplex", "My Plex", "Plex", "Sonarr"];
        assert_eq!(
            best(names, "plex", |name| name),
            ["Plex", "My Plex", "Duplex"]
        );
        assert_eq!(best(vec!["a"; 20], "", |name| name).len(), MAX_PER_GROUP);
    }

    #[test]
    fn an_engine_must_search_a_plain_address() {
        let form = |template: &str| EngineForm {
            name: " Docs ".to_string(),
            keyword: "!Docs1".to_string(),
            template: template.to_string(),
            is_default: false,
        };
        let fine = check(&form("https://docs.example.org/find?q=%s&x=1"));
        assert!(
            fine.is_ok_and(|form| form.name == "Docs" && form.keyword == "docs1"),
            "tidied"
        );
        for bad in [
            "",
            "https://example.org/",
            "https://%s.example.org/",
            "https://%s",
            "javascript:alert('%s')",
            "//example.org/%s",
            "https://a@example.org/%s",
        ] {
            assert_eq!(
                check(&form(bad)),
                Err(vec![EngineRefused::Template]),
                "{bad}"
            );
        }
        for keyword in ["", "two words", "waytoolong", "é", "a-b"] {
            let form = EngineForm {
                keyword: keyword.to_string(),
                ..form("https://example.org/%s")
            };
            assert_eq!(check(&form), Err(vec![EngineRefused::Keyword]), "{keyword}");
        }
        let engine = Engine {
            id: 1,
            name: "Docs".to_string(),
            keyword: "d".to_string(),
            template: "https://example.org/?q=%s#%s".to_string(),
            is_default: false,
        };
        assert_eq!(
            engine.address("a b&c=<\"é%s"),
            "https://example.org/?q=a%20b%26c%3D%3C%22%C3%A9%25s#a%20b%26c%3D%3C%22%C3%A9%25s"
        );
    }

    #[test]
    fn google_and_youtube_are_not_offered() {
        for google in [
            "https://www.google.com/search?q=%s",
            "https://google.co.uk/search?q=%s",
            "http://WWW.GOOGLE.DE/search?q=%s",
            "https://www.google.com./search?q=%s",
            "https://scholar.google.com:443/scholar?q=%s",
            "https://www.youtube.com/results?search_query=%s",
            "https://m.youtube.com/results?search_query=%s",
            "https://youtu.be/%s",
        ] {
            assert!(is_google(google), "{google}");
            let form = EngineForm {
                name: "G".to_string(),
                keyword: "g".to_string(),
                template: google.to_string(),
                is_default: false,
            };
            assert_eq!(check(&form), Err(vec![EngineRefused::Google]), "{google}");
        }
        for other in [
            "https://duckduckgo.com/?q=%s",
            "https://search.example.org/?q=%s&from=google",
            "https://notgoogle.com/?q=%s",
            "https://ungoogled.example.org/?q=%s",
            "https://[::1]:8080/?q=%s",
        ] {
            assert!(!is_google(other), "{other}");
        }
    }

    #[test]
    fn migration_93_takes_out_every_google_engine() -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        // As if added before the rule: straight into the table.
        db.execute_batch(
            "INSERT INTO search_engines (name, keyword, template) VALUES
                ('Google UK', 'gb', 'https://www.google.co.uk/search?q=%s'),
                ('Docs', 'docs', 'https://example.org/%s');",
        )?;
        let transaction = db.transaction()?;
        remove_google(&transaction)?;
        transaction.commit()?;
        let mut names: Vec<String> = read_all(&db)?
            .into_iter()
            .map(|engine| engine.name)
            .collect();
        names.sort();
        assert_eq!(names, ["Docs", "DuckDuckGo"]);
        Ok(())
    }

    #[test]
    fn engines_are_kept_with_one_default() -> Result<(), Box<dyn std::error::Error>> {
        let mut db = Connection::open_in_memory()?;
        crate::db::migrate(&mut db)?;
        let form = EngineForm {
            name: "Docs".to_string(),
            keyword: "docs".to_string(),
            template: "https://example.org/%s".to_string(),
            is_default: true,
        };
        assert_eq!(write(&db, None, &form)?, Ok(true));
        let all = read_all(&db)?;
        assert_eq!(all.len(), 2, "Docs and DuckDuckGo, no Google or YouTube");
        assert_eq!(all.iter().filter(|engine| engine.is_default).count(), 1);
        assert_eq!(all[0].name, "Docs");
        assert_eq!(
            write(&db, None, &form)?,
            Err(vec![EngineRefused::KeywordTaken])
        );
        assert_eq!(
            write(&db, Some(all[0].id), &form)?,
            Ok(true),
            "its own keyword"
        );
        assert_eq!(
            write(
                &db,
                Some(999),
                &EngineForm {
                    keyword: "x".to_string(),
                    ..form
                }
            )?,
            Ok(false)
        );
        Ok(())
    }
}
