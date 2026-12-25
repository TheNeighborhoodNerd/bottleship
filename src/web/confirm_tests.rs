use super::*;

const HOST: Option<&str> = Some("bottleship.lan:8585");

#[test]
fn cancel_goes_back_to_the_page_the_form_came_from() {
    // The browser's Referer, when it names this same site: path and query kept.
    assert_eq!(
        return_address(
            None,
            Some("http://bottleship.lan:8585/containers/one?id=m&name=web&tab=console"),
            HOST
        )
        .as_deref(),
        Some("/containers/one?id=m&name=web&tab=console")
    );
    // After a wrong password the Referer is the confirm page itself: the kept field wins.
    assert_eq!(
        return_address(
            Some("/containers/one?id=m&name=web&tab=console"),
            Some("http://bottleship.lan:8585/admin/machines/console"),
            HOST
        )
        .as_deref(),
        Some("/containers/one?id=m&name=web&tab=console")
    );
    // The host is compared without regard to case.
    assert!(return_address(None, Some("https://BOTTLESHIP.lan:8585/admin/users"), HOST).is_some());
}

#[test]
fn only_a_safe_local_path_is_a_return_address() {
    for bad in [
        "https://evil.example/x",
        "//evil.example/x",
        "/\\evil.example",
        "javascript:alert(1)",
        "relative/path",
        "/a\nb",
        "",
    ] {
        assert_eq!(return_address(Some(bad), None, HOST), None, "{bad:?}");
    }
    // A Referer from another site, another port or no host header is not trusted either.
    for referrer in [
        "https://evil.example/containers/one",
        "http://bottleship.lan:9999/admin",
        "http://bottleship.lan:8585.evil.example/admin",
        "http://bottleship.lan:8585",
        "ftp://bottleship.lan:8585/admin",
    ] {
        assert_eq!(
            return_address(None, Some(referrer), HOST),
            None,
            "{referrer}"
        );
    }
    assert_eq!(
        return_address(None, Some("http://bottleship.lan:8585/admin"), None),
        None
    );
    // A bad kept field falls back to a good Referer.
    assert_eq!(
        return_address(
            Some("//evil.example"),
            Some("http://bottleship.lan:8585/admin/backups"),
            HOST
        )
        .as_deref(),
        Some("/admin/backups")
    );
}

#[test]
fn the_return_address_is_never_passed_to_the_handler() {
    assert!(is_proof(BACK_FIELD));
    assert!(is_proof(FIELD) && is_proof(CODE_FIELD));
    assert!(!is_proof("id"));
}

#[test]
fn the_confirm_page_is_drawn_in_the_section_it_came_from() {
    use crate::web::shell::is_in;
    let at = |here: &str| Ui {
        here: here.into(),
        ..Ui::default()
    };
    let from_container = shell_for(
        at("/admin/machines/console"),
        Some("/containers/one?id=m&name=web&tab=console"),
    );
    assert!(is_in(&from_container, "/containers"));
    assert!(!is_in(&from_container, "/admin/machines"));
    // No return page: the shell stays as it was.
    let kept = shell_for(at("/admin/machines/console"), None);
    assert!(is_in(&kept, "/admin/machines"));
}
