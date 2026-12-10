//! Roadmap step 6, from a browser's side: groups, the admin backend,
//! settings in the browser, and the activity log.
//!
//! "Done when": the admin creates a group and a user in it, changes a setting
//! in the browser, and sees both changes in the activity log.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use bottleship::auth::{AdminSession, Auth, Event, Role, SecretKey, Session, SiteSettings};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use http_body_util::BodyExt;
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "bottleship.lan:8585";
const PASSWORD: &str = "correct horse battery";
const ADDRESS: &str = "192.168.1.20:50000";

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn location(&self) -> &str {
        self.headers["location"].to_str().unwrap()
    }
}

/// One person's browser: it remembers the login cookie, like a real one.
#[derive(Default)]
struct Browser {
    cookie: Option<String>,
}

struct Site {
    app: Router,
    auth: Auth,
    db: bottleship::db::Db,
    _folder: TempDir,
}

impl Site {
    /// A site whose admin, Sam, has PASSWORD.
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let config = Config::with_data_dir(folder.path().to_path_buf());
        let db = bottleship::db::open(&config).await.unwrap();
        // These tests use the optional features; they start switched on (#301).
        db.call(|db| bottleship::features::Features::ALL.write(db))
            .await
            .unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let app = router(AppState {
            backups: bottleship::backup::Backups::new(db.clone(), auth.backup_sealer(), None),
            mail: bottleship::mail::Mail::new(
                db.clone(),
                auth.mail_sealer(),
                std::sync::Arc::new(bottleship::mail::Mailbox::default()),
            ),
            jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
            plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
            oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
            visits: bottleship::visits::Visits::new(),
            updates: bottleship::updates::Updates::new(db.clone()),
            icons: bottleship::icons::Icons::new(db.clone()),
            caddy: bottleship::caddy::Caddy::new(db.clone(), Default::default()),
            events: bottleship::events::Events::new(db.clone()),
            library: None,
            db: db.clone(),
            auth: auth.clone(),
            home_networks: Vec::new().into(),
        });
        auth.create_first_admin("Sam", PASSWORD, now())
            .await
            .unwrap();
        Self {
            app,
            auth,
            db,
            _folder: folder,
        }
    }

    async fn send(
        &self,
        browser: &mut Browser,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> Answer {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", HOST);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(cookie) = &browser.cookie {
            request = request.header("cookie", cookie.as_str());
        }
        let mut request = request.body(Body::from(body)).unwrap();
        let peer: SocketAddr = ADDRESS.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));

        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        for set in headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            if set.contains("Max-Age=0") {
                browser.cookie = None;
            } else {
                browser.cookie = Some(set.split(';').next().unwrap().to_string());
            }
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        Answer {
            status,
            headers,
            body: String::from_utf8(bytes.to_vec()).unwrap(),
        }
    }

    async fn get(&self, browser: &mut Browser, path: &str) -> Answer {
        self.send(browser, Method::GET, path, &[], String::new())
            .await
    }

    /// A form sent from Bottleship's own page, the way a browser does.
    async fn post(&self, browser: &mut Browser, path: &str, form: &str) -> Answer {
        self.send(
            browser,
            Method::POST,
            path,
            &[("sec-fetch-site", "same-origin")],
            form.to_string(),
        )
        .await
    }

    /// A browser signed in as `username` with `password`.
    async fn signed_in(&self, username: &str, password: &str) -> Browser {
        let mut browser = Browser::default();
        let answer = self
            .post(
                &mut browser,
                "/login",
                &format!("username={username}&password={}", encoded(password)),
            )
            .await;
        assert_eq!(answer.status, StatusCode::SEE_OTHER, "{}", answer.body);
        assert!(browser.cookie.is_some());
        browser
    }

    /// What someone whose account an admin made does first: choose their
    /// own password. Until then every page sends them to the form.
    async fn choose_own_password(&self, browser: &mut Browser, given: &str) {
        let blocked = self.get(browser, "/admin").await;
        assert_eq!(blocked.status, StatusCode::SEE_OTHER);
        assert_eq!(
            blocked.location(),
            "/account?notice=choose_password&next=/admin"
        );
        let mine = "my very own password";
        let changed = self
            .post(
                browser,
                "/account/password",
                &format!(
                    "current_password={}&new_password={1}&new_password_again={1}",
                    encoded(given),
                    encoded(mine)
                ),
            )
            .await;
        assert_eq!(changed.location(), "/account?notice=password_changed");
    }

    /// Sam's admin session, for reading the back end directly.
    async fn sam(&self, browser: &Browser) -> AdminSession {
        let token = browser
            .cookie
            .as_deref()
            .and_then(|cookie| cookie.strip_prefix("bottleship_session="))
            .unwrap();
        match self.auth.session_for_token(token, now()).await.unwrap() {
            Some(Session::Admin(admin)) => admin,
            Some(Session::TwoStepAdmin(admin)) => admin.as_admin(),
            other => panic!("expected an admin, got {other:?}"),
        }
    }

    /// Makes a group through the page and returns its number.
    async fn make_group(&self, admin: &mut Browser, name: &str) -> i64 {
        let made = self
            .post(
                admin,
                "/admin/users/groups",
                &format!("name={}", encoded(name)),
            )
            .await;
        assert_eq!(made.location(), "/admin/users/groups?notice=created");
        let session = self.sam(admin).await;
        self.auth
            .groups(&session)
            .await
            .unwrap()
            .into_iter()
            .find(|group| group.name == name)
            .unwrap()
            .id
            .get()
    }
}

fn now() -> i64 {
    bottleship::web::now()
}

fn encoded(text: &str) -> String {
    text.replace(' ', "+")
}

fn title(html: &str) -> &str {
    let start = html.find("<title>").unwrap() + "<title>".len();
    let end = html.find("</title>").unwrap();
    &html[start..end]
}

// ----- "done when" ----------------------------------------------------------

#[tokio::test]
async fn the_admin_makes_a_group_and_a_user_in_it_changes_a_setting_and_sees_it_all_logged() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;

    let family = site.make_group(&mut admin, "Family").await;
    let made = site
        .post(
            &mut admin,
            "/admin/users/new",
            &format!(
                "username=Robin&password={0}&password_again={0}&role=member&group={family}",
                encoded("robins own long password")
            ),
        )
        .await;
    assert_eq!(made.location(), "/admin/users?notice=created");

    let users = site.get(&mut admin, "/admin/users?notice=created").await;
    assert!(users.body.contains("The account was made."));
    assert!(users.body.contains("<th scope=\"row\">Robin"));
    // An admin made the account, so Robin must choose a password first.
    assert!(users.body.contains("Must choose a password"));
    // Robin's row has the Family box ticked.
    let row = &users.body[users.body.find("<th scope=\"row\">Robin").unwrap()..];
    let family_box = &row[..row.find(">Family</label>").unwrap()];
    assert!(family_box[family_box.rfind("<input").unwrap()..].contains("checked"));

    let saved = site
        .post(
            &mut admin,
            "/admin/settings",
            "site_name=My+lab&activity_days=30",
        )
        .await;
    assert_eq!(saved.location(), "/admin/settings?notice=saved");

    let log = site.get(&mut admin, "/admin/activity").await;
    assert_eq!(log.status, StatusCode::OK);
    let body = &log.body;
    for expected in [
        "Added a group",
        "Family",
        "Made an account",
        "Robin",
        "Changed a setting",
        "Site name",
        "Before: Bottleship",
        "After: My lab",
        "192.168.1.20",
    ] {
        assert!(body.contains(expected), "missing {expected:?} in the log");
    }
    // Newest first: the setting change comes before the new account.
    assert!(body.find("Changed a setting").unwrap() < body.find("Made an account").unwrap());
    assert!(body.contains("Sign-ins and changes from the last 30 days"));

    // Robin can sign in with the starting password the admin chose.
    let robin = site.signed_in("Robin", "robins own long password").await;
    assert!(robin.cookie.is_some());
}

