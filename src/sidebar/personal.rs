//! Each person's own menu (#324; 2026-11-26): which of Bottleship's
//! quick-access pages are in their sidebar, and in what order. The same in
//! every theme: **a theme decides how the menu looks, never what is in it.**
//!
//! The items are a fixed list ([`MenuItem`]), stored by their word, so a row
//! can never name a page that doesn't exist. Someone who never changed their
//! menu has no rows and gets the defaults for their role. Saving writes the
//! whole list, so the order is always complete; an item added to Bottleship
//! later goes to the end of a saved menu, with its default.
//!
//! **Who may open an item is never decided here.** This module only says
//! what the person asked for. Where an item leads, and whether it leads
//! anywhere for this person, is worked out by `web::shell::menu_target` from
//! the item, the role and what is switched on, and every page keeps its own
//! guard ([`crate::access`]). Users is not an item: it is only for Settings
//! (2026-11-26 02:19).

use rusqlite::Connection;

use crate::auth::{AccountId, AuthError};
use crate::db::Db;

/// A quick-access page the menu can hold. Settings is not one: it is pinned
/// at the bottom for admins and can't be hidden, so nobody locks themselves
/// out. New views (Containers, Security…) join this list as they come, and
/// the migration's CHECK with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuItem {
    Home,
    Dashboards,
    /// Uptime: the monitor for admins, the status page for members.
    Status,
    Network,
    Machines,
    /// What each machine runs (#323): the containers view.
    Containers,
    /// Intrusion alerts (#323); only while the Security feature is on.
    Security,
}

impl MenuItem {
    /// Every item, in the default order.
    pub const ALL: [Self; 7] = [
        Self::Home,
        Self::Dashboards,
        Self::Status,
        Self::Network,
        Self::Machines,
        Self::Containers,
        Self::Security,
    ];

    /// The word stored and sent in forms.
    pub fn word(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Dashboards => "dashboards",
            Self::Status => "status",
            Self::Network => "network",
            Self::Machines => "machines",
            Self::Containers => "containers",
            Self::Security => "security",
        }
    }

    /// Reads a word back. Anything else is `None`.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.word() == word)
    }

    /// Whether the item is in a new menu. Admins start with every item;
    /// members with Home (Status is kept in the list but leads nowhere for a
    /// member, 2026-11-28, so it is never drawn for them). Dashboards are for admins (2026-11-26 02:35: "I
    /// generally don't think dashboards should be for users. Just admins."):
    /// a member can still add the item, and it only leads somewhere once an
    /// admin shares a board with them. Containers and Security are not in
    /// anyone's new menu (the admin defaults were set on 2026-11-26): an admin
    /// adds them with the page's pin or under Your menu.
    pub fn shown_by_default(self, admin: bool) -> bool {
        match self {
            Self::Home | Self::Status => true,
            Self::Dashboards | Self::Network | Self::Machines => admin,
            Self::Containers | Self::Security => false,
        }
    }
}

/// One line of a person's menu: an item and whether they keep it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuChoice {
    pub item: MenuItem,
    pub shown: bool,
}

/// The whole menu, every item once, in order: the saved rows first (by
/// their position), then any item with no row, in the default order, with
/// its default.
pub fn arrange(rows: &[(MenuItem, bool, i64)], admin: bool) -> Vec<MenuChoice> {
    let mut saved: Vec<(MenuItem, bool, i64)> = Vec::new();
    for &(item, shown, position) in rows {
        if !saved.iter().any(|(seen, _, _)| *seen == item) {
            saved.push((item, shown, position));
        }
    }
    saved.sort_by_key(|&(_, _, position)| position);
    let mut menu: Vec<MenuChoice> = saved
        .into_iter()
        .map(|(item, shown, _)| MenuChoice { item, shown })
        .collect();
    for item in MenuItem::ALL {
        if !menu.iter().any(|choice| choice.item == item) {
            menu.push(MenuChoice {
                item,
                shown: item.shown_by_default(admin),
            });
        }
    }
    menu
}

/// A change asked for on Account → Your menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuChange {
    Show(MenuItem),
    Hide(MenuItem),
    Up(MenuItem),
    Down(MenuItem),
    /// Back to the defaults for the role.
    Reset,
}

