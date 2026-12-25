//! The signal of the host's own Wi-Fi cards, from the kernel over nl80211.
//! Read-only: listing interfaces and the access point each is joined to
//! needs no right Ghostship doesn't have. It sees what its network shows,
//! so without the host's network there is no card to ask and nothing is
//! said. A kernel with no Wi-Fi answers with an error, which is nothing too.

use std::time::Duration;

use futures_util::{StreamExt, TryStream, TryStreamExt};
use ghostship_proto::NetworkRate;
use netlink_packet_generic::GenlMessage;
use wl_nl80211::{Nl80211Attr, Nl80211InterfaceType, Nl80211Message, Nl80211StationInfo};

/// The kernel answers at once; this is for one that doesn't.
const LIMIT: Duration = Duration::from_secs(2);
/// The most interfaces and, on one, stations looked at.
const MOST_INTERFACES: usize = 64;
const MOST_STATIONS: usize = 8;
/// A signal in dBm that can be a real one.
const SIGNALS: std::ops::RangeInclusive<i8> = -120..=0;

/// Gives each Wi-Fi interface among `network` its signal.
pub async fn add(network: &mut [NetworkRate]) {
    if network.is_empty() {
        return;
    }
    // What was found before the time ran out is kept.
    let _ = tokio::time::timeout(LIMIT, ask(network)).await;
}

async fn ask(network: &mut [NetworkRate]) {
    let Ok((connection, handle, _)) = wl_nl80211::new_connection() else {
        return;
    };
    let connection = tokio::spawn(connection);
    // Ends the connection however this function ends, the time limit too.
    let _closed = Closed(connection.abort_handle());
    let found = handle.interface().get(Vec::new()).execute().await;
    for attributes in answers(found, MOST_INTERFACES).await {
        let Some((index, name)) = joined_card(&attributes) else {
            continue;
        };
        let Some(rate) = network.iter_mut().find(|rate| rate.name == name) else {
            continue;
        };
        let stations = handle.station().dump(index).execute().await;
        rate.signal = answers(stations, MOST_STATIONS)
            .await
            .iter()
            .find_map(|attributes| signal(attributes));
    }
}

struct Closed(tokio::task::AbortHandle);

impl Drop for Closed {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Up to `most` answers' attributes; an error ends the list.
async fn answers<S>(stream: S, most: usize) -> Vec<Vec<Nl80211Attr>>
where
    S: TryStream<Ok = GenlMessage<Nl80211Message>>,
{
    let mut stream = std::pin::pin!(stream.into_stream());
    let mut found = Vec::new();
    while found.len() < most {
        let Some(Ok(message)) = stream.next().await else {
            break;
        };
        found.push(message.payload.attributes);
    }
    found
}

/// A card joined to a network (not one that is an access point itself, whose
/// stations are other people's devices): its number and name.
fn joined_card(attributes: &[Nl80211Attr]) -> Option<(u32, &str)> {
    let index = attributes.iter().find_map(|one| match one {
        Nl80211Attr::IfIndex(index) => Some(*index),
        _ => None,
    })?;
    let name = attributes.iter().find_map(|one| match one {
        Nl80211Attr::IfName(name) => Some(name.as_str()),
        _ => None,
    })?;
    attributes
        .iter()
        .any(|one| matches!(one, Nl80211Attr::IfType(Nl80211InterfaceType::Station)))
        .then_some((index, name))
}

/// The averaged signal, else the last frame's.
fn signal(attributes: &[Nl80211Attr]) -> Option<i8> {
    let info = attributes.iter().find_map(|one| match one {
        Nl80211Attr::StationInfo(info) => Some(info),
        _ => None,
    })?;
    let average = info.iter().find_map(|one| match one {
        Nl80211StationInfo::SignalAvg(dbm) => Some(*dbm),
        _ => None,
    });
    let last = info.iter().find_map(|one| match one {
        Nl80211StationInfo::Signal(dbm) => Some(*dbm),
        _ => None,
    });
    average.or(last).filter(|dbm| SIGNALS.contains(dbm))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_joined_card_and_a_possible_signal_count() {
        let card = |kind| {
            vec![
                Nl80211Attr::IfIndex(3),
                Nl80211Attr::IfName("wlan0".to_string()),
                Nl80211Attr::IfType(kind),
            ]
        };
        assert_eq!(
            joined_card(&card(Nl80211InterfaceType::Station)),
            Some((3, "wlan0"))
        );
        assert_eq!(joined_card(&card(Nl80211InterfaceType::Ap)), None);

        let said = |info| [Nl80211Attr::StationInfo(info)];
        assert_eq!(
            signal(&said(vec![
                Nl80211StationInfo::Signal(-70),
                Nl80211StationInfo::SignalAvg(-55),
            ])),
            Some(-55)
        );
        assert_eq!(
            signal(&said(vec![Nl80211StationInfo::Signal(-70)])),
            Some(-70)
        );
        assert_eq!(signal(&said(vec![Nl80211StationInfo::Signal(12)])), None);
        assert_eq!(signal(&[]), None);
    }
}
