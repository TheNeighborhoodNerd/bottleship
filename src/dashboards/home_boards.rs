//! Home boards (step s64, 64d): the board `/` opens for one person, or for
//! the people in a group. Someone's own comes first, then their groups' by
//! position, then the Homepage settings (`crate::home`). One that is gone or
//! isn't for them is passed over, so a home board never shows anything its
//! own access doesn't.

use super::*;
use crate::auth::{AccountId, Session};

/// The last position a group can have.
pub const MAX_POSITION: i64 = 999;

/// A group and its home board, for the Homepage settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupHome {
    pub group: GroupId,
    pub name: String,
    pub board: Option<DashboardId>,
    pub position: i64,
}

fn visible(
    db: &Connection,
    site: HubSiteId,
    board: i64,
    viewer: &Viewer,
    at_home: bool,
) -> rusqlite::Result<bool> {
    Ok(
        read_dashboards(db, site, Some(DashboardId::new(board)), false)?
            .first()
            .is_some_and(|board| may_see_dashboard(board, viewer, at_home)),
    )
}

impl Dashboards {
    /// The home board of whoever is signed in: their own, else their groups'.
    pub async fn home_board(
        &self,
        who: &Session,
        viewer: &Viewer,
        at_home: bool,
    ) -> Result<Option<DashboardId>, AuthError> {
        let (site, account, viewer) = (self.site, who.account_id().get(), viewer.clone());
        self.read(move |db| {
            let boards: Vec<i64> = db
                .prepare(
                    "SELECT dashboard_id FROM (
                         SELECT dashboard_id, 0 AS position, 0 AS group_id
                           FROM account_home_boards
                          WHERE account_id = ?1 AND hub_site_id = ?2
                         UNION ALL
                         SELECT h.dashboard_id, h.position, h.group_id
                           FROM group_home_boards h
                           JOIN group_members m ON m.group_id = h.group_id
                          WHERE m.account_id = ?1 AND h.hub_site_id = ?2)
                      ORDER BY position, group_id",
                )?
                .query_map((account, site), |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for board in boards {
                if visible(db, site, board, &viewer, at_home)? {
                    return Ok(Some(DashboardId::new(board)));
                }
            }
            Ok(None)
        })
        .await
    }

    /// The home board someone chose for themselves.
    pub async fn own_home_board(
        &self,
        account: AccountId,
    ) -> Result<Option<DashboardId>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            db.query_row(
                "SELECT dashboard_id FROM account_home_boards
                  WHERE account_id = ?1 AND hub_site_id = ?2",
                (account.get(), site),
                |row| row.get(0).map(DashboardId::new),
            )
            .optional()
        })
        .await
    }

    /// Sets someone's own home board, or with `None` goes back to the usual
    /// one. `false` if the board is gone or isn't for them.
    pub async fn set_own_home_board(
        &self,
        account: AccountId,
        viewer: &Viewer,
        at_home: bool,
        board: Option<DashboardId>,
    ) -> Result<bool, AuthError> {
        let (site, viewer) = (self.site, viewer.clone());
        self.run(move |db| {
            let Some(board) = board else {
                db.execute(
                    "DELETE FROM account_home_boards WHERE account_id = ?1 AND hub_site_id = ?2",
                    (account.get(), site),
                )?;
                return Ok(true);
            };
            if !visible(db, site, board.get(), &viewer, at_home)? {
                return Ok(false);
            }
            db.execute(
                "INSERT INTO account_home_boards (account_id, hub_site_id, dashboard_id)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (account_id, hub_site_id) DO UPDATE
                    SET dashboard_id = excluded.dashboard_id",
                (account.get(), site, board.get()),
            )?;
            Ok(true)
        })
        .await
    }

    /// Every group with its home board, in the order they count.
    pub async fn group_homes(&self, _who: &AdminSession) -> Result<Vec<GroupHome>, AuthError> {
        let site = self.site;
        self.read(move |db| group_homes(db, site)).await
    }

    /// Sets a group's home board, or with `None` goes back to the choice for
    /// each rank. `false`, changing nothing, if the group or the board isn't
    /// there (a tampered form, or one left open while it was deleted).
    pub async fn save_group_home(
        &self,
        who: &AdminSession,
        group: GroupId,
        board: Option<DashboardId>,
        position: i64,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        let who = who.clone();
        self.run(move |db| {
            let Some(before) = group_homes(db, site)?
                .into_iter()
                .find(|home| home.group == group)
            else {
                return Ok(false);
            };
            let position = position.clamp(1, MAX_POSITION);
            let named = |board: Option<DashboardId>, position: i64| {
                let Some(board) = board else {
                    return Ok(Some(String::new()));
                };
                Ok::<_, rusqlite::Error>(
                    board_name(db, site, board)?.map(|name| format!("{name}, order {position}")),
                )
            };
            let Some(after) = named(board, position)? else {
                return Ok(false);
            };
            let was = named(before.board, before.position)?.unwrap_or_default();
            match board {
                None => db.execute(
                    "DELETE FROM group_home_boards WHERE group_id = ?1 AND hub_site_id = ?2",
                    (group.get(), site),
                )?,
                Some(board) => db.execute(
                    "INSERT INTO group_home_boards (group_id, hub_site_id, dashboard_id, position)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (group_id, hub_site_id) DO UPDATE
                        SET dashboard_id = excluded.dashboard_id, position = excluded.position",
                    (group.get(), site, board.get(), position),
                )?,
            };
            if was != after {
                record_admin_change(
                    db,
                    now,
                    &who,
                    Event::SettingChanged,
                    &format!("home board of {}", before.name),
                    Some((&was, &after)),
                    from,
                )?;
            }
            Ok(true)
        })
        .await
    }
}

fn group_homes(db: &Connection, site: HubSiteId) -> rusqlite::Result<Vec<GroupHome>> {
    db.prepare(
        "SELECT g.id, g.name, h.dashboard_id, h.position
           FROM groups g
           LEFT JOIN group_home_boards h ON h.group_id = g.id AND h.hub_site_id = ?1
          ORDER BY h.position IS NULL, h.position, g.name_key",
    )?
    .query_map([site], |row| {
        Ok(GroupHome {
            group: GroupId::new(row.get(0)?),
            name: row.get(1)?,
            board: row.get::<_, Option<i64>>(2)?.map(DashboardId::new),
            position: row.get::<_, Option<i64>>(3)?.unwrap_or(1),
        })
    })?
    .collect()
}
