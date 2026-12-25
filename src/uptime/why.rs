//! Why a check failed (Status, 0.0.5): one of a few short codes Bottleship
//! writes itself, kept with each failed check and shown in words on a
//! check's page. Never the app's own words or the address, so nothing
//! secret (a token in an address, a password in a page) is ever kept.

/// Why a check counted as down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Nothing came back in time (no connection, refused, timed out, not
    /// allowed to be asked).
    NoAnswer,
    /// It answered with this status, which isn't one that means up.
    Status(u16),
    /// The page came back without the word it must hold.
    WordMissing,
    /// The JSON answer didn't hold the value wanted at its path.
    ValueWrong,
    /// The app's health page said it isn't well.
    HealthSaid,
    /// It answered, but this check is upside down: an answer means down.
    Answered,
    /// The DNS server answered, but not with what the check wants.
    DnsMismatch,
    /// A database didn't accept the account or its password.
    DatabaseLogin,
    /// A database let the check in but didn't answer its question.
    DatabaseQuestion,
    /// A database account can only sign in with a method this check does
    /// not speak (MongoDB's SCRAM-SHA-1): not a wrong password.
    DatabaseMethod,
}

impl Why {
    /// The code kept in the database.
    pub fn code(self) -> String {
        match self {
            Why::NoAnswer => "no_answer".into(),
            Why::Status(status) => format!("status:{status}"),
            Why::WordMissing => "word_missing".into(),
            Why::ValueWrong => "value_wrong".into(),
            Why::HealthSaid => "health_said".into(),
            Why::Answered => "answered".into(),
            Why::DnsMismatch => "dns_mismatch".into(),
            Why::DatabaseLogin => "database_login".into(),
            Why::DatabaseQuestion => "database_question".into(),
            Why::DatabaseMethod => "database_method".into(),
        }
    }

    /// A kept code read back; nothing for one this version doesn't know.
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "no_answer" => Some(Why::NoAnswer),
            "word_missing" => Some(Why::WordMissing),
            "value_wrong" => Some(Why::ValueWrong),
            "health_said" => Some(Why::HealthSaid),
            "answered" => Some(Why::Answered),
            "dns_mismatch" => Some(Why::DnsMismatch),
            "database_login" => Some(Why::DatabaseLogin),
            "database_question" => Some(Why::DatabaseQuestion),
            "database_method" => Some(Why::DatabaseMethod),
            _ => code
                .strip_prefix("status:")
                .and_then(|status| status.parse().ok())
                .map(Why::Status),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn codes_read_back_as_written() {
        for why in [
            Why::NoAnswer,
            Why::Status(503),
            Why::WordMissing,
            Why::ValueWrong,
            Why::HealthSaid,
            Why::Answered,
            Why::DnsMismatch,
            Why::DatabaseLogin,
            Why::DatabaseQuestion,
            Why::DatabaseMethod,
        ] {
            assert_eq!(Why::parse(&why.code()), Some(why));
            assert!(why.code().len() <= 24);
        }
        assert_eq!(Why::parse("status:abc"), None);
        assert_eq!(Why::parse("something new"), None);
    }
}