impl MenuChange {
    /// Reads a form's `change` word: `show:network`, `up:status`, `reset`.
    /// Anything else is `None`, so only real items can be named.
    pub fn from_word(word: &str) -> Option<Self> {
        if word == "reset" {
            return Some(Self::Reset);
        }
        let (verb, name) = word.split_once(':')?;
        let item = MenuItem::from_word(name)?;
        match verb {
            "show" => Some(Self::Show(item)),
            "hide" => Some(Self::Hide(item)),
            "up" => Some(Self::Up(item)),
            "down" => Some(Self::Down(item)),
            _ => None,
        }
    }

    /// The word for a form button.
    pub fn word(self) -> String {
        match self {
            Self::Reset => "reset".to_string(),
            Self::Show(item) => format!("show:{}", item.word()),
            Self::Hide(item) => format!("hide:{}", item.word()),
            Self::Up(item) => format!("up:{}", item.word()),
            Self::Down(item) => format!("down:{}", item.word()),
        }
    }
}

/// The menu after one change (a new list; `menu` is left as it was).
/// `offered` are the items that lead somewhere for this person: a move
/// swaps with the nearest of those, so it never seems to do nothing because
/// of an item they can't see. A shown item also passes over hidden ones, so
/// the menu itself always changes. Moving the first up or the last down
/// changes nothing.
pub fn apply(
    menu: &[MenuChoice],
    change: MenuChange,
    admin: bool,
    offered: &[MenuItem],
) -> Vec<MenuChoice> {
    let mut next = menu.to_vec();
    let at = |item: MenuItem| next.iter().position(|choice| choice.item == item);
    let open = |index: &usize| offered.contains(&next[*index].item);
    // A shown item swaps only with shown ones; a hidden one with any.
    let peer =
        |index: usize, other: &usize| open(other) && (!next[index].shown || next[*other].shown);
    match change {
        MenuChange::Reset => return arrange(&[], admin),
        MenuChange::Show(item) | MenuChange::Hide(item) => {
            if let Some(index) = at(item) {
                next[index].shown = matches!(change, MenuChange::Show(_));
            }
        }
        MenuChange::Up(item) => {
            if let Some(index) = at(item)
                && let Some(other) = (0..index).rev().find(|other| peer(index, other))
            {
                next.swap(index, other);
            }
        }
        MenuChange::Down(item) => {
            if let Some(index) = at(item)
                && let Some(other) = (index + 1..next.len()).find(|other| peer(index, other))
            {
                next.swap(index, other);
            }
        }
    }
    next
}

/// The saved rows of one account (unknown words are skipped, not trusted).
fn read_rows(db: &Connection, account: i64) -> rusqlite::Result<Vec<(MenuItem, bool, i64)>> {
    let mut statement =
        db.prepare("SELECT item, shown, position FROM account_menu WHERE account_id = ?1")?;
    let rows = statement.query_map([account], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (word, shown, position) = row?;
        if let Some(item) = MenuItem::from_word(&word) {
            found.push((item, shown == 1, position));
        }
    }
    Ok(found)
}

/// Replaces an account's rows with `menu`, in one transaction.
fn write_rows(db: &mut Connection, account: i64, menu: &[MenuChoice]) -> rusqlite::Result<()> {
    let transaction = db.transaction()?;
    transaction.execute("DELETE FROM account_menu WHERE account_id = ?1", [account])?;
    for (position, choice) in menu.iter().enumerate() {
        transaction.execute(
            "INSERT INTO account_menu (account_id, item, shown, position) VALUES (?1, ?2, ?3, ?4)",
            (
                account,
                choice.item.word(),
                i64::from(choice.shown),
                i64::try_from(position).unwrap_or(i64::MAX),
            ),
        )?;
    }
    transaction.commit()
}

/// One person's menu, read and written by its owner only.
pub struct PersonalMenu {
    db: Db,
}

impl PersonalMenu {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// The whole menu of `account` (the defaults if it was never changed).
    pub async fn load(
        &self,
        account: AccountId,
        admin: bool,
    ) -> Result<Vec<MenuChoice>, AuthError> {
        let id = account.get();
        let rows = self
            .db
            .read(move |db| read_rows(db, id))
            .await
            .map_err(AuthError::Db)?;
        Ok(arrange(&rows, admin))
    }

