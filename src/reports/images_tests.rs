#![allow(clippy::unwrap_used)]
use super::*;

fn png_with_secret() -> Vec<u8> {
    let picture =
        image::RgbImage::from_fn(8, 6, |x, y| image::Rgb([x as u8 * 30, y as u8 * 40, 90]));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    let mut bytes = out.into_inner();
    // Add a text chunk (where it was taken) after the 8-byte signature and 25-byte IHDR chunk.
    let data = b"Comment\0GPS 12.3456,65.4321";
    let mut chunk = Vec::new();
    chunk.extend((data.len() as u32).to_be_bytes());
    chunk.extend(b"tEXt");
    chunk.extend(data);
    chunk.extend(crc32(&chunk[4..]).to_be_bytes());
    bytes.splice(33..33, chunk);
    bytes
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE accounts (id INTEGER PRIMARY KEY);
         CREATE TABLE reports (id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL);
         INSERT INTO accounts VALUES (1), (2);",
    )
    .unwrap();
    db.execute_batch(include_str!("../../migrations/0150_report_images.sql"))
        .unwrap();
    db
}

#[test]
fn location_data_is_removed() {
    let sent = png_with_secret();
    assert!(sent.windows(3).any(|w| w == b"GPS"));
    let (clean, width, height) = clean(&sent).unwrap();
    assert!(!clean.windows(3).any(|w| w == b"GPS"));
    assert_eq!((width, height), (8, 6));
    assert!(image::load_from_memory(&clean).is_ok());
}

#[test]
fn a_renamed_non_image_is_refused() {
    assert_eq!(
        clean(b"<html><script>alert(1)</script></html>"),
        Err(Refused::NotAPicture)
    );
    assert_eq!(clean(b"%PDF-1.7 not a picture"), Err(Refused::NotAPicture));
    assert_eq!(clean(&[]), Err(Refused::NotAPicture));
    // A real picture cut short.
    let sent = png_with_secret();
    assert_eq!(clean(&sent[..sent.len() / 2]), Err(Refused::NotAPicture));
}

#[test]
fn a_huge_picture_is_refused_before_decoding() {
    // A PNG header that says 20000 x 20000 and holds no picture data at all:
    // refused for its size, never decoded.
    let mut header = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend(b"IHDR");
    ihdr.extend(20_000u32.to_be_bytes());
    ihdr.extend(20_000u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    header.extend(13u32.to_be_bytes());
    header.extend(&ihdr);
    header.extend(crc32(&ihdr).to_be_bytes());
    let idat = [b'I', b'D', b'A', b'T', 0, 0, 0, 0];
    header.extend(4u32.to_be_bytes());
    header.extend(idat);
    header.extend(crc32(&idat).to_be_bytes());
    assert_eq!(clean(&header), Err(Refused::TooLarge));
    // Over 5 MB as sent.
    assert_eq!(clean(&vec![0u8; MAX_BYTES + 1]), Err(Refused::TooBig));
}

#[test]
fn a_stranger_cannot_open_an_image() {
    let db = db();
    db.execute("INSERT INTO reports VALUES (1, 1)", []).unwrap();
    let id = add(&db, 1, Viewer::Member(1), &png_with_secret(), 10)
        .unwrap()
        .unwrap();
    assert!(get(&db, id, Viewer::Member(1)).unwrap().is_some());
    assert!(get(&db, id, Viewer::Admin(9)).unwrap().is_some());
    assert!(get(&db, id, Viewer::Member(2)).unwrap().is_none());
    assert_eq!(
        add(&db, 1, Viewer::Member(2), &png_with_secret(), 10).unwrap(),
        Err(Refused::NotFound)
    );
}

#[test]
fn deleting_the_report_deletes_images() {
    let db = db();
    db.execute("INSERT INTO reports VALUES (1, 1)", []).unwrap();
    add(&db, 1, Viewer::Member(1), &png_with_secret(), 10)
        .unwrap()
        .unwrap();
    assert_eq!(ids(&db, 1).unwrap().len(), 1);
    db.execute("DELETE FROM reports WHERE id = 1", []).unwrap();
    let left: i64 = db
        .query_row("SELECT COUNT(*) FROM report_images", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn the_total_cap_holds_and_three_is_the_most() {
    let db = db();
    db.execute("INSERT INTO reports VALUES (1, 1)", []).unwrap();
    for _ in 0..MAX_PER_REPORT {
        add(&db, 1, Viewer::Member(1), &png_with_secret(), 10)
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        add(&db, 1, Viewer::Member(1), &png_with_secret(), 10).unwrap(),
        Err(Refused::TooMany)
    );
    // Fill the space with one stand-in row, then no new picture fits.
    db.execute("INSERT INTO reports VALUES (2, 1)", []).unwrap();
    db.execute(
        "INSERT INTO report_images (report_id, png, width, height, created_at) VALUES (1, zeroblob(?1), 1, 1, 0)",
        [MAX_TOTAL],
    )
    .unwrap();
    assert_eq!(
        add(&db, 2, Viewer::Member(1), &png_with_secret(), 10).unwrap(),
        Err(Refused::NoRoom)
    );
}

#[test]
fn one_member_cannot_use_up_the_space_for_everyone() {
    let db = db();
    db.execute("INSERT INTO reports VALUES (1, 1), (2, 1), (3, 2)", [])
        .unwrap();
    db.execute(
        "INSERT INTO report_images (report_id, png, width, height, created_at) VALUES (1, zeroblob(?1), 1, 1, 0)",
        [MAX_PER_MEMBER],
    )
    .unwrap();
    // Their own share is full, on any of their reports.
    assert_eq!(
        add(&db, 2, Viewer::Member(1), &png_with_secret(), 10).unwrap(),
        Err(Refused::NoRoom)
    );
    // Someone else, and an admin adding to the report, still can.
    assert!(
        add(&db, 3, Viewer::Member(2), &png_with_secret(), 10)
            .unwrap()
            .is_ok()
    );
    assert!(
        add(&db, 2, Viewer::Admin(9), &png_with_secret(), 10)
            .unwrap()
            .is_ok()
    );
}

#[test]
fn a_picture_can_be_drawn_away_from_the_database_and_stored_after() {
    // The handler checks, then decodes on its own thread, then stores: the
    // one writing connection is never held while a picture is decoded.
    let db = db();
    db.execute("INSERT INTO reports VALUES (1, 1)", []).unwrap();
    assert_eq!(may_add(&db, 1, Viewer::Member(1)).unwrap(), Ok(()));
    assert_eq!(
        may_add(&db, 1, Viewer::Member(2)).unwrap(),
        Err(Refused::NotFound)
    );
    let drawn = clean(&png_with_secret()).unwrap();
    // Stored again after the check: the rules still hold at that moment.
    assert_eq!(
        store(&db, 1, Viewer::Member(2), &drawn, 10).unwrap(),
        Err(Refused::NotFound)
    );
    let id = store(&db, 1, Viewer::Member(1), &drawn, 10)
        .unwrap()
        .unwrap();
    assert!(get(&db, id, Viewer::Member(1)).unwrap().is_some());
    for _ in 1..MAX_PER_REPORT {
        store(&db, 1, Viewer::Member(1), &drawn, 10)
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        store(&db, 1, Viewer::Member(1), &drawn, 10).unwrap(),
        Err(Refused::TooMany)
    );
}
