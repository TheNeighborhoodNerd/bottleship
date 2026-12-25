#![allow(clippy::unwrap_used)]
use super::*;

fn db_with_table() -> Connection {
    let mut connection = Connection::open_in_memory().unwrap();
    crate::db::migrate(&mut connection).unwrap();
    connection.execute("PRAGMA foreign_keys = OFF", []).unwrap();
    connection
        .execute(
            "INSERT INTO collections (id, slug, name, made_at) VALUES (1, 'gifts', 'Gifts', 0)",
            [],
        )
        .unwrap();
    for (position, (key, kind)) in [("amount", "number"), ("site", "text"), ("when", "date")]
        .iter()
        .enumerate()
    {
        connection
            .execute(
                "INSERT INTO collection_fields (collection_id, key, label, kind, position) VALUES (1, ?1, ?1, ?2, ?3)",
                params![key, kind, position as i64],
            )
            .unwrap();
    }
    connection
}

#[test]
fn the_field_list_names_real_fields_once() {
    let fields = ["amount", "site"];
    assert_eq!(
        parse_mapping("amount=amount\n site = from_site ", &fields).unwrap(),
        [
            ("amount".to_string(), "amount".to_string()),
            ("site".to_string(), "from_site".to_string())
        ]
    );
    for bad in [
        "",
        "amount",
        "nothing=x",
        "amount=a\namount=b",
        "amount=bad name",
        "amount=",
    ] {
        assert_eq!(
            parse_mapping(bad, &fields),
            Err(Refused::MappingBad),
            "{bad:?}"
        );
    }
}

#[test]
fn only_the_right_address_and_token_get_in_and_neither_is_stored() {
    let db = db_with_table();
    assert_eq!(
        make(&db, 1, "amount=amount", "", 1, 0).unwrap(),
        Err(Refused::TokenMissing)
    );
    let secret = make(&db, 1, "amount=amount\nsite=type", "tok-123", 1, 0)
        .unwrap()
        .unwrap();
    let (notice, same) = find(&db, &secret, "tok-123").unwrap().unwrap();
    assert!(same);
    assert_eq!(notice.mapping.len(), 2);
    assert!(!find(&db, &secret, "wrong").unwrap().unwrap().1);
    assert!(find(&db, "not-the-address", "tok-123").unwrap().is_none());
    // Only fingerprints are in the table.
    let (secret_hash, token_hash): (Vec<u8>, Vec<u8>) = db
        .query_row(
            "SELECT secret_hash, token_hash FROM collection_notices",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(!String::from_utf8_lossy(&secret_hash).contains(&secret));
    assert_eq!(token_hash.len(), 32);
    // A new address replaces the old.
    let again = make(&db, 1, "amount=amount", "tok-123", 1, 1)
        .unwrap()
        .unwrap();
    assert!(find(&db, &secret, "tok-123").unwrap().is_none());
    assert!(find(&db, &again, "tok-123").unwrap().is_some());
}

#[test]
fn everything_not_on_the_list_is_dropped() {
    let notice = Notice {
        collection_id: 1,
        mapping: vec![
            ("amount".into(), "amount".into()),
            ("site".into(), "type".into()),
        ],
        made_by: None,
    };
    let json: Value = serde_json::json!({
        "verification_token": "tok", "amount": "12.50", "type": "Donation",
        "from_name": "Jo Donor", "email": "jo@example.com", "message": "hi", "url": "https://x"
    });
    let kept = values(&notice, &json);
    assert_eq!(
        kept,
        [
            ("amount".to_string(), "12.50".to_string()),
            ("site".to_string(), "Donation".to_string())
        ]
    );
    let text = format!("{kept:?}");
    for secret in ["Jo Donor", "jo@example.com", "hi\"", "tok"] {
        assert!(!text.contains(secret), "{secret}");
    }
}

#[test]
fn json_and_a_data_form_are_both_read() {
    let direct = read_body(br#" {"verification_token":"t","amount":"3"} "#).unwrap();
    assert_eq!(token_in(&direct), Some("t"));
    let form = read_body(b"data=%7B%22verification_token%22%3A%22t%22%2C%22amount%22%3A%223%22%7D")
        .unwrap();
    assert_eq!(token_in(&form), Some("t"));
    assert!(read_body(b"data=not-json").is_none());
    assert!(read_body(&vec![b' '; MAX_BODY + 1]).is_none());
}

#[test]
fn a_table_takes_thirty_a_minute() {
    let ok = (0..PER_MINUTE).all(|_| allow(900, 6000));
    assert!(ok);
    assert!(!allow(900, 6001));
    assert!(allow(900, 6060));
}
