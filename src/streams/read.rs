//! What Jellyfin's `/Sessions` and Plex's `/status/sessions` answers say is
//! playing, and from which address (#517).

use std::net::{IpAddr, SocketAddr};

use serde_json::Value;

/// The most taken from one app, and the longest text kept.
const MOST: usize = 100;
const LONGEST: usize = 120;

/// How a play is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Playing,
    Paused,
    Buffering,
}

impl State {
    /// The word it is kept as.
    pub fn word(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Buffering => "buffering",
        }
    }
}

/// One thing playing for one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewing {
    /// The app's own id for the session and for what plays in it.
    pub session: String,
    pub item: String,
    pub title: String,
    pub user: String,
    pub device: String,
    /// Where the viewer is connected from, for placing only: never kept.
    pub address: Option<IpAddr>,
    /// The app says the viewer is on its own network.
    pub local: bool,
    pub state: State,
}

fn text(value: &Value, path: &str) -> String {
    let found = value.pointer(path);
    let words = match found {
        Some(Value::String(words)) => words.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => return String::new(),
    };
    words
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST)
        .collect()
}

/// An address as these apps write it: bare, bracketed, or with a port.
pub fn address(written: &str) -> Option<IpAddr> {
    let written = written.trim();
    let bare = written.trim_start_matches('[').trim_end_matches(']');
    bare.parse::<IpAddr>()
        .ok()
        .or_else(|| written.parse::<SocketAddr>().ok().map(|with| with.ip()))
        .map(|found| found.to_canonical())
}

/// `Show S02E04: Name`, or just the name.
fn episode(show: &str, season: &str, number: &str, name: &str) -> String {
    if show.is_empty() {
        return name.to_string();
    }
    match (season.parse::<u32>(), number.parse::<u32>()) {
        (Ok(season), Ok(number)) => format!("{show} S{season:02}E{number:02}: {name}"),
        _ => format!("{show}: {name}"),
    }
}

/// Jellyfin's list of sessions: those with something playing.
pub fn jellyfin(answer: &Value) -> Vec<Viewing> {
    let Some(sessions) = answer.as_array() else {
        return Vec::new();
    };
    sessions
        .iter()
        .filter(|session| session.get("NowPlayingItem").is_some_and(Value::is_object))
        .take(MOST)
        .map(|session| Viewing {
            session: text(session, "/Id"),
            item: text(session, "/NowPlayingItem/Id"),
            title: episode(
                &text(session, "/NowPlayingItem/SeriesName"),
                &text(session, "/NowPlayingItem/ParentIndexNumber"),
                &text(session, "/NowPlayingItem/IndexNumber"),
                &text(session, "/NowPlayingItem/Name"),
            ),
            user: text(session, "/UserName"),
            device: text(session, "/DeviceName"),
            address: address(&text(session, "/RemoteEndPoint")),
            local: false,
            state: if session
                .pointer("/PlayState/IsPaused")
                .and_then(Value::as_bool)
                == Some(true)
            {
                State::Paused
            } else {
                State::Playing
            },
        })
        .collect()
}

/// Plex's sessions.
pub fn plex(answer: &Value) -> Vec<Viewing> {
    let Some(rows) = answer
        .pointer("/MediaContainer/Metadata")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    rows.iter()
        .take(MOST)
        .map(|row| {
            let local = row.pointer("/Player/local").and_then(Value::as_bool) == Some(true);
            // The address the viewer has on the internet, if Plex knows it.
            let outside = address(&text(row, "/Player/remotePublicAddress"));
            let inside = address(&text(row, "/Player/address"));
            let session = text(row, "/Session/id");
            Viewing {
                session: if session.is_empty() {
                    text(row, "/sessionKey")
                } else {
                    session
                },
                item: text(row, "/ratingKey"),
                title: episode(
                    &text(row, "/grandparentTitle"),
                    &text(row, "/parentIndex"),
                    &text(row, "/index"),
                    &text(row, "/title"),
                ),
                user: text(row, "/User/title"),
                device: text(row, "/Player/title"),
                address: if local { inside } else { outside.or(inside) },
                local,
                state: match text(row, "/Player/state").as_str() {
                    "paused" => State::Paused,
                    "buffering" => State::Buffering,
                    _ => State::Playing,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn addresses_are_read_however_they_are_written() {
        for (written, meant) in [
            ("203.0.113.9", "203.0.113.9"),
            ("203.0.113.9:51000", "203.0.113.9"),
            ("::ffff:203.0.113.9", "203.0.113.9"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("[2001:db8::1]:8096", "2001:db8::1"),
        ] {
            assert_eq!(address(written), meant.parse().ok(), "{written}");
        }
        assert_eq!(address("somewhere"), None);
    }

    #[test]
    fn jellyfin_sessions_with_nothing_playing_are_left_out() {
        let answer = json!([
            { "Id": "idle", "UserName": "a", "RemoteEndPoint": "203.0.113.1" },
            {
                "Id": "s1", "UserName": "maya", "DeviceName": "TV",
                "RemoteEndPoint": "203.0.113.9",
                "PlayState": { "IsPaused": true },
                "NowPlayingItem": {
                    "Id": "i1", "Name": "Pilot", "SeriesName": "Tidewater",
                    "ParentIndexNumber": 1, "IndexNumber": 2
                }
            }
        ]);
        let found = jellyfin(&answer);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Tidewater S01E02: Pilot");
        assert_eq!(found[0].state, State::Paused);
        assert_eq!(found[0].address, "203.0.113.9".parse().ok());
    }

    #[test]
    fn plex_prefers_the_internet_address_unless_the_viewer_is_local() {
        let answer = json!({ "MediaContainer": { "Metadata": [
            { "title": "Away", "sessionKey": "1", "User": { "title": "jon" },
              "Player": { "address": "10.0.0.2", "remotePublicAddress": "203.0.113.7",
                          "local": false, "state": "buffering" } },
            { "title": "Here", "sessionKey": "2",
              "Player": { "address": "10.0.0.3", "remotePublicAddress": "203.0.113.8",
                          "local": true, "state": "playing" } }
        ] } });
        let found = plex(&answer);
        assert_eq!(found[0].address, "203.0.113.7".parse().ok());
        assert_eq!(found[0].state, State::Buffering);
        assert!(found[1].local);
        assert_eq!(found[1].address, "10.0.0.3".parse().ok());
    }
}
