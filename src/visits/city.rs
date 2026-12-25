//! Which city an address is in (#517), from DB-IP's free "IP to City Lite"
//! list (<https://db-ip.com>, CC BY 4.0), shipped inside the container
//! image. The list is big, so it is read from disk only while there is a
//! new address to place, and let go afterwards. Nothing is looked up online.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// Where the image puts the list, unless `BOTTLESHIP_CITIES` says otherwise.
pub const DEFAULT_PATH: &str = "/usr/share/bottleship/cities.mmdb";

/// A city, as near as the list knows: never a street or a house.
#[derive(Debug, Clone, PartialEq)]
pub struct City {
    /// Two-letter country code.
    pub country: String,
    /// The state or province.
    pub region: Option<String>,
    pub city: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
}

/// Where the list is.
pub fn path() -> PathBuf {
    std::env::var_os("BOTTLESHIP_CITIES")
        .map(PathBuf::from)
        .unwrap_or_else(|| DEFAULT_PATH.into())
}

/// The city list, opened.
pub struct Cities {
    reader: maxminddb::Reader<Vec<u8>>,
}

impl std::fmt::Debug for Cities {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cities")
    }
}

impl Cities {
    /// Reads the list at `path`; `None` if there is none or it won't open.
    pub fn open(path: &Path) -> Option<Self> {
        match maxminddb::Reader::open_readfile(path) {
            Ok(reader) => Some(Self { reader }),
            Err(error) => {
                eprintln!(
                    "Bottleship has no city list at {} ({error}), so the map can't place viewers.",
                    path.display()
                );
                None
            }
        }
    }

    /// The city of `address`, if the list knows where it is.
    pub fn of(&self, address: IpAddr) -> Option<City> {
        let found = self.reader.lookup(address.to_canonical()).ok()?;
        let record: maxminddb::geoip2::City<'_> = found.decode().ok()??;
        let country = record.country.iso_code?;
        if country.len() != 2 || !country.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        let latitude = record.location.latitude?;
        let longitude = record.location.longitude?;
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return None;
        }
        Some(City {
            country: country.to_ascii_uppercase(),
            region: record
                .subdivisions
                .first()
                .and_then(|region| region.names.english)
                .and_then(plain_name),
            city: record.city.names.english.and_then(plain_name),
            // Two places after the point: about a kilometre, finer than the
            // list is anyway.
            latitude: (latitude * 100.0).round() / 100.0,
            longitude: (longitude * 100.0).round() / 100.0,
        })
    }
}

/// A name without the district DB-IP sometimes adds in brackets.
fn plain_name(name: &str) -> Option<String> {
    let name = name.split(" (").next().unwrap_or(name).trim();
    (!name.is_empty()).then(|| name.chars().filter(|c| !c.is_control()).take(80).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_district_in_brackets_is_left_off() {
        assert_eq!(plain_name("Dallas (Oak Lawn)").as_deref(), Some("Dallas"));
        assert_eq!(plain_name("Houston").as_deref(), Some("Houston"));
        assert_eq!(plain_name("  "), None);
    }

    #[test]
    fn a_missing_list_places_nobody() {
        assert!(Cities::open(Path::new("/nonexistent/cities.mmdb")).is_none());
    }
}