#[tokio::test]
async fn a_users_row_with_nothing_to_change_has_no_save() {
    // Design review 2 (#234): the Admin's own row had a Save with nothing
    // to save (rank fixed, no groups to tick).
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let page = site.get(&mut admin, "/admin/users").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("class=\"row-form\""), "{}", page.body);
    // The Co-Admin warning is a notice, not a hint.
    assert!(page.body.contains("notice-important"), "{}", page.body);
}

#[tokio::test]
async fn the_new_site_name_shows_on_every_page_at_once() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    site.post(
        &mut admin,
        "/admin/settings",
        "site_name=%3CMy%3E+lab&activity_days=90",
    )
    .await;

    let mut stranger = Browser::default();
    let sign_in = site.get(&mut stranger, "/login").await;
    // Escaped like everything else a person typed.
    assert_eq!(title(&sign_in.body), "Sign in – &lt;My&gt; lab");
    assert!(
        sign_in
            .body
            .contains("<span class=\"site-name\">&lt;My&gt; lab</span>")
    );
    // Even a refusal made before any page code runs.
    let refused = site.get(&mut stranger, "/admin").await;
    assert!(title(&refused.body).ends_with(" – &lt;My&gt; lab"));
}

#[tokio::test]
async fn times_show_in_the_chosen_time_zone() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let form = site.get(&mut admin, "/admin/settings").await;
    assert!(form.body.contains("<optgroup label=\"Europe\">"));
    assert!(form.body.contains("<option value=\"UTC\" selected>"));

    let saved = site
        .post(
            &mut admin,
            "/admin/settings",
            "site_name=Bottleship&activity_days=90&time_zone=Asia%2FKolkata",
        )
        .await;
    assert_eq!(saved.location(), "/admin/settings?notice=saved");
    // India is 5 hours 30 minutes ahead of UTC all year; the log says IST.
    let log = site.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains(" IST</time>"), "{}", log.body);
    assert!(log.body.contains("Time zone"));

    // A made-up zone is refused, and the chosen one stays.
    let refused = site
        .post(
            &mut admin,
            "/admin/settings",
            "site_name=Bottleship&activity_days=90&time_zone=Mars%2FBase",
        )
        .await;
    assert!(refused.body.contains("Choose a time zone from the list"));
    // The section with the problem is open; the others show what they are set
    // to, folded (design critique 2026-11-28).
    assert!(
        refused
            .body
            .contains("<details class=\"change-fold\" open><summary><span class=\"change-now\">Time zone: Asia/Kolkata"),
        "{}",
        refused.body
    );
    let form = site.get(&mut admin, "/admin/settings").await;
    assert!(
        form.body
            .contains("<details class=\"change-fold\"><summary><span class=\"change-now\">Time zone: Asia/Kolkata"),
        "{}",
        form.body
    );
    assert!(
        form.body
            .contains("<option value=\"Asia/Kolkata\" selected>")
    );
}

// ----- who may do what ------------------------------------------------------

#[tokio::test]
async fn members_and_strangers_cannot_open_or_use_the_admin_backend() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let session = site.sam(&admin).await;
    site.auth
        .create_account(&session, "Robin", PASSWORD, Role::Member, now())
        .await
        .unwrap();
    let mut robin = site.signed_in("Robin", PASSWORD).await;
    site.choose_own_password(&mut robin, PASSWORD).await;
    let mut stranger = Browser::default();

    for path in [
        "/admin/users",
        "/admin/users/new",
        "/admin/settings",
        "/admin/activity",
    ] {
        assert_eq!(
            site.get(&mut robin, path).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            site.get(&mut stranger, path).await.status,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
        assert_eq!(
            site.get(&mut admin, path).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
    for (path, form) in [
        ("/admin/users/groups", "name=Robins+group"),
        ("/admin/settings", "site_name=Robins&activity_days=7"),
        (
            "/admin/users/new",
            "username=Kim&password=a+long+password+here&password_again=a+long+password+here",
        ),
    ] {
        assert_eq!(
            site.post(&mut robin, path, form).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    // Nothing changed.
    assert!(site.auth.groups(&session).await.unwrap().is_empty());
    assert_eq!(
        site.auth.site_settings().await.unwrap(),
        SiteSettings::default()
    );
    assert_eq!(site.auth.accounts(&session).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_neighbouring_app_cannot_send_admin_forms() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let forged = site
        .send(
            &mut admin,
            Method::POST,
            "/admin/settings",
            &[("sec-fetch-site", "same-site")],
            "site_name=Hijacked&activity_days=7".to_string(),
        )
        .await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    assert_eq!(
        site.auth.site_settings().await.unwrap(),
        SiteSettings::default()
    );
}

// ----- groups ----------------------------------------------------------------

#[tokio::test]
async fn group_names_are_checked_and_shown_safely() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;

    let blank = site
        .post(&mut admin, "/admin/users/groups", "name=+++")
        .await;
    assert_eq!(title(&blank.body), "Error: Groups – Bottleship");
    assert!(blank.body.contains("Enter a group name"));

    site.make_group(&mut admin, "Family").await;
    let again = site
        .post(&mut admin, "/admin/users/groups", "name=FAMILY")
        .await;
    assert!(
        again
            .body
            .contains("There is already a group with that name")
    );
    // What was typed comes back, so it can be fixed.
    assert!(again.body.contains("value=\"FAMILY\""));

    site.make_group(&mut admin, "<b>Band</b>").await;
    let list = site.get(&mut admin, "/admin/users/groups").await;
    assert!(list.body.contains("&lt;b&gt;Band&lt;/b&gt;"));
    assert!(!list.body.contains("<b>Band"));
}

#[tokio::test]
async fn deleting_a_group_asks_first_and_keeps_its_members_accounts() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let family = site.make_group(&mut admin, "Family").await;
    let session = site.sam(&admin).await;
    site.auth
        .create_account_in_groups(
            &session,
            "Robin",
            PASSWORD,
            bottleship::auth::Rank::User,
            vec![bottleship::auth::GroupId::new(family)],
            None,
            now(),
        )
        .await
        .unwrap();

    // Opening the "delete" page only asks.
    let ask = site
        .get(
            &mut admin,
            &format!("/admin/users/groups/delete?id={family}"),
        )
        .await;
    assert!(ask.body.contains("Delete this group?"));
    assert_eq!(site.auth.groups(&session).await.unwrap().len(), 1);

    let done = site
        .post(
            &mut admin,
            "/admin/users/groups/delete",
            &format!("id={family}"),
        )
        .await;
    assert_eq!(done.location(), "/admin/users/groups?notice=deleted");
    assert!(site.auth.groups(&session).await.unwrap().is_empty());
    let accounts = site.auth.accounts(&session).await.unwrap();
    let robin = accounts.iter().find(|a| a.username == "Robin").unwrap();
    assert!(robin.groups.is_empty());

    // Again: it's gone, and the page says so instead of failing.
    let again = site
        .post(
            &mut admin,
            "/admin/users/groups/delete",
            &format!("id={family}"),
        )
        .await;
    assert_eq!(again.location(), "/admin/users/groups?notice=gone");
}

/// The delete page must not offer to delete the Admin, or yourself: the
/// delete would be refused anyway, after the admin had been asked "are you
/// sure?".
#[tokio::test]
async fn the_delete_page_explains_who_cannot_be_deleted_instead_of_asking() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let session = site.sam(&admin).await;
    site.auth
        .create_account_in_groups(
            &session,
            "Robin",
            PASSWORD,
            bottleship::auth::Rank::User,
            Vec::new(),
            None,
            now(),
        )
        .await
        .unwrap();
    let accounts = site.auth.accounts(&session).await.unwrap();
    let id_of = |name: &str| {
        accounts
            .iter()
            .find(|a| a.username == name)
            .unwrap()
            .id
            .get()
    };

    let own = site
        .get(
            &mut admin,
            &format!("/admin/users/delete?id={}", id_of("Sam")),
        )
        .await;
    assert_eq!(own.status, StatusCode::SEE_OTHER, "{}", own.body);
    assert_eq!(own.location(), "/admin/users?notice=owner");

    let robin = site
        .get(
            &mut admin,
            &format!("/admin/users/delete?id={}", id_of("Robin")),
        )
        .await;
    assert_eq!(robin.status, StatusCode::OK);
    assert!(robin.body.contains("Robin"));
}

#[tokio::test]
async fn changing_someones_groups_is_logged_with_before_and_after() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let family = site.make_group(&mut admin, "Family").await;
    let band = site.make_group(&mut admin, "Band").await;
    let session = site.sam(&admin).await;
    site.auth
        .create_account(&session, "Robin", PASSWORD, Role::Member, now())
        .await
        .unwrap();
    let robin = site
        .auth
        .accounts(&session)
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.username == "Robin")
        .unwrap();

    // The users table has Robin's group boxes in Robin's row.
    let table = site.get(&mut admin, "/admin/users").await;
    assert!(
        table
            .body
            .contains(&format!("form=\"user-{}\"", robin.id.get()))
    );
    assert!(table.body.contains("Groups for Robin"));

    let saved = site
        .post(
            &mut admin,
            "/admin/users",
            &format!(
                "id={}&group={family}&group={band}&group=99999",
                robin.id.get()
            ),
        )
        .await;
    assert_eq!(saved.location(), "/admin/users?notice=saved");

    let entries = site.auth.activity(&session, None, 10).await.unwrap();
    let change = &entries[0];
    assert_eq!(change.event, Some(Event::GroupsChanged));
    assert_eq!(change.subject.as_deref(), Some("Robin"));
    assert_eq!(change.before.as_deref(), Some(""));
    // Made-up group 99999 is ignored; names are listed in name order.
    assert_eq!(change.after.as_deref(), Some("Band, Family"));
}

