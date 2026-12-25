//! Optional features, off by default (#301).
//!
//! Five extras have a switch in Settings, Optional features: intrusion
//! alerts, Prometheus metrics, publishing from Git and contact forms. One
//! switch covers the whole hub. Switching a feature off hides it and stops
//! it doing anything, but keeps its data; switching it on shows it again.
//! A new install starts with all of them off. An install that already used a
//! feature when this arrived keeps it on (migrations 95 and 154).

use rusqlite::Connection;

use crate::db::{Db, DbError};

const KEYS: [&str; 5] = [
    "feature_security",
    "feature_metrics",
    "feature_git",
    "feature_contact",
    "feature_visits",
];

/// Which optional features are on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Features {
    /// Intrusion alerts from Suricata (the Security page).
    pub security: bool,
    /// The `/metrics` page for Prometheus.
    pub metrics: bool,
    /// Publishing a website from Git.
    pub git: bool,
    /// Contact forms and the Messages page.
    pub contact: bool,
    /// Visit counts: page views, visitors, counted links and funnels.
    pub visits: bool,
}

impl Features {
    /// Everything on, for tests.
    pub const ALL: Self = Self {
        security: true,
        metrics: true,
        git: true,
        contact: true,
        visits: true,
    };

    /// The five switches in one query. A missing or odd value is off.
    pub fn read(db: &Connection) -> rusqlite::Result<Self> {
        let mut found = Self::default();
        let mut statement = db.prepare(
            "SELECT key, value FROM settings WHERE key IN
             ('feature_security', 'feature_metrics', 'feature_git', 'feature_contact',
              'feature_visits')",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (key, value) = row?;
            let on = value == "1";
            match key.as_str() {
                "feature_security" => found.security = on,
                "feature_metrics" => found.metrics = on,
                "feature_git" => found.git = on,
                "feature_contact" => found.contact = on,
                "feature_visits" => found.visits = on,
                _ => {}
            }
        }
        Ok(found)
    }

    /// Reads the switches on the database's own thread.
    pub async fn load(db: &Db) -> Result<Self, DbError> {
        db.read(Self::read).await
    }

    /// Writes all five. Call inside a transaction.
    pub fn write(&self, db: &Connection) -> rusqlite::Result<()> {
        let values = [
            self.security,
            self.metrics,
            self.git,
            self.contact,
            self.visits,
        ];
        for (key, on) in KEYS.into_iter().zip(values) {
            db.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET
                     value = excluded.value,
                     updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
                (key, if on { "1" } else { "0" }),
            )?;
        }
        Ok(())
    }
}

/// The activity log's subject for changes on the Optional features page.
pub const LOG_SUBJECT: &str = "optional features";

/// The activity log's words for a change: each feature and whether it is on.
pub fn log_words(features: &Features) -> String {
    let word = |on: bool| if on { "on" } else { "off" };
    format!(
        "intrusion alerts {}, Prometheus metrics {}, publish from Git {}, contact forms {}, visit counts {}",
        word(features.security),
        word(features.metrics),
        word(features.git),
        word(features.contact),
        word(features.visits),
    )
}

/// What the Admin is told when a Co-Admin changes the switches.
pub fn co_admin_words(co_admin: &str) -> String {
    format!("{co_admin} changed Optional features. See the activity log.")
}

#[cfg(test)]
mod tests;
