use super::*;

#[test]
fn image_names_are_checked() {
    assert!(reference_ok("nginx:1.27"));
    assert!(reference_ok("ghcr.io/example/app@sha256:0123abcd"));
    assert!(!reference_ok("docker://nginx"));
    assert!(!reference_ok("nginx; rm -rf /"));
    assert!(!reference_ok(&"a".repeat(300)));
    assert!(
        problem(&ImageAct::Tag {
            source: "nginx:1".into(),
            target: "x@sha256:00".into()
        })
        .is_some()
    );
    assert_eq!(
        problem(&ImageAct::Tag {
            source: "nginx:1".into(),
            target: "mine/nginx:keep".into()
        }),
        None
    );
}

#[test]
fn import_over_the_cap_is_refused_before_sending() {
    let import = "0123456789abcdef0123456789abcdef".to_string();
    assert!(
        problem(&ImageAct::ImportStart {
            size: MAX_IMPORT_BYTES + 1,
            import: import.clone()
        })
        .is_some()
    );
    assert!(
        problem(&ImageAct::ImportStart {
            size: 0,
            import: import.clone()
        })
        .is_some()
    );
    assert_eq!(problem(&ImageAct::ImportStart { size: 1024, import }), None);
}

#[test]
fn export_streams_in_pages() {
    // A full page, encoded, fits one message with room to spare.
    let page = crate::terminal::encode(&vec![0xab; PAGE_BYTES]);
    assert!(page.len() + 512 < crate::MAX_MESSAGE);
    let name = "0123456789abcdef0123456789abcdef".to_string();
    assert_eq!(
        problem(&ImageAct::ExportPage {
            export: name.clone(),
            offset: 0
        }),
        None
    );
    assert!(
        problem(&ImageAct::ExportPage {
            export: "../etc".into(),
            offset: 0
        })
        .is_some()
    );
    assert!(
        problem(&ImageAct::ImportPage {
            import: name,
            offset: 0,
            data: "A".repeat(PAGE_BYTES * 2)
        })
        .is_some()
    );
}

#[test]
fn download_names_are_plain() {
    assert_eq!(file_name("ghcr.io/o/app:1"), "ghcr.io_o_app_1.tar");
    assert_eq!(file_name("a\"b\r\n"), "a_b__.tar");
    assert_eq!(
        content_disposition("nginx:1"),
        "attachment; filename=\"nginx_1.tar\""
    );
}

#[test]
fn search_hits_are_cleaned() {
    let hits = vec![
        SearchHit {
            name: "nginx".into(),
            description: "web\u{7}".into(),
            stars: 5,
            official: true,
        },
        SearchHit {
            name: "bad name".into(),
            description: String::new(),
            stars: 0,
            official: false,
        },
    ];
    let cleaned = clean_hits(&hits);
    assert_eq!(cleaned.len(), 1);
    assert_eq!(cleaned[0].description, "web");
}