// ----- settings ----------------------------------------------------------------

#[tokio::test]
async fn settings_problems_are_explained_and_nothing_is_saved() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;

    let blank = site
        .post(
            &mut admin,
            "/admin/settings",
            "site_name=++&activity_days=12",
        )
        .await;
    assert_eq!(title(&blank.body), "Error: General – Bottleship");
    assert!(blank.body.contains("href=\"#site_name\""));
    assert!(blank.body.contains("href=\"#activity_days\""));
    assert!(blank.body.contains("id=\"activity_days\""));
    assert_eq!(
        site.auth.site_settings().await.unwrap(),
        SiteSettings::default()
    );

    let long = format!("site_name={}&activity_days=7", "a".repeat(61));
    let too_long = site.post(&mut admin, "/admin/settings", &long).await;
    assert!(too_long.body.contains("must be 60 characters or fewer"));
}

// ----- the activity log --------------------------------------------------------

#[tokio::test]
async fn a_name_typed_at_sign_in_that_has_no_account_is_never_kept() {
    let site = Site::new().await;
    let mut someone = Browser::default();
    // People often type their password into the username box.
    site.post(
        &mut someone,
        "/login",
        "username=my-secret-password&password=whatever+else+here",
    )
    .await;
    site.post(
        &mut someone,
        "/login",
        "username=Sam&password=not+the+password",
    )
    .await;

    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let log = site.get(&mut admin, "/admin/activity").await;
    assert!(!log.body.contains("my-secret-password"));
    assert!(
        log.body
            .contains("Tried to sign in with a name that has no account")
    );
    assert!(log.body.contains("Typed a wrong password"));
    assert!(!log.body.contains("not the password"));
}

#[tokio::test]
async fn old_entries_are_deleted_after_the_chosen_number_of_days() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let session = site.sam(&admin).await;
    let day = 24 * 60 * 60;

    // Keep for 7 days, then make a group 8 days later.
    site.post(
        &mut admin,
        "/admin/settings",
        "site_name=Bottleship&activity_days=7",
    )
    .await;
    let before = site.auth.activity(&session, None, 100).await.unwrap();
    assert!(!before.is_empty());
    let from = ADDRESS.parse::<SocketAddr>().unwrap().ip();
    site.auth
        .create_group(&session, "Later", from, now() + 8 * day)
        .await
        .unwrap();

    let after = site.auth.activity(&session, None, 100).await.unwrap();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].event, Some(Event::GroupCreated));
}

// ----- changing your own password ------------------------------------------

#[tokio::test]
async fn changing_your_password_needs_the_old_one_and_signs_out_other_browsers() {
    let site = Site::new().await;
    let mut laptop = site.signed_in("Sam", PASSWORD).await;
    let mut phone = site.signed_in("Sam", PASSWORD).await;
    let new = "a brand new long password";

    let wrong = site
        .post(
            &mut laptop,
            "/account/password",
            &format!(
                "current_password=nope&new_password={0}&new_password_again={0}",
                encoded(new)
            ),
        )
        .await;
    assert!(wrong.body.contains("That password is not right"));

    let changed = site
        .post(
            &mut laptop,
            "/account/password",
            &format!(
                "current_password={}&new_password={1}&new_password_again={1}",
                encoded(PASSWORD),
                encoded(new)
            ),
        )
        .await;
    assert_eq!(changed.location(), "/account?notice=password_changed");

    // This browser stays in; the other is signed out.
    assert_eq!(
        site.get(&mut laptop, "/account").await.status,
        StatusCode::OK
    );
    assert_eq!(
        site.get(&mut phone, "/account").await.status,
        StatusCode::UNAUTHORIZED
    );
    // Only the new password works now.
    let old = site
        .post(
            &mut Browser::default(),
            "/login",
            &format!("username=Sam&password={}", encoded(PASSWORD)),
        )
        .await;
    assert_eq!(old.status, StatusCode::OK);
    site.signed_in("Sam", new).await;

    let mut admin = site.signed_in("Sam", new).await;
    let log = site.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Changed their password"));
}

#[test]
fn table_boxes_keep_screen_reader_words_inside_them() {
    // Screen-reader-only words are positioned out of sight. Without
    // `position: relative` on the box, they escape it and make the whole page
    // scroll sideways on a phone (found by hand at 375px wide, 2026-11-11).
    let css = include_str!("../static/bottleship.css");
    let start = css.find(".table-wrap {").unwrap();
    let rule = &css[start..start + css[start..].find('}').unwrap()];
    assert!(rule.contains("position: relative;"), "{rule}");
    assert!(rule.contains("overflow-x: auto;"), "{rule}");
}

// ----- a new password from the Users page (step 15) ------------------------

/// Makes "Robin" (a User) and returns their account number.
async fn make_robin(site: &Site, admin: &Browser) -> i64 {
    let session = site.sam(admin).await;
    site.auth
        .create_account_in_groups(
            &session,
            "Robin",
            PASSWORD,
            bottleship::auth::Rank::User,
            Vec::new(),
            None,
            now(),
        )
        .await
        .unwrap();
    site.auth
        .accounts(&session)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Robin")
        .unwrap()
        .id
        .get()
}

/// The password on the page that shows it once.
fn shown_password(body: &str) -> String {
    let start = body
        .find("id=\"temporary-password\">")
        .expect("the new password on the page")
        + "id=\"temporary-password\">".len();
    body[start..][..body[start..].find('<').unwrap()].to_string()
}

#[tokio::test]
async fn an_admin_makes_a_new_password_that_is_shown_once() {
    let site = Site::new().await;
    // Sam signed in on the home network without two-factor (D1: allowed).
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let robin = make_robin(&site, &admin).await;
    let mut robins_browser = site.signed_in("Robin", PASSWORD).await;
    site.choose_own_password(&mut robins_browser, PASSWORD)
        .await;

    let users = site.get(&mut admin, "/admin/users").await;
    assert!(
        users
            .body
            .contains(&format!("/admin/users/password?id={robin}"))
    );

    let asked = site
        .get(&mut admin, &format!("/admin/users/password?id={robin}"))
        .await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(asked.body.contains("Robin"));
    assert!(asked.body.contains("signed out everywhere"));

    let shown = site
        .post(&mut admin, "/admin/users/password", &format!("id={robin}"))
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    assert_eq!(shown.headers["cache-control"], "no-store");
    let temporary = shown_password(&shown.body);
    assert_eq!(temporary.chars().count(), 20);

    // Not shown again anywhere.
    let after = site.get(&mut admin, "/admin/users").await;
    assert!(!after.body.contains(&temporary));

    // Robin's browser is signed out; the new password must be changed.
    assert_eq!(
        site.get(&mut robins_browser, "/account").await.status,
        StatusCode::UNAUTHORIZED
    );
    let mut fresh = site.signed_in("Robin", &temporary).await;
    site.choose_own_password(&mut fresh, &temporary).await;

    let log = site.get(&mut admin, "/admin/activity").await;
    assert!(log.body.contains("Gave someone a new password"));
}

