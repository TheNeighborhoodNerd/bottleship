//! The add-container form's boxes read into a [`super::ContainerSpec`]'s
//! parts (C5 Task 4): commands, environment, labels, binds, lists, sizes.

use super::{Bind, EnvSetting, MAX_ITEMS};
use crate::podman::{MAX_POD_PORTS, PodPort, parse_pod_ports};

/// Splits a command line like a shell: spaces apart, quotes together.
/// `None` for an unclosed quote.
pub fn split_command(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for letter in text.chars() {
        match (quote, letter) {
            (Some(open), close) if close == open => quote = None,
            (Some(_), other) => word.push(other),
            (None, '"' | '\'') => {
                quote = Some(letter);
                started = true;
            }
            (None, space) if space.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, other) => {
                word.push(other);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    if started {
        words.push(word);
    }
    Some(words)
}

/// Words back into one line that [`split_command`] reads the same: a word
/// with a space or a quote goes in the other kind of quotes.
pub fn shell_words(list: &[String]) -> String {
    list.iter()
        .map(|word| {
            let plain = !word.is_empty()
                && !word.contains(char::is_whitespace)
                && !word.contains(['"', '\'']);
            if plain {
                word.clone()
            } else if word.contains('"') {
                format!("'{word}'")
            } else {
                format!("\"{word}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `NAME=value` lines; a line with only `NAME` keeps the value it had
/// (Duplicate, Edit).
pub fn parse_env(text: &str) -> Option<Vec<EnvSetting>> {
    let mut found = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (name, value) = match line.split_once('=') {
            Some((name, value)) => (name.trim(), Some(value.to_string())),
            None => (line, None),
        };
        if !env_name_ok(name) {
            return None;
        }
        found.push(EnvSetting {
            name: name.to_string(),
            value,
        });
    }
    (found.len() <= MAX_ITEMS).then_some(found)
}

fn env_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// `key=value` lines.
pub fn parse_labels(text: &str) -> Option<Vec<(String, String)>> {
    let mut found = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        if key.is_empty() || key.len() > 256 || !key.chars().all(|c| c.is_ascii_graphic()) {
            return None;
        }
        found.push((key.to_string(), value.to_string()));
    }
    (found.len() <= MAX_ITEMS).then_some(found)
}

/// `source:target` or `source:target:ro` lines.
pub fn parse_binds(text: &str) -> Option<Vec<Bind>> {
    let mut found = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut parts = line.split(':');
        let (source, target) = (parts.next()?.trim(), parts.next()?.trim());
        let read_only = match parts.next() {
            None => false,
            Some("ro") => true,
            Some("rw") => false,
            Some(_) => return None,
        };
        if parts.next().is_some() || source.is_empty() || !target.starts_with('/') {
            return None;
        }
        found.push(Bind {
            source: source.to_string(),
            target: target.to_string(),
            read_only,
        });
    }
    (found.len() <= MAX_ITEMS).then_some(found)
}

/// Words split by commas or lines (networks, devices, capabilities).
pub fn parse_list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .take(MAX_ITEMS)
        .map(str::to_string)
        .collect()
}

/// A container's ports as typed: a pod's (`8080:80/udp`), each with the
/// address it is published on in front if it isn't every one:
/// `127.0.0.1:8080:80`, `[::1]:8080:80`.
pub fn parse_ports(text: &str) -> Option<Vec<PodPort>> {
    let mut ports = Vec::new();
    for item in text
        .split([',', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
    {
        let pair = item.split('/').next().unwrap_or(item);
        let address = pair
            .rsplit_once(':')
            .and_then(|(rest, _)| rest.rsplit_once(':'));
        let (address, rest) = match address {
            Some((address, _)) => (Some(address), &item[address.len() + 1..]),
            None => (None, item),
        };
        let mut port = parse_pod_ports(rest)?.pop()?;
        if let Some(address) = address {
            let bare = address.trim_start_matches('[').trim_end_matches(']');
            port.host_ip = Some(bare.parse::<std::net::IpAddr>().ok()?.to_string());
        }
        ports.push(port);
    }
    (ports.len() <= MAX_POD_PORTS).then_some(ports)
}

/// "512m", "2g", "1048576" as bytes.
pub fn parse_memory(text: &str) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    if text.is_empty() {
        return Some(0);
    }
    let (number, times) = match text.chars().last()? {
        'k' => (&text[..text.len() - 1], 1024),
        'm' => (&text[..text.len() - 1], 1024 * 1024),
        'g' => (&text[..text.len() - 1], 1024 * 1024 * 1024),
        _ => (text.as_str(), 1),
    };
    number.trim().parse::<u64>().ok()?.checked_mul(times)
}

/// "1.5" CPUs as billionths.
pub fn parse_cpus(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    let cpus: f64 = text
        .parse()
        .ok()
        .filter(|cpus: &f64| *cpus > 0.0 && *cpus <= 1024.0)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let billionths = (cpus * 1e9).round() as u64;
    Some(billionths)
}
