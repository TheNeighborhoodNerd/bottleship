//! Waking a device (step 52, f154): with `wake` allowed, Ghostship sends a
//! Wake-on-LAN packet for a hardware address Bottleship names, to the
//! broadcast address of the host's own `GHOSTSHIP_SUBNET` only. Limits are
//! for the whole process, so dropping the connection can't reset them.

use std::net::Ipv4Addr;
use std::sync::Mutex;

use ghostship_proto::services::{magic_packet, wake_mac};

/// At most one wake this often, and this many an hour.
const GAP_SECONDS: i64 = 10;
const PER_HOUR: usize = 20;

static SENT: Mutex<Vec<i64>> = Mutex::new(Vec::new());

/// The subnet's broadcast address.
pub fn broadcast((network, prefix): (Ipv4Addr, u8)) -> Ipv4Addr {
    let host_bits = u32::MAX.checked_shr(u32::from(prefix)).unwrap_or(0);
    Ipv4Addr::from(u32::from(network) | host_bits)
}

/// Whether another wake may go now (and notes it if so).
fn may_send(now: i64) -> Result<(), String> {
    let mut sent = SENT.lock().map_err(|_| "try again".to_string())?;
    sent.retain(|at| *at > now - 3600);
    if sent.last().is_some_and(|last| now - last < GAP_SECONDS) {
        return Err("a wake was sent moments ago: try again in a few seconds".to_string());
    }
    if sent.len() >= PER_HOUR {
        return Err("this machine has sent as many wakes as it may this hour".to_string());
    }
    sent.push(now);
    Ok(())
}

/// Sends one wake packet, or says why not.
pub async fn wake(subnets: &[(Ipv4Addr, u8)], mac: &str, now: i64) -> Result<String, String> {
    if subnets.is_empty() {
        return Err(
            "this machine needs GHOSTSHIP_SUBNET to wake devices (see the guide)".to_string(),
        );
    }
    let Some(address) = wake_mac(mac) else {
        return Err("that isn't a hardware address a device can be woken by".to_string());
    };
    may_send(now)?;
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .map_err(|e| format!("no socket for the packet: {e}"))?;
    socket
        .set_broadcast(true)
        .map_err(|e| format!("the packet can't be broadcast: {e}"))?;
    // To each of the host's subnets: the device is on one of them.
    for subnet in subnets {
        socket
            .send_to(&magic_packet(address), (broadcast(*subnet), 9))
            .await
            .map_err(|e| format!("the packet couldn't be sent: {e}"))?;
    }
    Ok("wake packet sent".to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn broadcast_addresses() {
        assert_eq!(
            broadcast((Ipv4Addr::new(192, 168, 1, 0), 24)),
            Ipv4Addr::new(192, 168, 1, 255)
        );
        assert_eq!(
            broadcast((Ipv4Addr::new(192, 168, 108, 0), 22)),
            Ipv4Addr::new(192, 168, 111, 255)
        );
        assert_eq!(
            broadcast((Ipv4Addr::new(192, 168, 1, 8), 30)),
            Ipv4Addr::new(192, 168, 1, 11)
        );
    }

    #[tokio::test]
    async fn refused_without_a_subnet_or_a_good_address() {
        assert!(wake(&[], "02:00:00:00:00:01", 1).await.is_err());
        let subnets = [(Ipv4Addr::new(192, 168, 1, 0), 24)];
        assert!(wake(&subnets, "ff:ff:ff:ff:ff:ff", 1).await.is_err());
    }

    #[test]
    fn wakes_are_paced_for_the_whole_process() {
        let base = 1_000_000;
        assert!(may_send(base).is_ok());
        assert!(may_send(base + 1).is_err());
        for n in 1..PER_HOUR as i64 {
            let _ = may_send(base + n * GAP_SECONDS);
        }
        assert!(may_send(base + 30 * GAP_SECONDS).is_err());
        assert!(may_send(base + 3601 + 30 * GAP_SECONDS).is_ok());
    }
}