#[tokio::test]
async fn your_own_password_is_changed_on_the_account_page() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let sam = site.sam(&admin).await.account_id().get();
    let own = site
        .post(&mut admin, "/admin/users/password", &format!("id={sam}"))
        .await;
    assert_eq!(own.status, StatusCode::SEE_OTHER);
    assert_eq!(own.location(), "/admin/users?notice=yourself");
    let gone = site
        .post(&mut admin, "/admin/users/password", "id=9999")
        .await;
    assert_eq!(gone.location(), "/admin/users?notice=gone");
}

#[tokio::test]
async fn members_cannot_make_new_passwords() {
    let site = Site::new().await;
    let admin = site.signed_in("Sam", PASSWORD).await;
    let robin = make_robin(&site, &admin).await;
    let mut member = site.signed_in("Robin", PASSWORD).await;
    site.choose_own_password(&mut member, PASSWORD).await;
    let sam = site.sam(&admin).await.account_id().get();
    let tried = site
        .post(&mut member, "/admin/users/password", &format!("id={sam}"))
        .await;
    assert_ne!(tried.status, StatusCode::OK);
    assert!(!tried.body.contains("temporary-password"));
    let _ = robin;
}

// ----- invite links (step 15, f47) ------------------------------------------

/// The link on the page that shows it once, without the site part.
fn shown_invite(body: &str) -> String {
    let start = body
        .find("id=\"invite-link\">")
        .expect("the link on the page")
        + "id=\"invite-link\">".len();
    let link = &body[start..][..body[start..].find('<').unwrap()];
    let path = link.find("/join?").expect("a join link");
    link[path..].replace("&amp;", "&")
}

#[tokio::test]
async fn an_admin_invites_someone_who_makes_their_own_account() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let family = site.make_group(&mut admin, "Family").await;

    let users = site.get(&mut admin, "/admin/users").await;
    assert!(users.body.contains("href=\"/admin/invites\""));
    let page = site.get(&mut admin, "/admin/invites").await;
    assert_eq!(page.status, StatusCode::OK);
    // 1 day is chosen to start with, and 7 is the most on offer.
    // A short list (#201), not seven radios.
    assert!(page.body.contains("<option value=\"1\" selected>"));
    assert!(page.body.contains("<option value=\"7\">"));
    assert!(!page.body.contains("<option value=\"8\">"));

    let made = site
        .post(
            &mut admin,
            "/admin/invites",
            &format!("days=3&uses=1&group={family}"),
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let link = shown_invite(&made.body);
    assert!(made.body.contains("http://bottleship.lan:8585/join?code="));

    // Waiting, until it is used.
    let waiting = site.get(&mut admin, "/admin/invites").await;
    assert!(waiting.body.contains("Cancel this link"));
    assert!(!waiting.body.contains(&link));

    // The person opens the link: a form with labelled boxes, no referrer.
    let mut robin = Browser::default();
    let join = site.get(&mut robin, &link).await;
    assert_eq!(join.status, StatusCode::OK, "{}", join.body);
    assert_eq!(join.headers["referrer-policy"], "strict-origin");
    for (id, autocomplete) in [
        ("username", "username"),
        ("password", "new-password"),
        ("password_again", "new-password"),
    ] {
        assert!(
            join.body
                .contains(&format!("<label class=\"label\" for=\"{id}\">")),
            "{id}"
        );
        assert!(
            join.body.contains(&format!("id=\"{id}\" name=\"{id}\"")),
            "{id}"
        );
        assert!(
            join.body
                .contains(&format!("autocomplete=\"{autocomplete}\"")),
            "{id}"
        );
    }

    let code = link.trim_start_matches("/join?code=");
    let joined = site
        .post(
            &mut robin,
            "/join",
            &format!(
                "code={code}&username=Robin&password={0}&password_again={0}",
                encoded("robin's own password")
            ),
        )
        .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER, "{}", joined.body);
    assert_eq!(
        site.get(&mut robin, "/account").await.status,
        StatusCode::OK
    );

    // Used: gone from the list, and the link no longer works.
    let after = site.get(&mut admin, "/admin/invites").await;
    assert!(after.body.contains("No links are waiting to be used."));
    let again = site.get(&mut Browser::default(), &link).await;
    assert!(again.body.contains("This invite link doesn"));

    let session = site.sam(&admin).await;
    let robin_account = site
        .auth
        .accounts(&session)
        .await
        .unwrap()
        .into_iter()
        .find(|account| account.username == "Robin")
        .unwrap();
    assert_eq!(robin_account.rank, bottleship::auth::Rank::User);
    assert_eq!(robin_account.groups.len(), 1);
}

#[tokio::test]
async fn a_cancelled_invite_link_stops_working() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let made = site
        .post(&mut admin, "/admin/invites", "days=1&uses=1")
        .await;
    let link = shown_invite(&made.body);
    let session = site.sam(&admin).await;
    let id = site.auth.waiting_invites(&session, now()).await.unwrap()[0]
        .id
        .get();
    let cancelled = site
        .post(&mut admin, "/admin/invites/cancel", &format!("id={id}"))
        .await;
    assert_eq!(cancelled.location(), "/admin/invites?notice=cancelled");
    let tried = site.get(&mut Browser::default(), &link).await;
    assert!(tried.body.contains("This invite link doesn"));
}

#[tokio::test]
async fn invite_days_outside_1_to_7_are_explained() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let refused = site.post(&mut admin, "/admin/invites", "days=30").await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(refused.body.contains("Choose from 1 to 7 days."));
    assert!(!refused.body.contains("invite-link"));
}

/// The code written on the "invite made" page, without its dashes.
fn shown_invite_code(body: &str) -> String {
    let start = body.find("id=\"invite-code\">").unwrap() + "id=\"invite-code\">".len();
    body[start..][..body[start..].find('<').unwrap()].replace('-', "")
}

#[tokio::test]
async fn an_invite_for_a_club_shows_a_qr_code_and_a_code_to_type() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let page = site.get(&mut admin, "/admin/invites").await;
    // One person is the default; the most is 50; no mail, so no email box.
    assert!(page.body.contains("name=\"uses\" value=\"1\""));
    assert!(!page.body.contains("name=\"email\""));
    assert!(
        page.body
            .contains("No invites have ended in the last 30 days.")
    );

    let made = site
        .post(&mut admin, "/admin/invites", "days=2&uses=3")
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert!(made.body.contains("<svg class=\"qr-code\""));
    assert!(
        made.body
            .contains("aria-label=\"QR code for the invite link.")
    );
    assert!(made.body.contains("3 people"));
    let link = shown_invite(&made.body);
    let code = shown_invite_code(&made.body);
    assert_eq!(code.len(), 16);
    assert!(link.ends_with(&format!("code={code}")));
    // Waiting: used 0 of 3.
    assert!(
        site.get(&mut admin, "/admin/invites")
            .await
            .body
            .contains("0 of 3")
    );

    // Someone types the code (lower case, spaced out) instead of scanning.
    let door = site.get(&mut Browser::default(), "/join").await;
    assert_eq!(door.status, StatusCode::OK);
    assert!(door.body.contains("Type your invite code"));
    assert!(door.body.contains("action=\"/join/code\""));
    assert_eq!(door.headers["referrer-policy"], "strict-origin");
    let spaced = format!(
        "{}+{}+{}+{}",
        &code[..4],
        &code[4..8],
        &code[8..12],
        &code[12..]
    )
    .to_lowercase();
    let mut robin = Browser::default();
    let typed = site
        .post(&mut robin, "/join/code", &format!("code={spaced}"))
        .await;
    assert_eq!(typed.status, StatusCode::OK, "{}", typed.body);
    assert!(typed.body.contains("Create your account"));
    assert!(typed.body.contains("name=\"password_again\""));
    assert_eq!(typed.headers["referrer-policy"], "strict-origin");

    // Not shaped like a code: asked again, with a problem, not "not valid".
    let bad = site
        .post(&mut Browser::default(), "/join/code", "code=hello")
        .await;
    assert!(bad.body.contains("look like an invite code"));
    // Shaped like one but wrong: the box comes back with what was typed and
    // a problem, not a dead end (the try still counts).
    let wrong = site
        .post(
            &mut Browser::default(),
            "/join/code",
            "code=7K3D-Q9XA-M2PB-HT4C",
        )
        .await;
    assert!(wrong.body.contains("ask for a new one"));
    assert!(wrong.body.contains("value=\"7K3D-Q9XA-M2PB-HT4C\""));

    // The form from the typed code makes the account.
    let joined = site
        .post(
            &mut robin,
            "/join",
            &format!(
                "code={code}&username=Robin&password={0}&password_again={0}",
                encoded("robin's own password")
            ),
        )
        .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER, "{}", joined.body);
    // 1 of 3 used, shown on the waiting list.
    assert!(
        site.get(&mut admin, "/admin/invites")
            .await
            .body
            .contains("1 of 3")
    );
}

