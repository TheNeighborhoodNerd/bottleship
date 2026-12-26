//! The Users table's search, sort and pages (from Organizr's Manage Users:
//! sortable columns, a page size, a Registered column). Pure, so it is tested
//! without a page. Nothing here changes an account.

use std::collections::HashMap;

use crate::auth::{AccountListing, Rank};

pub const PAGE_SIZES: [usize; 4] = [10, 25, 50, 100];
pub const DEFAULT_SIZE: usize = 25;
/// "All": every row on one page.
pub const ALL: usize = usize::MAX;

/// Rows a page as an address or the account page says it: one of
/// [`PAGE_SIZES`] or `all`.
pub fn size_from(text: &str) -> Option<usize> {
    if text == "all" {
        return Some(ALL);
    }
    text.parse().ok().filter(|size| PAGE_SIZES.contains(size))
}

/// The same, written.
pub fn size_word(size: usize) -> String {
    if size == ALL {
        "all".to_string()
    } else {
        size.to_string()
    }
}

/// The rows a page a list starts with: the person's own choice (their account
/// page), else the list's own.
pub fn usual_size(own: usize) -> usize {
    crate::web::ui::Ui::current().personal.rows.unwrap_or(own)
}
/// Longest search text kept.
const QUERY_LETTERS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Name,
    Role,
    Registered,
    Locked,
}

impl Key {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Role => "role",
            Self::Registered => "registered",
            Self::Locked => "locked",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [Self::Name, Self::Role, Self::Registered, Self::Locked]
            .into_iter()
            .find(|key| key.word() == word)
    }
}

/// What the address asked for. Anything unknown means "as it was before".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub search: String,
    /// The column, and whether it runs low to high.
    pub sort: Option<(Key, bool)>,
    pub page: usize,
    pub size: usize,
    /// Rows a page when the address says nothing, which it then leaves out.
    pub usual: usize,
}

impl View {
    pub fn parse(
        search: Option<&str>,
        sort: Option<&str>,
        dir: Option<&str>,
        page: Option<&str>,
        size: Option<&str>,
    ) -> Self {
        let search: String = search
            .unwrap_or_default()
            .trim()
            .chars()
            .filter(|letter| !letter.is_control())
            .take(QUERY_LETTERS)
            .collect();
        let usual = usual_size(DEFAULT_SIZE);
        let size = size.and_then(size_from).unwrap_or(usual);
        Self {
            search,
            sort: sort
                .and_then(Key::parse)
                .map(|key| (key, dir != Some("down"))),
            page: page
                .and_then(|text| text.parse::<usize>().ok())
                .filter(|page| *page >= 1)
                .unwrap_or(1),
            size,
            usual,
        }
    }

    /// The address of this view with some parts changed.
    pub fn link(&self, base: &str, sort: Option<(Key, bool)>, page: usize, size: usize) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.search.is_empty() {
            parts.push(["q=", &encode(&self.search)].concat());
        }
        if let Some((key, up)) = sort {
            parts.push(["sort=", key.word()].concat());
            parts.push(["dir=", if up { "up" } else { "down" }].concat());
        }
        if page > 1 {
            parts.push(format!("page={page}"));
        }
        if size != self.usual {
            parts.push(["per=", &size_word(size)].concat());
        }
        if parts.is_empty() {
            base.to_string()
        } else {
            [base, "?", &parts.join("&")].concat()
        }
    }

    /// Where a click on a column's heading goes: first up, then down, then
    /// back to the first order.
    pub fn next_sort(&self, key: Key) -> Option<(Key, bool)> {
        match self.sort {
            Some((now, true)) if now == key => Some((key, false)),
            Some((now, false)) if now == key => None,
            _ => Some((key, true)),
        }
    }
}

/// Everything but letters, digits and `-._~` as `%XX`.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// When each account was made, by account number.
pub fn registered_at(db: &rusqlite::Connection) -> rusqlite::Result<HashMap<i64, i64>> {
    db.prepare("SELECT id, created_at FROM accounts")?
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?
        .collect()
}

/// One page of the table.
pub struct Slice<'a> {
    pub rows: Vec<&'a AccountListing>,
    /// How many match the search, over all pages.
    pub total: usize,
    pub page: usize,
    pub pages: usize,
}

const fn rank_order(rank: Rank) -> u8 {
    match rank {
        Rank::Admin => 0,
        Rank::CoAdmin => 1,
        Rank::SuperUser => 2,
        Rank::PowerUser => 3,
        Rank::User => 4,
    }
}

fn matches(account: &AccountListing, search: &str) -> bool {
    if search.is_empty() {
        return true;
    }
    let search = search.to_lowercase();
    account.username.to_lowercase().contains(&search)
        || account
            .email
            .as_ref()
            .is_some_and(|email| email.address.to_lowercase().contains(&search))
}

/// Search, sort and cut into pages. `registered` is when each account was made.
pub fn apply<'a>(
    accounts: &'a [AccountListing],
    registered: &HashMap<i64, i64>,
    view: &View,
) -> Slice<'a> {
    let mut rows: Vec<&AccountListing> = accounts
        .iter()
        .filter(|account| matches(account, &view.search))
        .collect();
    if let Some((key, up)) = view.sort {
        rows.sort_by(|a, b| {
            let order = match key {
                Key::Name => a.username.to_lowercase().cmp(&b.username.to_lowercase()),
                Key::Role => rank_order(a.rank).cmp(&rank_order(b.rank)),
                Key::Registered => registered
                    .get(&a.id.get())
                    .cmp(&registered.get(&b.id.get())),
                Key::Locked => a.locked.is_some().cmp(&b.locked.is_some()),
            };
            // Ties keep the table's own order, so a sort never shuffles equals.
            if up { order } else { order.reverse() }
        });
    }
    let total = rows.len();
    let pages = total.div_ceil(view.size).max(1);
    let page = view.page.min(pages);
    let rows = rows
        .into_iter()
        .skip((page - 1) * view.size)
        .take(view.size)
        .collect();
    Slice {
        rows,
        total,
        page,
        pages,
    }
}

#[cfg(test)]
#[path = "user_table_tests.rs"]
mod tests;
