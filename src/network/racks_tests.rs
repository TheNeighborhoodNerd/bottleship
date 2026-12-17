#![allow(clippy::unwrap_used)]
use super::*;

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../../migrations/0144_network_racks.sql"))
        .unwrap();
    db
}

#[test]
fn a_rack_needs_a_name_and_a_sensible_size() {
    let db = db();
    assert_eq!(
        add_rack(&db, "  ", 12, 1).unwrap(),
        Err(Refused::NameMissing)
    );
    assert_eq!(
        add_rack(&db, "Garage", 1, 1).unwrap(),
        Err(Refused::BadSize)
    );
    assert_eq!(
        add_rack(&db, "Garage", 61, 1).unwrap(),
        Err(Refused::BadSize)
    );
    assert!(add_rack(&db, "Garage", 12, 1).unwrap().is_ok());
}

#[test]
fn things_mount_inside_the_rack_and_never_overlap() {
    let db = db();
    let rack = add_rack(&db, "Garage", 12, 1).unwrap().unwrap();
    assert_eq!(add_mount(&db, rack, 1, 2, "Switch", None).unwrap(), Ok(()));
    // Overlapping, off the top, off the bottom, empty and unknown rack.
    assert_eq!(
        add_mount(&db, rack, 2, 2, "NAS", None).unwrap(),
        Err(Refused::NoRoom)
    );
    assert_eq!(
        add_mount(&db, rack, 12, 2, "NAS", None).unwrap(),
        Err(Refused::NoRoom)
    );
    assert_eq!(
        add_mount(&db, rack, 0, 1, "NAS", None).unwrap(),
        Err(Refused::NoRoom)
    );
    assert_eq!(
        add_mount(&db, rack, 5, 1, " ", None).unwrap(),
        Err(Refused::NothingToMount)
    );
    assert_eq!(
        add_mount(&db, 999, 5, 1, "NAS", None).unwrap(),
        Err(Refused::NoSuchRack)
    );
    // A device alone is enough, and touching is not overlapping.
    assert_eq!(
        add_mount(&db, rack, 3, 1, "", Some("aa:bb:cc:dd:ee:ff")).unwrap(),
        Ok(())
    );
    let (racks, mounts) = list(&db).unwrap();
    assert_eq!(mounts.len(), 2);
    assert_eq!(free_units(&racks[0], &mounts), 9);
}

#[test]
fn removing_a_rack_takes_what_is_in_it() {
    let db = db();
    db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    let rack = add_rack(&db, "Garage", 12, 1).unwrap().unwrap();
    add_mount(&db, rack, 1, 1, "Shelf", None).unwrap().unwrap();
    delete_rack(&db, rack).unwrap();
    let (racks, mounts) = list(&db).unwrap();
    assert!(racks.is_empty() && mounts.is_empty());
}