#[tokio::test]
async fn invite_uses_outside_1_to_50_are_explained_and_the_form_keeps_what_was_typed() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    for uses in ["0", "51", "many", ""] {
        let refused = site
            .post(&mut admin, "/admin/invites", &format!("days=3&uses={uses}"))
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{uses}");
        assert!(
            refused.body.contains("Choose a number from 1 to 50."),
            "{uses}"
        );
        assert!(!refused.body.contains("invite-link"), "{uses}");
        // The days chosen stay chosen.
        assert!(
            refused.body.contains("<option value=\"3\" selected>"),
            "{uses}"
        );
    }
}

#[tokio::test]
async fn the_sign_in_page_links_to_the_invite_code_form() {
    let site = Site::new().await;
    let page = site.get(&mut Browser::default(), "/login").await;
    assert!(page.body.contains("href=\"/join\""));
    assert!(page.body.contains("Have an invite code?"));
}

#[tokio::test]
async fn the_admin_home_says_which_version_is_running() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let home = site.get(&mut admin, "/admin").await;
    assert!(
        home.body.contains(env!("CARGO_PKG_VERSION")),
        "{}",
        home.body
    );
}

/// Every browser's sign-in and password confirmation, an hour older.
async fn an_hour_later(site: &Site) {
    site.db
        .call(|db| {
            db.execute(
                "UPDATE sessions SET created_at = created_at - 3600,
                     confirmed_at = confirmed_at - 3600",
                [],
            )
        })
        .await
        .unwrap();
}

