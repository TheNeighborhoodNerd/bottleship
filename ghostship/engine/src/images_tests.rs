#![allow(clippy::unwrap_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt;

use super::*;

#[test]
fn references_split_into_name_and_tag() {
    assert_eq!(
        split_reference("nginx"),
        ("nginx".to_string(), "latest".to_string())
    );
    assert_eq!(
        split_reference("nginx:1.27"),
        ("nginx".to_string(), "1.27".to_string())
    );
    assert_eq!(
        split_reference("registry.example:5000/team/app:keep"),
        (
            "registry.example:5000/team/app".to_string(),
            "keep".to_string()
        )
    );
    assert_eq!(
        split_reference("registry.example:5000/team/app"),
        (
            "registry.example:5000/team/app".to_string(),
            "latest".to_string()
        )
    );
}

#[test]
fn images_need_their_word() {
    assert!(refusal(&["containers".to_string()]).is_some());
    assert_eq!(refusal(&[WORD.to_string()]), None);
}

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().unwrap_or_else(|why| panic!("{why}"))
}

#[tokio::test]
async fn uploads_arrive_in_order_and_whole() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    let name = "0123456789abcdef0123456789abcdef";
    import_start(&data, name, 6)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    import_page(&data, name, 0, b"abc")
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    // Out of order, or past the size said, is refused.
    assert!(import_page(&data, name, 0, b"abc").await.is_err());
    assert!(import_page(&data, name, 3, b"defg").await.is_err());
    import_page(&data, name, 3, b"def")
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(expected(&data, name).await, Ok(6));
    end(&data, name).await;
    assert!(expected(&data, name).await.is_err());
    // Names are checked: no path tricks.
    assert!(import_start(&data, "../../etc/passwd", 6).await.is_err());
}

#[tokio::test]
async fn export_streams_in_pages() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    let name = "fedcba9876543210fedcba9876543210";
    std::fs::create_dir_all(folder(&data)).unwrap_or_else(|why| panic!("{why}"));
    let whole = vec![7_u8; PAGE_BYTES + 10];
    std::fs::write(path(&data, name, "tar").unwrap_or_default(), &whole)
        .unwrap_or_else(|why| panic!("{why}"));
    let (first, last) = export_page(&data, name, 0)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!((first.len(), last), (PAGE_BYTES, false));
    let (second, last) = export_page(&data, name, PAGE_BYTES as u64)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!((second.len(), last), (10, true));
    end(&data, name).await;
    assert!(export_page(&data, name, 0).await.is_err());
}

#[tokio::test]
async fn at_most_two_move_at_once() {
    let dir = scratch();
    let data = dir.path().to_path_buf();
    import_start(&data, "00000000000000000000000000000001", 1)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    import_start(&data, "00000000000000000000000000000002", 1)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
    assert!(
        import_start(&data, "00000000000000000000000000000003", 1)
            .await
            .is_err()
    );
    // Ending one gives its place back, and its files are owner-only.
    let tar = path(&data, "00000000000000000000000000000002", "tar").unwrap();
    let mode = std::fs::metadata(tar).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    end(&data, "00000000000000000000000000000001").await;
    import_start(&data, "00000000000000000000000000000003", 1)
        .await
        .unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn moves_keep_room_on_the_disk() {
    assert!(room_for(KEEP_FREE_BYTES + 10, 10));
    assert!(!room_for(KEEP_FREE_BYTES + 9, 10));
    assert!(!room_for(0, 0));
    assert!(room_for(u64::MAX, u64::MAX - KEEP_FREE_BYTES));
}
