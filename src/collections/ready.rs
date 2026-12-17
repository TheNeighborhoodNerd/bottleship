//! Ready-made tables (#523 task 7): Events, Goals and Opening hours. Each is
//! a plain table with fields chosen for what it holds, a name, and a view that
//! suits it. A new one is open to admins only until the admin changes that.
//! Goals here needs no plugin; tables a plugin made stay as they are.

use super::FieldKind;
use super::embed::View;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    Events,
    Goals,
    OpeningHours,
}

impl Ready {
    pub const ALL: [Self; 3] = [Self::Events, Self::Goals, Self::OpeningHours];

    pub fn key(self) -> &'static str {
        match self {
            Self::Events => "events",
            Self::Goals => "goals",
            Self::OpeningHours => "opening-hours",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ready| ready.key() == key)
    }

    /// The table's name before any number is added to keep it apart.
    pub fn name(self) -> &'static str {
        match self {
            Self::Events => "Events",
            Self::Goals => "Goals",
            Self::OpeningHours => "Opening hours",
        }
    }

    /// The view that suits it.
    pub fn view(self) -> View {
        match self {
            Self::Events => View::Calendar,
            Self::Goals => View::Chart,
            Self::OpeningHours => View::List,
        }
    }

    /// Fields in order: label, kind, and the choices of a choice field.
    pub fn fields(self) -> &'static [(&'static str, FieldKind, &'static str)] {
        match self {
            Self::Events => &[
                ("Name", FieldKind::Text, ""),
                ("Starts", FieldKind::Date, ""),
                ("Where", FieldKind::Text, ""),
                ("Details", FieldKind::LongText, ""),
            ],
            Self::Goals => &[
                ("Goal", FieldKind::Text, ""),
                ("Target", FieldKind::Money, ""),
                ("Raised", FieldKind::Money, ""),
            ],
            Self::OpeningHours => &[
                (
                    "Day",
                    FieldKind::Choice,
                    "Monday\nTuesday\nWednesday\nThursday\nFriday\nSaturday\nSunday",
                ),
                ("Opens", FieldKind::Text, ""),
                ("Closes", FieldKind::Text, ""),
            ],
        }
    }
}

/// A name no other table has: `Events`, then `Events 2`, `Events 3`.
pub fn free_name(ready: Ready, taken: &[String]) -> String {
    let base = ready.name();
    let used = |name: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(name));
    if !used(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !used(name))
        .unwrap_or_else(|| base.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_apart_and_every_ready_made_table_has_fields() {
        assert_eq!(free_name(Ready::Events, &[]), "Events");
        let taken = vec!["events".to_string(), "Events 2".to_string()];
        assert_eq!(free_name(Ready::Events, &taken), "Events 3");
        for ready in Ready::ALL {
            assert!(!ready.fields().is_empty());
            assert!(ready.fields().len() <= super::super::MAX_FIELDS);
            assert_eq!(Ready::from_key(ready.key()), Some(ready));
        }
        // The calendar needs a date field, the chart something to add up.
        assert!(
            Ready::Events
                .fields()
                .iter()
                .any(|f| f.1 == FieldKind::Date)
        );
        assert!(Ready::Goals.fields().iter().any(|f| f.1.is_amount()));
    }
}