/// Major admin changes ask for the password again, unless this browser
/// signed in or confirmed it in the last 10 minutes (2026-11-16, #14).
/// What the admin filled in rides along, so nothing is lost.
#[tokio::test]
async fn major_admin_changes_ask_for_the_password_again() {
    let site = Site::new().await;
    let mut sam = site.signed_in("Sam", PASSWORD).await;
    // Just signed in: no question.
    let made = site.post(&mut sam, "/admin/invites", "days=2").await;
    assert!(!made.body.contains("Confirm it&#39;s you") && !made.body.contains("Confirm it's you"));

    an_hour_later(&site).await;
    let asked = site.post(&mut sam, "/admin/invites", "days=3").await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(asked.body.contains("Confirm it"), "{}", asked.body);
    assert!(
        asked.body.contains(r#"name="days" value="3""#),
        "{}",
        asked.body
    );
    assert!(asked.body.contains(r#"action="/admin/invites""#));
    let invites_before = site
        .get(&mut sam, "/admin/invites")
        .await
        .body
        .matches("/join?code=")
        .count();

    let wrong = site
        .post(
            &mut sam,
            "/admin/invites",
            "days=3&confirm_it_is_you=wrong+one",
        )
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert!(wrong.body.contains(r#"name="days" value="3""#));
    assert_eq!(
        site.get(&mut sam, "/admin/invites")
            .await
            .body
            .matches("/join?code=")
            .count(),
        invites_before,
        "nothing made with a wrong password"
    );

    let right = site
        .post(
            &mut sam,
            "/admin/invites",
            &format!("days=3&confirm_it_is_you={}", encoded(PASSWORD)),
        )
        .await;
    assert!(!right.body.contains("Confirm it"), "{}", right.body);
    assert!(!right.body.contains(PASSWORD));
    // Confirmed: no question for the next while.
    let again = site.post(&mut sam, "/admin/invites", "days=1").await;
    assert!(!again.body.contains("Confirm it"));
}

/// Only THE Admin acts on a Co-Admin (2026-11-16, #14).
#[tokio::test]
async fn co_admins_cannot_delete_demote_or_reset_each_other() {
    use bottleship::auth::{
        AccountChange, LoginOutcome, NewAccountOutcome, PasswordResetOutcome, Rank,
    };
    let site = Site::new().await;
    let sam = match site
        .auth
        .start_login("Sam", PASSWORD, address(), now())
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let make = |name: &'static str, role: Role| {
        let (auth, sam) = (site.auth.clone(), sam.clone());
        async move {
            match auth
                .create_account(&sam, name, PASSWORD, role, now())
                .await
                .unwrap()
            {
                NewAccountOutcome::Created(id) => id,
                other => panic!("{other:?}"),
            }
        }
    };
    let _kit = make("Kit", Role::Admin).await;
    let lee = make("Lee", Role::Admin).await;
    let pat = make("Pat", Role::Member).await;
    let kit = match site
        .auth
        .start_login("Kit", PASSWORD, address(), now())
        .await
        .unwrap()
    {
        LoginOutcome::LoggedIn(done) => match done.session {
            Session::Admin(admin) => admin,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let from = address();
    assert_eq!(
        site.auth
            .delete_account(&kit, lee, from, now())
            .await
            .unwrap(),
        AccountChange::Outranked
    );
    assert_eq!(
        site.auth
            .set_rank(&kit, lee, Rank::User, from, now())
            .await
            .unwrap(),
        AccountChange::Outranked
    );
    assert!(matches!(
        site.auth
            .reset_password(&kit, lee, from, now())
            .await
            .unwrap(),
        PasswordResetOutcome::Outranked
    ));
    // Groups follow the same rule (2026-11-17 review): not THE Admin's, not
    // another Co-Admin's; a User's, yes.
    for target in [lee, sam.account_id()] {
        assert_eq!(
            site.auth
                .set_account_groups(&kit, target, Vec::new(), from, now())
                .await
                .unwrap(),
            AccountChange::Outranked
        );
    }
    assert_eq!(
        site.auth
            .set_account_groups(&kit, pat, Vec::new(), from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
    // Saving Lee's row unchanged is fine (nothing changes).
    assert_eq!(
        site.auth
            .set_rank(&kit, lee, Rank::CoAdmin, from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
    // A Co-Admin still manages Users, and THE Admin manages Co-Admins.
    assert_eq!(
        site.auth
            .set_rank(&kit, pat, Rank::PowerUser, from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert_eq!(
        site.auth
            .set_rank(&sam, lee, Rank::User, from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert_eq!(
        site.auth
            .delete_account(&sam, lee, from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
}

fn address() -> std::net::IpAddr {
    ADDRESS.parse::<SocketAddr>().unwrap().ip()
}

/// Step 50b: Settings → Security is for admins only, shows each device's
/// name from the network map, and shows a rule name with HTML as text.
#[tokio::test]
async fn the_security_page_is_for_admins_and_shows_what_suricata_flagged_as_text() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let session = site.sam(&admin).await;
    site.auth
        .create_account(&session, "Robin", PASSWORD, Role::Member, now())
        .await
        .unwrap();
    site.auth
        .create_account(&session, "Kit", PASSWORD, Role::Admin, now())
        .await
        .unwrap();
    let mut robin = site.signed_in("Robin", PASSWORD).await;
    site.choose_own_password(&mut robin, PASSWORD).await;
    let mut kit = site.signed_in("Kit", PASSWORD).await;
    site.choose_own_password(&mut kit, PASSWORD).await;
    let mut stranger = Browser::default();

    let at = now();
    site.db
        .call(move |db| {
            let (machine, _) = bottleship::machines::add(db, "Media server", at)?.unwrap();
            db.execute(
                "INSERT INTO network_devices (mac, name, first_seen, last_seen)
                 VALUES ('02:00:00:00:00:01', 'Living room TV', ?1, ?1)",
                [at],
            )?;
            db.execute(
                "INSERT INTO network_seen (mac, source, ips, seen)
                 VALUES ('02:00:00:00:00:01', 'machine:' || ?1, '192.168.1.30', ?2)",
                (&machine, at),
            )?;
            db.execute(
                "INSERT INTO security_alerts (machine_id, kind, event_at, first_at, last_at,
                     signature_id, signature, category, severity, proto, src_ip, src_port,
                     dest_ip, dest_port, in_iface)
                 VALUES (?1, 'alert', ?2, ?2, ?2, 9000001, '<script>alert(1)</script> ET',
                     '<b>cat</b>', 1, 'TCP', '192.168.1.30', 51234, '192.168.1.10', 80, 'eth0')",
                (&machine, at),
            )?;
            db.execute(
                "INSERT INTO suricata_health (machine_id, at, stopped, quiet_seconds, packets,
                     kernel_drops, capture_drops, rules_loaded, rules_age)
                 VALUES (?1, ?2, 0, 0, 1000, 20, 0, 40000, 3600)",
                (&machine, at),
            )
        })
        .await
        .unwrap();

    for path in [
        "/admin/security",
        "/admin/security?view=rule",
        "/admin/security/mute?rule=9000001",
    ] {
        assert_eq!(
            site.get(&mut robin, path).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
        assert_eq!(
            site.get(&mut stranger, path).await.status,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
    }
    for (path, form) in [
        ("/admin/security/floor", "floor=everything"),
        (
            "/admin/security/mute",
            "what=rule&target=9000001&length=good&reason=robin",
        ),
    ] {
        assert_eq!(
            site.post(&mut robin, path, form).await.status,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }

    for view in ["", "?view=rule", "?view=device"] {
        let page = site
            .get(&mut admin, &format!("/admin/security{view}"))
            .await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        assert!(!page.body.contains("<script>alert"), "{}", page.body);
        assert!(!page.body.contains("<b>cat"), "{}", page.body);
        if view != "?view=device" {
            assert!(
                page.body
                    .contains("&lt;script&gt;alert(1)&lt;/script&gt; ET"),
                "{}",
                page.body
            );
        }
        if view != "?view=rule" {
            assert!(page.body.contains("Living room TV"), "{}", page.body);
        }
        assert!(page.body.contains("Running"), "{}", page.body);
        assert!(page.body.contains("2.00 %"), "{}", page.body);
    }
    // Nothing a member sent was saved.
    let page = site.get(&mut admin, "/admin/security").await;
    assert!(page.body.contains("Nothing is muted."), "{}", page.body);

    // A Co-Admin mutes a device: in the activity log with the reason, and
    // the Admin is told.
    let form = site
        .get(&mut kit, "/admin/security/mute?address=192.168.1.30")
        .await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    assert!(form.body.contains("Living room TV"), "{}", form.body);
    let missing = site
        .post(
            &mut kit,
            "/admin/security/mute",
            "what=device&target=02:00:00:00:00:01&length=week&reason=",
        )
        .await;
    assert!(missing.body.contains("Say why"), "{}", missing.body);
    let muted = site
        .post(
            &mut kit,
            "/admin/security/mute",
            "what=device&target=02:00:00:00:00:01&length=week&reason=it+scans+for+printers",
        )
        .await;
    assert_eq!(muted.location(), "/admin/security?notice=muted");
    let page = site.get(&mut admin, "/admin/security").await;
    assert!(page.body.contains("it scans for printers"), "{}", page.body);
    let (logged, told): (String, Vec<String>) = site
        .db
        .read(|db| {
            Ok((
                db.query_row(
                    "SELECT after FROM activity WHERE subject = 'security' ORDER BY rowid DESC LIMIT 1",
                    [],
                    |row| row.get(0),
                )?,
                db.prepare("SELECT subject FROM event_outbox WHERE kind = 'co_admin_action'")?
                    .query_map([], |row| row.get(0))?
                    .collect::<Result<_, _>>()?,
            ))
        })
        .await
        .unwrap();
    assert!(logged.contains("it scans for printers"), "{logged}");
    // The Admin's alert says what kind of change, never what or why (an
    // alert service and a program token are outside Bottleship).
    assert_eq!(
        told,
        ["Kit changed the Security page (muted a device for a week). See the activity log."]
    );

    // An address that looks like 12 hex digits is an address, not a
    // hardware address (review of 50b).
    let form = site
        .get(&mut admin, "/admin/security/mute?address=185.220.101.123")
        .await;
    assert!(form.body.contains("185.220.101.123"), "{}", form.body);
    assert!(!form.body.contains("18:52:20:10:11:23"), "{}", form.body);
    let muted = site
        .post(
            &mut admin,
            "/admin/security/mute",
            "what=address&target=185.220.101.123&length=day&reason=a+scanner",
        )
        .await;
    assert_eq!(muted.location(), "/admin/security?notice=muted");
    // Asked as an address, a hardware address is refused.
    let refused = site
        .post(
            &mut admin,
            "/admin/security/mute",
            "what=address&target=02:00:00:00:00:09&length=day&reason=x",
        )
        .await;
    assert_eq!(refused.location(), "/admin/security");
    // An unknown length is refused, not taken as a day.
    let refused = site
        .post(
            &mut admin,
            "/admin/security/mute",
            "what=address&target=203.0.113.7&length=year&reason=x",
        )
        .await;
    assert!(
        refused.body.contains("Choose for how long."),
        "{}",
        refused.body
    );
    let mutes = site
        .db
        .read(|db| bottleship::security::mutes(db, bottleship::web::now()))
        .await
        .unwrap();
    assert_eq!(mutes.len(), 2);
    let scanner = mutes
        .iter()
        .find(|mute| mute.target == "185.220.101.123")
        .unwrap();
    assert_eq!(scanner.what, bottleship::security::MuteWhat::Address);

    // Unmuting: a member can't; the admin can; a number not muted says nothing.
    let id = format!("id={}", scanner.id);
    assert_eq!(
        site.post(&mut robin, "/admin/security/unmute", &id)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let done = site.post(&mut admin, "/admin/security/unmute", &id).await;
    assert_eq!(done.location(), "/admin/security?notice=unmuted");
    let again = site.post(&mut admin, "/admin/security/unmute", &id).await;
    assert_eq!(again.location(), "/admin/security");
    let left = site
        .db
        .read(|db| bottleship::security::mutes(db, bottleship::web::now()))
        .await
        .unwrap();
    assert_eq!(left.len(), 1);

    // The floor.
    let saved = site
        .post(&mut admin, "/admin/security/floor", "floor=medium")
        .await;
    assert_eq!(saved.location(), "/admin/security?notice=floor");
    let floor = site.db.read(bottleship::security::floor).await.unwrap();
    assert_eq!(floor, bottleship::security::Floor::Medium);
}

/// 2026-11-20: the Accounts section's first entry is Users, with tabs
/// for Users, Groups and Page access. The Users tab says where to import
/// people from Jellyfin or Plex.
#[tokio::test]
async fn users_has_tabs_for_users_groups_and_page_access() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    site.make_group(&mut admin, "Family").await;
    for (here, title_words) in [
        ("/admin/users", "Users – Bottleship"),
        ("/admin/users/groups", "Groups – Bottleship"),
        ("/admin/users/access", "Page access – Bottleship"),
    ] {
        let shown = site.get(&mut admin, here).await;
        assert_eq!(shown.status, StatusCode::OK, "{here}");
        assert_eq!(title(&shown.body), title_words);
        assert!(
            shown
                .body
                .contains(&format!("href=\"{here}\" aria-current=\"page\">")),
            "{here}"
        );
        assert!(shown.body.contains(">Accounts</p>"), "the menu's section");
    }
    let users = site.get(&mut admin, "/admin/users").await;
    assert!(!users.body.contains("action=\"/admin/users/groups\""));
    assert!(users.body.contains("Import users from Jellyfin or Plex in"));
    assert!(
        users
            .body
            .contains("href=\"/admin/logins\">Sign-in options")
    );
    let groups = site
        .get(&mut admin, "/admin/users/groups?notice=created")
        .await;
    assert!(groups.body.contains("Family"));
    assert!(groups.body.contains("action=\"/admin/users/groups\""));
    let old = site.get(&mut admin, "/admin/groups").await;
    assert_eq!(old.status, StatusCode::NOT_FOUND);
}

/// 2026-11-20: the whole admin area is for Admin and Co-Admin only.
/// Walking every link in the admin menu as a Super User, a Power User and a
/// User: each is refused, and the admin menu is never shown to them.
#[tokio::test]
async fn every_admin_menu_link_is_refused_below_co_admin() {
    use bottleship::auth::Rank;
    let site = Site::new().await;
    let admin = site.signed_in("Sam", PASSWORD).await;
    let session = site.sam(&admin).await;
    for (name, rank) in [
        ("Kim", Rank::SuperUser),
        ("Robin", Rank::PowerUser),
        ("Lee", Rank::User),
    ] {
        site.auth
            .create_account_in_groups(&session, name, PASSWORD, rank, Vec::new(), None, now())
            .await
            .unwrap();
        let mut person = site.signed_in(name, PASSWORD).await;
        site.choose_own_password(&mut person, PASSWORD).await;
        let mut paths = vec![bottleship::web::pages::common::ADMIN_HOME];
        for (_, links) in bottleship::web::pages::common::ADMIN_NAV {
            paths.extend(links.iter().map(|(path, _, _)| *path));
        }
        paths.extend(
            bottleship::web::pages::common::SITE_NAV
                .iter()
                .map(|(path, _, _)| *path),
        );
        paths.extend(["/admin/sites/new", "/admin/site/remove"]);
        paths.extend([
            "/admin/users/groups",
            "/admin/users/access",
            "/admin/pages/subdomains",
            "/admin/pages/subdomains/new?kind=app",
            "/admin/pages/menu",
        ]);
        for path in paths {
            let shown = site.get(&mut person, path).await;
            assert_eq!(shown.status, StatusCode::FORBIDDEN, "{name}: {path}");
            assert!(
                !shown.body.contains("settings-menu"),
                "{name}: {path}: the admin menu"
            );
        }
        let home = site.get(&mut person, "/").await;
        assert!(!home.body.contains("settings-menu"), "{name}");
        assert!(!home.body.contains("href=\"/admin\""), "{name}");
    }
}

/// 2026-11-20: Users, Page access lists everything someone can open, by
/// kind and then name, and changing it there changes the very setting the
/// thing itself has (no copy is kept).
#[tokio::test]
async fn page_access_changes_the_same_setting_the_page_has() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let made = site
        .post(
            &mut admin,
            "/admin/pages",
            "template=blank&title=Zebra+rules",
        )
        .await;
    assert_eq!(made.status, StatusCode::SEE_OTHER, "{}", made.body);
    site.post(
        &mut admin,
        "/admin/pages",
        "template=blank&title=Apple+help",
    )
    .await;
    site.post(&mut admin, "/admin/dashboards", "add=1&name=Media")
        .await;
    let (zebra, media): (i64, i64) = site
        .db
        .read(|db| {
            Ok((
                db.query_row(
                    "SELECT id FROM pages WHERE title = 'Zebra rules'",
                    [],
                    |row| row.get(0),
                )?,
                db.query_row(
                    "SELECT id FROM dashboards WHERE name = 'Media'",
                    [],
                    |row| row.get(0),
                )?,
            ))
        })
        .await
        .unwrap();

    let table = site.get(&mut admin, "/admin/users/access").await;
    assert_eq!(table.status, StatusCode::OK);
    let main = &table.body[table.body.find("<main").unwrap()..];
    let apple = main.find(">Apple help</a>").expect("Apple");
    let zebra_at = main.find(">Zebra rules</a>").expect("Zebra");
    let media_at = main.find(">Media</a>").expect("Media");
    assert!(
        apple < zebra_at && zebra_at < media_at,
        "by kind, then name"
    );

    let saved = site
        .post(
            &mut admin,
            "/admin/users/access",
            &format!("kind=page&id={zebra}&access=signed_in"),
        )
        .await;
    assert_eq!(
        saved.location(),
        format!("/admin/users/access?notice=saved#page-{zebra}")
    );
    let stored: String = site
        .db
        .read(move |db| {
            db.query_row(
                "SELECT visibility FROM pages WHERE id = ?1",
                [zebra],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(stored, "signed_in");

    // A dashboard opened to everyone is asked about first, as on its page.
    let asked = site
        .post(
            &mut admin,
            "/admin/users/access",
            &format!("kind=dashboard&id={media}&access=everyone"),
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(asked.body.contains("name=\"open_ok\" value=\"1\""));
    let visibility = |id: i64| {
        site.db.read(move |db| {
            db.query_row(
                "SELECT visibility FROM dashboards WHERE id = ?1",
                [id],
                |row| row.get::<_, String>(0),
            )
        })
    };
    assert_eq!(visibility(media).await.unwrap(), "admins");
    let yes = site
        .post(
            &mut admin,
            "/admin/users/access",
            &format!("kind=dashboard&id={media}&access=everyone&open_ok=1"),
        )
        .await;
    assert_eq!(yes.status, StatusCode::SEE_OTHER);
    assert_eq!(visibility(media).await.unwrap(), "everyone");

    // Changing an app needs two-factor, as on its own page; a tampered kind
    // changes nothing.
    let odd = site
        .post(
            &mut admin,
            "/admin/users/access",
            "kind=%3Cx%3E&id=1&access=everyone",
        )
        .await;
    assert_eq!(odd.location(), "/admin/users/access");
}

/// 2026-11-20: Sign-in options holds other sign-in services, Jellyfin and
/// Plex, each a section with its forms; Jellyfin and Plex have no page of
/// their own any more.
#[tokio::test]
async fn sign_in_options_has_services_jellyfin_and_plex() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let shown = site.get(&mut admin, "/admin/logins").await;
    assert_eq!(shown.status, StatusCode::OK);
    assert_eq!(title(&shown.body), "Sign-in options – Bottleship");
    let main = &shown.body[shown.body.find("<main").unwrap()..];
    let services = main.find("id=\"services\"").expect("services");
    let jellyfin = main.find("id=\"jellyfin\"").expect("Jellyfin");
    let plex = main.find("id=\"plex\"").expect("Plex");
    assert!(services < jellyfin && jellyfin < plex);
    assert!(main.contains("action=\"/admin/jellyfin\""));
    assert!(main.contains("action=\"/admin/plex/connect\""));
    for old in ["/admin/jellyfin", "/admin/plex"] {
        // Only their forms are left at these addresses.
        assert_ne!(site.get(&mut admin, old).await.status, StatusCode::OK);
    }
}

/// #178: only THE Admin makes someone a Co-Admin, whether by "Add a user" or
/// by a rank change; a Co-Admin still makes and promotes everyone below.
#[tokio::test]
async fn only_the_admin_makes_a_co_admin() {
    use bottleship::auth::{AccountChange, LoginOutcome, NewAccountOutcome, Rank};
    let site = Site::new().await;
    let sign_in = |name: &'static str| {
        let auth = site.auth.clone();
        async move {
            match auth
                .start_login(name, PASSWORD, address(), now())
                .await
                .unwrap()
            {
                LoginOutcome::LoggedIn(done) => match done.session {
                    Session::Admin(admin) => admin,
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            }
        }
    };
    let sam = sign_in("Sam").await;
    let made = |who: AdminSession, name: &'static str, rank: Rank| {
        let auth = site.auth.clone();
        async move {
            auth.create_account_in_groups(&who, name, PASSWORD, rank, Vec::new(), None, now())
                .await
                .unwrap()
        }
    };
    assert!(matches!(
        made(sam.clone(), "Kit", Rank::CoAdmin).await,
        NewAccountOutcome::Created(_)
    ));
    let pat = match made(sam.clone(), "Pat", Rank::User).await {
        NewAccountOutcome::Created(id) => id,
        other => panic!("{other:?}"),
    };
    let kit = sign_in("Kit").await;

    assert_eq!(
        made(kit.clone(), "Max", Rank::CoAdmin).await,
        NewAccountOutcome::CoAdminByAdminOnly
    );
    assert!(matches!(
        made(kit.clone(), "Max", Rank::SuperUser).await,
        NewAccountOutcome::Created(_)
    ));
    let from = address();
    assert_eq!(
        site.auth
            .set_rank(&kit, pat, Rank::CoAdmin, from, now())
            .await
            .unwrap(),
        AccountChange::Outranked
    );
    assert_eq!(
        site.auth
            .set_rank(&kit, pat, Rank::PowerUser, from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
    assert_eq!(
        site.auth
            .set_rank(&sam, pat, Rank::CoAdmin, from, now())
            .await
            .unwrap(),
        AccountChange::Done
    );
}

/// #326: Dashboards opens a board, not a list: the first one at first, then
/// the one chosen with "Make this my home"; `?all=1` still lists them all,
/// and the board page offers the others.
#[tokio::test]
async fn dashboards_opens_your_own_board_not_a_list() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    for name in ["Media", "Family"] {
        site.post(
            &mut admin,
            "/admin/dashboards",
            &format!("add=1&name={name}"),
        )
        .await;
    }
    let (media, family): (i64, i64) = site
        .db
        .read(|db| {
            Ok((
                db.query_row(
                    "SELECT id FROM dashboards WHERE name = 'Media'",
                    [],
                    |row| row.get(0),
                )?,
                db.query_row(
                    "SELECT id FROM dashboards WHERE name = 'Family'",
                    [],
                    |row| row.get(0),
                )?,
            ))
        })
        .await
        .unwrap();

    // No choice yet: a board (the first in the menu), not the list.
    let opened = site.get(&mut admin, "/dashboards").await;
    assert_eq!(opened.status, StatusCode::SEE_OTHER, "{}", opened.body);
    assert!(
        opened.location().starts_with("/dashboard?id="),
        "{}",
        opened.location()
    );

    // Chosen with "Make this my home": that board.
    let chose = site
        .post(&mut admin, "/dashboard/home", &format!("id={family}"))
        .await;
    assert_eq!(chose.status, StatusCode::SEE_OTHER, "{}", chose.body);
    let opened = site.get(&mut admin, "/dashboards").await;
    assert_eq!(opened.location(), format!("/dashboard?id={family}"));

    // The list is still there, and the board page offers the other board.
    let all = site.get(&mut admin, "/dashboards?all=1").await;
    assert_eq!(all.status, StatusCode::OK);
    assert!(
        all.body.contains(">Media<") && all.body.contains(">Family<"),
        "{}",
        all.body
    );
    let board = site
        .get(&mut admin, &format!("/dashboard?id={family}"))
        .await;
    assert!(board.body.contains("Other boards"), "{}", board.body);
    // Ctrl/Cmd+E (static/dashboard.js) follows the edit link in the board's
    // tools: the page must still draw it there.
    let tools = board
        .body
        .split("class=\"board-tools\"")
        .nth(1)
        .unwrap_or_default();
    assert!(
        tools
            .split("</div>")
            .next()
            .unwrap_or_default()
            .contains("edit=1"),
        "{}",
        board.body
    );
    assert!(include_str!("../static/dashboard.js").contains(".board-tools a[href*=\"edit=1\"]"));
    assert!(
        board
            .body
            .contains(&format!("href=\"/dashboard?id={media}\"")),
        "{}",
        board.body
    );
    assert!(board.body.contains("href=\"/dashboards?all=1\""));
}

/// A refused change to one sign-in service's rules opens that service's
/// form with what was typed; the Add form stays folded (review 2026-11-29).
#[tokio::test]
async fn a_refused_rules_change_opens_that_services_form() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    site.db
        .call(|db| {
            db.execute(
                "INSERT INTO login_providers (issuer, client_id, sealed_secret, label, added_at)
                 VALUES ('https://id.example.com', 'bottleship', x'00', 'Pocket ID', 0)",
                [],
            )?;
            db.execute("UPDATE sessions SET passed_second_step = 1", [])
        })
        .await
        .unwrap();
    let page = site.get(&mut admin, "/admin/logins").await;
    assert!(
        page.body.contains("Only people who already added it"),
        "{}",
        page.body
    );
    let refused = site
        .post(
            &mut admin,
            "/admin/logins/rules",
            "provider=1&label=Pocket+ID&new_people=1&email_domains=not+a+domain",
        )
        .await;
    let main = &refused.body[refused.body.find("<main").unwrap()..];
    // Its fold is open and holds what was typed.
    let fold = main
        .find("<details class=\"change-fold\" open>")
        .expect("open fold");
    assert!(main[fold..].contains("value=\"not a domain\""), "{main}");
    // The Add form is still folded.
    assert!(!main.contains("<details class=\"add-form\" open"), "{main}");
}

// ----- the admin hardening list (#498) ---------------------------------------

async fn add_fake_passkey(site: &Site, number: u32) {
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO passkeys
                     (account_id, name, credential_id, credential, domain, user_handle, added_at)
                 VALUES (1, ?1, ?2, '{}', 'example.test', '123e4567-e89b-12d3-a456-426614174000', 1)",
                (format!("key {number}"), format!("credential-{number}")),
            )
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_admin_with_one_way_through_the_second_step_is_told_to_add_another() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let says = |page: &Answer| page.body.contains("only one way through the second step");

    // No second step at all: the other notice, not this one.
    assert!(!says(&site.get(&mut admin, "/admin").await));

    // One passkey and no codes: told, on both pages.
    add_fake_passkey(&site, 1).await;
    assert!(says(&site.get(&mut admin, "/admin").await));
    assert!(says(&site.get(&mut admin, "/account").await));

    // Two: nothing to say.
    add_fake_passkey(&site, 2).await;
    assert!(!says(&site.get(&mut admin, "/admin").await));
    assert!(!says(&site.get(&mut admin, "/account").await));
}

#[tokio::test]
async fn the_activity_page_can_show_only_failed_second_steps() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let sam = site.sam(&admin).await;
    // A wrong code, and a passkey refused, written the way sign-in writes them.
    site.db
        .call(|db| {
            db.execute_batch(
                "INSERT INTO activity (at, event, actor_id, actor_name)
                 VALUES (10, 'wrong_code', 1, 'Sam'), (11, 'passkey_refused', 1, 'Sam'),
                        (12, 'code_limit_reached', 1, 'Sam');",
            )
        })
        .await
        .unwrap();
    let all = site.get(&mut admin, "/admin/activity").await;
    assert!(all.body.contains("Signed in"), "{}", all.body);
    assert!(all.body.contains("show=second_step"));

    let only = site
        .get(&mut admin, "/admin/activity?show=second_step")
        .await;
    assert!(only.body.contains("Typed a wrong two-factor code"));
    assert!(only.body.contains("Too many wrong codes"));
    assert!(!only.body.contains(">Signed in<"), "{}", only.body);
    let filtered = site
        .auth
        .activity_failed_second_step(&sam, None, 50)
        .await
        .unwrap();
    assert_eq!(filtered.len(), 3);
}
