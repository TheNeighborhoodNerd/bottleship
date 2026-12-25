//! The names in the lists of Caddyfile sites.

use super::*;

#[test]
fn a_site_has_a_name_whatever_its_addresses_look_like() {
    let names = Names {
        known: HashMap::from([("tv.example.com".to_string(), "Telly".to_string())]),
        here: HashMap::new(),
    };
    let cell = |all: &[&str]| {
        let all: Vec<String> = all.iter().map(|address| (*address).to_string()).collect();
        names.cell(&all).into_string()
    };
    // An app Bottleship knows, whatever scheme or port its site has.
    for address in [
        "tv.example.com",
        "tv.example.com:443",
        "http://tv.example.com:8080",
        "https://tv.example.com",
    ] {
        assert_eq!(cell(&[address]), "Telly", "{address}");
    }
    assert_eq!(cell(&["tv.example.com/films/*"]), "Telly");
    // Not the first address, but one of them.
    assert_eq!(cell(&["*.example.com", "tv.example.com:8443"]), "Telly");
    // One it doesn't know: the name the Import page would give it.
    assert_eq!(cell(&["films.example.com:8443"]), "Films");
    // Nothing to make a name from: the address as written, never empty.
    assert_eq!(cell(&["*.example.com"]), "*.example.com");
    assert_eq!(cell(&[":8080"]), ":8080");
    assert_eq!(cell(&["{$HOME_NAME}", ":8080"]), "{$HOME_NAME}");
    assert_eq!(cell(&[]), "");
}