    /// Applies one change to `account`'s own menu and saves the result.
    /// `offered` as for [`apply`].
    pub async fn change(
        &self,
        account: AccountId,
        admin: bool,
        change: MenuChange,
        offered: Vec<MenuItem>,
    ) -> Result<(), AuthError> {
        let id = account.get();
        self.db
            .call(move |db| {
                let menu = arrange(&read_rows(db, id)?, admin);
                if change == MenuChange::Reset {
                    db.execute("DELETE FROM account_menu WHERE account_id = ?1", [id])?;
                    return Ok(());
                }
                write_rows(db, id, &apply(&menu, change, admin, &offered))
            })
            .await
            .map_err(AuthError::Db)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn shown(menu: &[MenuChoice]) -> Vec<&'static str> {
        menu.iter()
            .filter(|choice| choice.shown)
            .map(|choice| choice.item.word())
            .collect()
    }

    fn order(menu: &[MenuChoice]) -> Vec<&'static str> {
        menu.iter().map(|choice| choice.item.word()).collect()
    }

    #[test]
    fn words_go_both_ways_and_refuse_anything_else() {
        for item in MenuItem::ALL {
            assert_eq!(MenuItem::from_word(item.word()), Some(item));
        }
        for odd in [
            "", "people", "users", "settings", "Home", "home ", "../admin",
        ] {
            assert_eq!(MenuItem::from_word(odd), None, "{odd:?}");
        }
    }

    #[test]
    fn users_is_not_a_menu_item() {
        // 2026-11-26 02:19: users is only for Settings.
        assert!(
            MenuItem::ALL
                .iter()
                .all(|item| !matches!(item.word(), "people" | "users"))
        );
    }

    #[test]
    fn admins_start_with_five_items_and_members_with_home_and_status() {
        // Containers and Security are offered, not shown (#323).
        assert_eq!(
            shown(&arrange(&[], true)),
            ["home", "dashboards", "status", "network", "machines"]
        );
        assert_eq!(
            order(&arrange(&[], true)),
            [
                "home",
                "dashboards",
                "status",
                "network",
                "machines",
                "containers",
                "security"
            ]
        );
        assert_eq!(shown(&arrange(&[], false)), ["home", "status"]);
        // Every item is in the list either way, so it can be switched on.
        assert_eq!(arrange(&[], false).len(), MenuItem::ALL.len());
    }

    #[test]
    fn saved_rows_set_the_order_and_new_items_go_last() {
        let rows = [
            (MenuItem::Network, true, 0),
            (MenuItem::Home, false, 1),
            (MenuItem::Home, true, 9), // a second row for one item is ignored
        ];
        let menu = arrange(&rows, true);
        assert_eq!(
            order(&menu),
            [
                "network",
                "home",
                "dashboards",
                "status",
                "machines",
                "containers",
                "security"
            ]
        );
        assert_eq!(
            shown(&menu),
            ["network", "dashboards", "status", "machines"]
        );
    }

    #[test]
    fn changes_are_read_only_for_real_items() {
        assert_eq!(
            MenuChange::from_word("hide:network"),
            Some(MenuChange::Hide(MenuItem::Network))
        );
        assert_eq!(MenuChange::from_word("reset"), Some(MenuChange::Reset));
        for odd in [
            "hide:people",
            "move:home",
            "up",
            "up:",
            ":home",
            "show:settings",
            "hide:home:x",
        ] {
            assert_eq!(MenuChange::from_word(odd), None, "{odd:?}");
        }
        for change in [
            MenuChange::Show(MenuItem::Machines),
            MenuChange::Up(MenuItem::Status),
            MenuChange::Down(MenuItem::Home),
            MenuChange::Reset,
        ] {
            assert_eq!(MenuChange::from_word(&change.word()), Some(change));
        }
    }

    #[test]
    fn moving_and_hiding_make_a_new_list() {
        let menu = arrange(&[], true);
        let moved = apply(
            &menu,
            MenuChange::Up(MenuItem::Status),
            true,
            &MenuItem::ALL,
        );
        assert_eq!(
            order(&moved),
            [
                "home",
                "status",
                "dashboards",
                "network",
                "machines",
                "containers",
                "security"
            ]
        );
        // The list it came from is untouched.
        assert_eq!(order(&menu)[1], "dashboards");
        let hidden = apply(
            &moved,
            MenuChange::Hide(MenuItem::Network),
            true,
            &MenuItem::ALL,
        );
        assert_eq!(shown(&hidden), ["home", "status", "dashboards", "machines"]);
        // The ends don't move further.
        assert_eq!(
            apply(&menu, MenuChange::Up(MenuItem::Home), true, &MenuItem::ALL),
            menu
        );
        assert_eq!(
            apply(
                &menu,
                MenuChange::Down(MenuItem::Security),
                true,
                &MenuItem::ALL
            ),
            menu
        );
        assert_eq!(
            apply(&hidden, MenuChange::Reset, true, &MenuItem::ALL),
            menu
        );
    }

    #[test]
    fn a_move_skips_items_the_person_cant_open() {
        // A member's list holds Network and Machines, which lead nowhere for
        // them, and Dashboards, hidden (no board shared): Status moving up
        // passes over all three to swap with Home, so the menu they see
        // changes; the last item they can open doesn't move further down.
        let mut menu = arrange(&[], false);
        menu.swap(2, 4); // home, dashboards, machines, network, status
        let offered = [MenuItem::Home, MenuItem::Dashboards, MenuItem::Status];
        let moved = apply(&menu, MenuChange::Up(MenuItem::Status), false, &offered);
        assert_eq!(
            order(&moved),
            [
                "status",
                "dashboards",
                "machines",
                "network",
                "home",
                "containers",
                "security"
            ]
        );
        let unmoved = apply(&moved, MenuChange::Down(MenuItem::Home), false, &offered);
        assert_eq!(unmoved, moved);
    }

    fn migrated() -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut connection).unwrap();
        connection
    }

    fn add_account(db: &Connection, id: i64, role: &str) {
        db.execute(
            "INSERT INTO accounts (id, username, username_key, password_hash, role, created_at)
             VALUES (?1, ?2, ?2, 'x', ?3, 0)",
            (id, format!("person{id}"), role),
        )
        .unwrap();
    }

    #[test]
    fn a_saved_menu_comes_back_as_it_was() {
        let mut db = migrated();
        add_account(&db, 1, "admin");
        let menu = apply(
            &apply(
                &arrange(&[], true),
                MenuChange::Down(MenuItem::Home),
                true,
                &MenuItem::ALL,
            ),
            MenuChange::Hide(MenuItem::Machines),
            true,
            &MenuItem::ALL,
        );
        write_rows(&mut db, 1, &menu).unwrap();
        assert_eq!(arrange(&read_rows(&db, 1).unwrap(), true), menu);
        // Someone else's menu is still the defaults.
        add_account(&db, 2, "admin");
        assert!(read_rows(&db, 2).unwrap().is_empty());
    }

    #[test]
    fn the_table_refuses_made_up_items() {
        let db = migrated();
        add_account(&db, 1, "member");
        let refused = db.execute(
            "INSERT INTO account_menu (account_id, item, shown, position) VALUES (1, 'users', 1, 0)",
            [],
        );
        assert!(refused.is_err());
    }

    #[test]
    fn a_deleted_account_takes_its_menu_with_it() {
        let mut db = migrated();
        db.pragma_update(None, "foreign_keys", "ON").unwrap();
        add_account(&db, 1, "admin");
        write_rows(&mut db, 1, &arrange(&[], true)).unwrap();
        db.execute("DELETE FROM accounts WHERE id = 1", []).unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM account_menu", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn whoever_hid_network_keeps_it_hidden() {
        let mut db = Connection::open_in_memory().unwrap();
        crate::db::migrate_to(&mut db, 95).unwrap();
        add_account(&db, 1, "admin");
        add_account(&db, 2, "admin");
        add_account(&db, 3, "member");
        db.execute(
            "UPDATE accounts SET menu_hide_network = 1 WHERE id IN (1, 3)",
            [],
        )
        .unwrap();
        crate::db::migrate(&mut db).unwrap();
        let hid = arrange(&read_rows(&db, 1).unwrap(), true);
        assert_eq!(shown(&hid), ["home", "dashboards", "status", "machines"]);
        assert_eq!(order(&hid), order(&arrange(&[], true)));
        // A member who had ticked it keeps a member's defaults otherwise.
        let member = arrange(&read_rows(&db, 3).unwrap(), false);
        assert_eq!(shown(&member), ["home", "status"]);
        // Everyone else has no rows: the defaults.
        assert!(read_rows(&db, 2).unwrap().is_empty());
    }
}
