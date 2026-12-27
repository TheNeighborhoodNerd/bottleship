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
            traefik: bottleship::traefik::Traefik::for_tests(db.clone(), &auth),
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
            themes: None,
            pictures: Default::default(),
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

/// For an address: every byte but letters and digits as %XX.
fn in_address(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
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
    // The Co-Admin warning is marked important, not a hint (below the list
    // since #504).
    assert!(
        page.body
            .contains("<strong>Important:</strong> A Co-Admin can"),
        "{}",
        page.body
    );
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
    // Every setting is out in the open (no Change links), and nothing was saved.
    assert!(!refused.body.contains("change-fold"), "{}", refused.body);
    let form = site.get(&mut admin, "/admin/settings").await;
    assert!(!form.body.contains("change-fold"), "{}", form.body);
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
            bottleship::auth::SpacesAllowed::No,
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
            bottleship::auth::SpacesAllowed::No,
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

#[tokio::test]
async fn a_form_for_a_deleted_person_does_not_act_on_the_next_one_with_that_number() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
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

    // A form carries the person's name next to their number. When the name
    // is not the one that number has now (the person was deleted and the
    // number given to someone else), it is refused and nothing happens.
    let refused = site
        .post(
            &mut admin,
            "/admin/users/delete",
            &format!("id={}&who=somebody-else", robin.id.get()),
        )
        .await;
    assert_eq!(refused.location(), "/admin/users?notice=changed");
    assert!(
        site.auth
            .accounts(&session)
            .await
            .unwrap()
            .iter()
            .any(|a| a.username == "Robin")
    );

    // The same name and number made at another time is another person: an account deleted and
    // made again under the same name has a later stamp, so the old form is refused.
    let remade = site
        .post(
            &mut admin,
            "/admin/users/delete",
            &format!(
                "id={}&who=robin&since={}",
                robin.id.get(),
                robin.created_at - 1000
            ),
        )
        .await;
    assert_eq!(remade.location(), "/admin/users?notice=changed");
    assert!(
        site.auth
            .accounts(&session)
            .await
            .unwrap()
            .iter()
            .any(|a| a.username == "Robin")
    );

    // A form made before the stamp existed (a name and no stamp) is still accepted, and so is one
    // with the stamp it was made with.
    let with_stamp = site
        .post(
            &mut admin,
            "/admin/users/delete",
            &format!("id={}&who=ROBIN&since={}", robin.id.get(), robin.created_at),
        )
        .await;
    assert_ne!(with_stamp.location(), "/admin/users?notice=changed");
}

#[tokio::test]
async fn a_form_made_before_the_stamp_still_works() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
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
    // With the right name (in any case) and no stamp it goes through.
    let deleted = site
        .post(
            &mut admin,
            "/admin/users/delete",
            &format!("id={}&who=ROBIN", robin.id.get()),
        )
        .await;
    assert_ne!(deleted.location(), "/admin/users?notice=changed");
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
            bottleship::auth::SpacesAllowed::No,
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
    // A month and "no end" are not on offer any more.
    for days in ["30", "never", "0", "8"] {
        let refused = site
            .post(&mut admin, "/admin/invites", &format!("days={days}"))
            .await;
        assert_eq!(refused.status, StatusCode::OK, "{days}");
        assert!(refused.body.contains("Choose from 1 to 7 days."), "{days}");
        assert!(!refused.body.contains("invite-link"), "{days}");
    }
}

/// The code written on the "invite made" page, without its dashes.
fn shown_invite_code(body: &str) -> String {
    let start = body.find("id=\"invite-code\">").unwrap() + "id=\"invite-code\">".len();
    body[start..][..body[start..].find('<').unwrap()].replace('-', "")
}

#[tokio::test]
async fn the_invite_list_searches_switches_between_waiting_and_ended_and_sorts() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    for _ in 0..2 {
        let made = site.post(&mut admin, "/admin/invites", "days=3").await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    }
    // The newer one is an older kind of invite, for two people.
    site.db
        .call(|db| {
            db.execute(
                "UPDATE invites SET max_uses = 2 WHERE id = (SELECT MAX(id) FROM invites)",
                [],
            )
        })
        .await
        .unwrap();
    // Opens on the waiting ones, with the switch to the ended ones.
    let page = site.get(&mut admin, "/admin/invites").await;
    assert!(page.body.contains("0 of 1") && page.body.contains("0 of 2"));
    assert!(page.body.contains("href=\"/admin/invites?part=ended\""));
    // The search keeps invites by who made them; a stranger's name keeps none.
    let found = site.get(&mut admin, "/admin/invites?q=SAM").await;
    assert!(found.body.contains("0 of 1") && found.body.contains("0 of 2"));
    let none = site.get(&mut admin, "/admin/invites?q=zzz").await;
    assert!(none.body.contains("No waiting invite matches that."));
    assert!(!none.body.contains("0 of 1"));
    // Sorted by how many may use it, up then down.
    let up = site
        .get(&mut admin, "/admin/invites?sort=used&dir=up")
        .await;
    let down = site
        .get(&mut admin, "/admin/invites?sort=used&dir=down")
        .await;
    let place = |page: &str, text: &str| page.find(text).unwrap_or(usize::MAX);
    assert!(place(&up.body, "0 of 1") < place(&up.body, "0 of 2"));
    assert!(place(&down.body, "0 of 2") < place(&down.body, "0 of 1"));
    // Anything but "ended" is the waiting list; the ended one is empty here.
    let other = site.get(&mut admin, "/admin/invites?part=nonsense").await;
    assert!(other.body.contains("0 of 1"));
    let ended = site.get(&mut admin, "/admin/invites?part=ended").await;
    assert!(!ended.body.contains("0 of 1"));
}

#[tokio::test]
async fn an_invite_shows_a_qr_code_and_a_code_to_type() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let page = site.get(&mut admin, "/admin/invites").await;
    // A link is for one person with a code Bottleship makes, and lasts 1 to 7
    // days (1 chosen to start with); anything longer says it is easier to
    // misuse. No mail, so no email box.
    for gone in [
        "name=\"uses\"",
        "name=\"code\"",
        "name=\"unlimited\"",
        "value=\"never\"",
        "name=\"email\"",
    ] {
        assert!(!page.body.contains(gone), "{gone}");
    }
    // The link's own list (not the one for how long the account lasts) stops at 7.
    let from = page.body.find("name=\"days\"").unwrap();
    let days_list = &page.body[from..from + page.body[from..].find("</select>").unwrap()];
    assert!(!days_list.contains("<option value=\"30\""), "{days_list}");
    assert!(days_list.contains("<option value=\"7\""), "{days_list}");
    assert!(page.body.contains("<option value=\"1\" selected>"));
    assert!(page.body.contains("id=\"days-warning\""));
    assert!(page.body.contains("easier to misuse. One day is safest."));
    // The list opens on the waiting ones; the ended ones are one switch away.
    let ended = site.get(&mut admin, "/admin/invites?part=ended").await;
    assert!(
        ended
            .body
            .contains("No invites have ended in the last 30 days.")
    );

    // A number of people or an own code sent anyway changes nothing.
    let made = site
        .post(
            &mut admin,
            "/admin/invites",
            "days=2&uses=3&unlimited=1&code=FAMILY30",
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert!(made.body.contains("<svg class=\"qr-code\""));
    assert!(
        made.body
            .contains("aria-label=\"QR code for the invite link.")
    );
    assert!(!made.body.contains("3 people"));
    assert!(!made.body.contains("FAMILY30"));
    let link = shown_invite(&made.body);
    let code = shown_invite_code(&made.body);
    assert_eq!(code.len(), 16);
    assert!(link.ends_with(&format!("code={code}")));
    // Waiting: used 0 of 1.
    assert!(
        site.get(&mut admin, "/admin/invites")
            .await
            .body
            .contains("0 of 1")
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
    // The one place was taken: it leaves the waiting list for the ended one.
    assert!(
        site.get(&mut admin, "/admin/invites")
            .await
            .body
            .contains("No links are waiting to be used.")
    );
    let ended = site.get(&mut admin, "/admin/invites?part=ended").await;
    assert!(ended.body.contains("Every use was taken"));
    assert!(ended.body.contains("1 of 1"));
}

#[tokio::test]
async fn an_apps_invite_choices_can_be_kept_as_the_defaults_for_new_invites() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let id: i64 = site
        .db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('Jellyfin', 'jellyfin', 'http://192.0.2.5:8096', 0)",
                [],
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .unwrap();
    // The form offers to keep the choices; a new form starts with the app's own.
    let page = site.get(&mut admin, "/admin/invites").await;
    assert!(
        page.body.contains(&format!("name=\"defaults_{id}\"")),
        "{}",
        page.body
    );
    let tag = |body: &str, name: &str| -> String {
        let at = body.find(&format!("name=\"{name}\"")).unwrap();
        let start = body[..at].rfind('<').unwrap();
        body[start..start + body[start..].find('>').unwrap()].to_string()
    };
    assert!(tag(&page.body, &format!("opt_{id}_downloads")).contains("checked"));
    // Downloads off and 2 devices, kept for new invites.
    let made = site
        .post(
            &mut admin,
            "/admin/invites",
            &format!("days=1&app={id}&opt_{id}_sessions=2&defaults_{id}=1"),
        )
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let page = site.get(&mut admin, "/admin/invites").await;
    assert!(!tag(&page.body, &format!("opt_{id}_downloads")).contains("checked"));
    assert!(tag(&page.body, &format!("opt_{id}_sessions")).contains("value=\"2\""));
    // Without the box ticked, the next invite changes nothing; ticking it
    // with the app's own choices puts them back.
    site.post(
        &mut admin,
        "/admin/invites",
        &format!("days=1&app={id}&opt_{id}_downloads=1&opt_{id}_sessions=5"),
    )
    .await;
    let page = site.get(&mut admin, "/admin/invites").await;
    assert!(tag(&page.body, &format!("opt_{id}_sessions")).contains("value=\"2\""));
    site.post(
        &mut admin,
        "/admin/invites",
        &format!("days=1&app={id}&opt_{id}_downloads=1&opt_{id}_live_tv=1&opt_{id}_sessions=0&defaults_{id}=1"),
    )
    .await;
    let page = site.get(&mut admin, "/admin/invites").await;
    assert!(tag(&page.body, &format!("opt_{id}_downloads")).contains("checked"));
    assert!(tag(&page.body, &format!("opt_{id}_sessions")).contains("value=\"0\""));
}

#[tokio::test]
async fn a_refused_invite_form_keeps_the_days_chosen() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    // Access is the only other thing that can be wrong now.
    let refused = site
        .post(
            &mut admin,
            "/admin/invites",
            "days=3&access=custom&access_custom=0",
        )
        .await;
    assert_eq!(refused.status, StatusCode::OK);
    assert!(!refused.body.contains("invite-link"));
    assert!(refused.body.contains("<option value=\"3\" selected>"));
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

/// An admin at work isn't asked every 10 minutes, and another browser gets
/// nothing from it (#636).
#[tokio::test]
async fn admin_work_puts_off_the_password_in_that_browser_only() {
    let site = Site::new().await;
    let mut sam = site.signed_in("Sam", PASSWORD).await;
    let mut other = site.signed_in("Sam", PASSWORD).await;
    let older = |site: &Site, seconds: i64| {
        let db = site.db.clone();
        async move {
            db.call(move |db| {
                db.execute(
                    "UPDATE sessions SET created_at = created_at - ?1,
                         admin_acted_at = admin_acted_at - ?1",
                    [seconds],
                )
            })
            .await
            .unwrap();
        }
    };
    older(&site, 9 * 60).await;
    // Any admin form counts, also one that never asks.
    site.post(&mut sam, "/admin/security/unmute", "id=1").await;
    older(&site, 5 * 60).await;
    let made = site.post(&mut sam, "/admin/invites", "days=2").await;
    assert!(!made.body.contains("confirm_it_is_you"), "{}", made.body);
    let asked = site.post(&mut other, "/admin/invites", "days=2").await;
    assert!(asked.body.contains("confirm_it_is_you"), "{}", asked.body);
    // An hour after the password, work or not.
    older(&site, 9 * 60).await;
    site.post(&mut sam, "/admin/security/unmute", "id=1").await;
    site.db
        .call(|db| db.execute("UPDATE sessions SET created_at = created_at - 3600", []))
        .await
        .unwrap();
    let asked = site.post(&mut sam, "/admin/invites", "days=2").await;
    assert!(asked.body.contains("confirm_it_is_you"), "{}", asked.body);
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

    // Signed in with only a password, an admin reads the page but can't mute
    // anything or change the lowest level (#638).
    let page = site.get(&mut admin, "/admin/security").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("can mute alerts"), "{}", page.body);
    assert!(page.body.contains("<fieldset class=\"gated\" disabled"));
    for (path, form) in [
        ("/admin/security/floor", "floor=low"),
        (
            "/admin/security/mute",
            "what=rule&target=9000001&length=good&reason=x",
        ),
    ] {
        let refused = site.post(&mut admin, path, form).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{path}");
    }
    let floor = site.db.read(bottleship::security::floor).await.unwrap();
    assert_eq!(floor, bottleship::security::Floor::High);
    site.db
        .call(|db| db.execute("UPDATE sessions SET passed_second_step = 1", []))
        .await
        .unwrap();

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
    assert!(users.body.contains("href=\"/admin/logins\">Import</a>"));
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
            .create_account_in_groups(
                &session,
                name,
                PASSWORD,
                rank,
                Vec::new(),
                None,
                bottleship::auth::SpacesAllowed::No,
                now(),
            )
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

/// One table with one Save (settings review, 2026-12-14): only the rows that
/// were changed are saved, and opening a dashboard to everyone still asks first.
#[tokio::test]
async fn page_access_saves_every_changed_row_at_once() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    for title in ["Apple", "Pear", "Plum"] {
        site.post(
            &mut admin,
            "/admin/pages",
            &format!("template=blank&title={title}"),
        )
        .await;
    }
    let rules = || {
        site.db.read(|db| {
            db.prepare(
                "SELECT id, visibility FROM pages WHERE title IN ('Apple', 'Pear', 'Plum') ORDER BY title",
            )?
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()
        })
    };
    let before = rules().await.unwrap();
    let (apple, pear, plum) = (before[0].0, before[1].0, before[2].0);
    let was = &before[0].1;
    let table = site.get(&mut admin, "/admin/users/access").await;
    for id in [apple, pear, plum] {
        assert!(
            table
                .body
                .contains(&format!("name=\"was-page-{id}\" value=\"{was}\"")),
            "{}",
            table.body
        );
    }
    // Two changed, one left as it was.
    let saved = site
        .post(
            &mut admin,
            "/admin/users/access",
            &format!(
                "was-page-{apple}={was}&access-page-{apple}=signed_in&was-page-{pear}={was}&access-page-{pear}=signed_in&was-page-{plum}={was}&access-page-{plum}={was}&end=1"
            ),
        )
        .await;
    assert_eq!(saved.location(), "/admin/users/access?notice=saved");
    let after: Vec<String> = rules()
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.1)
        .collect();
    assert_eq!(after, ["signed_in", "signed_in", was.as_str()]);
    // Opening a dashboard to everyone asks first, and nothing is saved until
    // the answer, whatever else changed.
    site.post(&mut admin, "/admin/dashboards", "add=1&name=Media")
        .await;
    let dashboard = || {
        site.db.read(|db| {
            db.query_row(
                "SELECT id, visibility FROM dashboards WHERE name = 'Media'",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
        })
    };
    let (media, media_was) = dashboard().await.unwrap();
    assert_ne!(media_was, "everyone");
    let form = format!(
        "was-dashboard-{media}={media_was}&access-dashboard-{media}=everyone&was-page-{pear}=signed_in&access-page-{pear}=admins&end=1"
    );
    let asked = site.post(&mut admin, "/admin/users/access", &form).await;
    assert_eq!(asked.status, StatusCode::OK);
    assert!(
        asked.body.contains("name=\"open_ok\" value=\"1\""),
        "{}",
        asked.body
    );
    assert_eq!(dashboard().await.unwrap().1, media_was);
    assert_eq!(rules().await.unwrap()[1].1, "signed_in");
    site.post(
        &mut admin,
        "/admin/users/access",
        &format!("{form}&open_ok=1"),
    )
    .await;
    assert_eq!(dashboard().await.unwrap().1, "everyone");
    let after: Vec<String> = rules()
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.1)
        .collect();
    assert_eq!(after, ["signed_in", "admins", was.as_str()]);
}

/// A long table is saved to its last row, and one that didn't arrive whole
/// changes nothing and says so.
#[tokio::test]
async fn page_access_saves_a_long_table_or_says_it_did_not() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    site.post(&mut admin, "/admin/dashboards", "add=1&name=Last")
        .await;
    let last = || {
        site.db.read(|db| {
            db.query_row(
                "SELECT id, visibility FROM dashboards WHERE name = 'Last'",
                [],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
        })
    };
    let (id, was) = last().await.unwrap();
    assert_ne!(was, "signed_in");
    // Two hundred rows that stay as they are, before the one that changes.
    let same: String = (0..200)
        .map(|row| format!("was-page-9{row}=admins&access-page-9{row}=admins&"))
        .collect();
    let form = format!("{same}was-dashboard-{id}={was}&access-dashboard-{id}=signed_in");
    let cut = site.post(&mut admin, "/admin/users/access", &form).await;
    assert_eq!(cut.location(), "/admin/users/access?notice=cut_off");
    assert_eq!(last().await.unwrap().1, was);
    site.post(&mut admin, "/admin/users/access", &format!("{form}&end=1"))
        .await;
    assert_eq!(last().await.unwrap().1, "signed_in");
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
            auth.create_account_in_groups(
                &who,
                name,
                PASSWORD,
                rank,
                Vec::new(),
                None,
                bottleship::auth::SpacesAllowed::No,
                now(),
            )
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
    assert!(board.body.contains("board-pills"), "{}", board.body);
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
        page.body.contains("name=\"email_domains\"") && !page.body.contains("change-fold"),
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
    // Its form is in view and holds what was typed (#524: no fold).
    assert!(!main.contains("change-fold"), "{main}");
    assert!(main.contains("value=\"not a domain\""), "{main}");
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
    assert!(all.body.contains("value=\"second_step\""));

    let only = site
        .get(&mut admin, "/admin/activity?show=second_step")
        .await;
    assert!(only.body.contains("Typed a wrong two-factor code"));
    assert!(only.body.contains("Too many wrong codes"));
    assert!(!only.body.contains(">Signed in<"), "{}", only.body);
    // Found by the words on screen, by who, or by what the log holds.
    let found = site
        .get(&mut admin, "/admin/activity?q=wrong+two-factor")
        .await;
    assert!(found.body.contains("Typed a wrong two-factor code"));
    assert!(!found.body.contains(">Signed in<"), "{}", found.body);
    let nobody = site.get(&mut admin, "/admin/activity?who=Robin").await;
    assert!(
        nobody.body.contains("Nothing in the log matches."),
        "{}",
        nobody.body
    );
    let (filtered, people) = site
        .auth
        .activity_found(
            &sam,
            None,
            50,
            bottleship::auth::ActivityFilter {
                person: Some("Sam".to_string()),
                second_step: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(filtered.len(), 3);
    assert_eq!(people, ["Sam"]);
}

/// #524: General is one page of rows with one Save. Everything is out in the
/// open; one save changes several settings and logs one line for each; saving
/// nothing logs nothing; a switch left off the form is not turned off.
#[tokio::test]
async fn general_is_one_form_that_saves_what_changed_and_nothing_else() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let page = site.get(&mut admin, "/admin/settings").await;
    for text in [
        "Your site",
        "name=\"time_zone\"",
        "name=\"site_description\"",
        "name=\"sign_in_message\"",
        "name=\"update_check\"",
        "name=\"whats_new\"",
        "name=\"activity_days\"",
        "name=\"icon_downloads\"",
        "name=\"update_address\"",
        "role=\"switch\"",
        "class=\"save-bar\"",
    ] {
        assert!(page.body.contains(text), "{text}: {}", page.body);
    }
    assert!(!page.body.contains("change-fold"));
    assert_eq!(
        page.body
            .matches("<form method=\"post\" action=\"/admin/settings\"")
            .count(),
        1
    );

    let count_log = |body: &str| body.matches("<tr").count();
    let before = site.get(&mut admin, "/admin/activity").await;
    // Nothing changed: nothing logged.
    let same = site
        .post(
            &mut admin,
            "/admin/settings",
            "shown=update_check&update_check=on&shown=whats_new&whats_new=on&shown=icon_downloads&icon_downloads=on&activity_days=90&time_zone=UTC",
        )
        .await;
    let _ = same;
    let after_same = site.get(&mut admin, "/admin/activity").await;
    assert_eq!(
        count_log(&before.body),
        count_log(&after_same.body),
        "saving nothing logged something"
    );

    // Three changes in one save.
    let saved = site
        .post(
            &mut admin,
            "/admin/settings",
            "site_description=Our+lab&sign_in_message=Welcome+home&shown=icon_downloads&activity_days=30&time_zone=UTC",
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/settings?notice=saved",
        "{}",
        saved.body
    );
    let after = site.get(&mut admin, "/admin/settings").await;
    assert!(after.body.contains("value=\"Our lab\""), "{}", after.body);
    assert!(after.body.contains("Welcome home"));
    // Icons were switched off by leaving the ticked box out of a form that showed it.
    assert!(!site.auth.icon_downloads_on().await.unwrap());
    // A form without the whats_new switch leaves it as it was (on, by default).
    assert!(site.auth.whats_new_on().await.unwrap());

    // One bad value among several: nothing saves, and what was typed stays.
    let bad = site
        .post(
            &mut admin,
            "/admin/settings",
            "site_description=Typed+but+kept&sign_in_message=Zebra+messagesign_in_message=Another&activity_days=30&time_zone=UTC&update_address=http%3A%2F%2Fexample.com",
        )
        .await;
    assert!(bad.body.contains("Typed but kept"), "{}", bad.body);
    assert!(
        bad.body.contains("<details class=\"setting-more\" open>"),
        "the problem is under More, so More opens: {}",
        bad.body
    );
    let unchanged = site.get(&mut admin, "/admin/settings").await;
    assert!(
        unchanged.body.contains("value=\"Our lab\""),
        "{}",
        unchanged.body
    );
    assert!(!unchanged.body.contains("Zebra message"));
}

#[tokio::test]
async fn the_users_table_can_be_searched_sorted_and_cut_into_pages() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    for name in ["Robin", "alex", "Blake"] {
        let made = site
            .post(
                &mut admin,
                "/admin/users/new",
                &format!(
                    "username={name}&password={0}&password_again={0}&role=member",
                    encoded("a long enough password")
                ),
            )
            .await;
        assert_eq!(made.location(), "/admin/users?notice=created");
    }
    let order = |body: &str| -> Vec<usize> {
        ["Sam", "Robin", "alex", "Blake"]
            .iter()
            .map(|name| {
                body.find(&format!("<th scope=\"row\">{name}"))
                    .unwrap_or(usize::MAX)
            })
            .collect()
    };
    // Before: as it always was, and the new column is there.
    let plain = site.get(&mut admin, "/admin/users").await;
    assert!(plain.body.contains("Registered"));
    assert!(plain.body.contains("Showing 4 of 4 people."));
    assert!(!plain.body.contains("aria-sort"));
    // Sorted by name, either way; the heading says which.
    let up = site.get(&mut admin, "/admin/users?sort=name&dir=up").await;
    let o = order(&up.body);
    assert!(o[2] < o[3] && o[3] < o[1] && o[1] < o[0], "{o:?}");
    assert!(up.body.contains("aria-sort=\"ascending\""));
    assert!(
        up.body
            .contains("href=\"/admin/users?sort=name&amp;dir=down\""),
        "{}",
        up.body
    );
    let down = site
        .get(&mut admin, "/admin/users?sort=name&dir=down")
        .await;
    assert!(down.body.contains("aria-sort=\"descending\""));
    // Search, without case; nothing found says so; a made-up sort is ignored.
    let found = site.get(&mut admin, "/admin/users?q=ROB").await;
    assert!(
        found.body.contains("<th scope=\"row\">Robin")
            && !found.body.contains("<th scope=\"row\">alex")
    );
    assert!(found.body.contains("Showing 1 of 1 people."));
    let none = site.get(&mut admin, "/admin/users?q=zzz").await;
    assert!(none.body.contains("Nobody matches that search."));
    let odd = site
        .get(&mut admin, "/admin/users?sort=password_hash&per=7&page=-3")
        .await;
    assert_eq!(odd.status, StatusCode::OK);
    assert!(odd.body.contains("Showing 4 of 4 people."));
    // Pages: two to a page isn't offered, 10 is the least, so only the links
    // for a search that keeps its words are checked here.
    let kept = site
        .get(&mut admin, "/admin/users?q=a&sort=role&dir=up")
        .await;
    assert!(
        kept.body.contains("name=\"sort\" value=\"role\""),
        "the search keeps the sort"
    );
    // Text in the search is shown as text.
    let script = site.get(&mut admin, "/admin/users?q=%3Cscript%3E").await;
    assert!(!script.body.contains("<script>") || !script.body.contains("value=\"<script>"));
    assert!(
        script.body.contains("value=\"&lt;script&gt;\""),
        "{}",
        script.body
    );
}

#[tokio::test]
async fn the_welcome_guide_is_written_by_an_admin_and_shown_to_a_new_member_after_joining() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    // Nothing written: the page says so, and joining goes straight Home.
    let empty = site.get(&mut admin, "/admin/invites/join-pages").await;
    assert_eq!(empty.status, StatusCode::OK);
    assert!(empty.body.contains("No steps yet."));
    assert!(
        site.get(&mut admin, "/admin/invites")
            .await
            .body
            .contains("href=\"/admin/invites/join-pages\"")
    );

    // Two steps; the second has a button. A bad button, title and address are refused.
    let added = site
        .post(
            &mut admin,
            "/admin/invites/join-pages",
            "do=add&title=Hello&body=**Welcome**+to+the+lab&label=&url=",
        )
        .await;
    assert_eq!(added.location(), "/admin/invites/join-pages?notice=added");
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        "do=add&title=Watch&body=Open+it&label=Jellyfin&url=https%3A%2F%2Fjf.example",
    )
    .await;
    for (form, problem) in [
        ("do=add&title=&body=x&label=&url=", "title"),
        ("do=add&title=t&body=+&label=&url=", "body"),
        (
            "do=add&title=t&body=x&label=Go&url=javascript%3Aalert(1)",
            "button",
        ),
        ("do=add&title=t&body=x&label=Go&url=", "button"),
    ] {
        let refused = site
            .post(&mut admin, "/admin/invites/join-pages", form)
            .await;
        assert_eq!(
            refused.location(),
            format!("/admin/invites/join-pages?problem={problem}")
        );
    }
    let page = site.get(&mut admin, "/admin/invites/join-pages").await;
    assert!(page.body.contains(">Hello</a>") && page.body.contains(">Watch</a>"));
    assert!(!page.body.contains("Give the step a title"));
    let refused = site
        .get(&mut admin, "/admin/invites/join-pages?problem=title")
        .await;
    assert!(
        refused
            .body
            .contains("Give the step a title of 1 to 80 letters.")
    );

    // Moving: Watch goes first, and back.
    let ids: Vec<String> = page
        .body
        .match_indices("?edit=")
        .map(|(at, found)| {
            page.body[at + found.len()..]
                .split('"')
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    let (hello, watch) = (ids[0].clone(), ids[1].clone());
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!("do=up&id={watch}"),
    )
    .await;
    let moved = site.get(&mut admin, "/admin/invites/join-pages").await;
    assert!(moved.body.find(">Watch</a>").unwrap() < moved.body.find(">Hello</a>").unwrap());
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!("do=down&id={watch}"),
    )
    .await;

    // A member sees one step at a time with Back and Next; text is safe.
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!(
            "do=save&id={hello}&title=Hello&body=hi+%3Cscript%3Ex%3C%2Fscript%3E+**bold**&label=&url="
        ),
    )
    .await;
    let first = site.get(&mut admin, "/welcome").await;
    assert!(first.body.contains("Step 1 of 2"), "{}", first.body);
    assert!(first.body.contains("<strong>bold</strong>"));
    assert!(!first.body.contains("<script>x"));
    assert!(
        first.body.contains("href=\"/welcome?step=2\"") && first.body.contains("Skip the guide")
    );
    assert!(!first.body.contains("Back"));
    let second = site.get(&mut admin, "/welcome?step=2").await;
    assert!(
        second.body.contains("Step 2 of 2") && second.body.contains("href=\"https://jf.example\"")
    );
    assert!(second.body.contains("Finish") && !second.body.contains("Skip the guide"));
    let past = site.get(&mut admin, "/welcome?step=99").await;
    assert!(
        past.body.contains("Step 2 of 2"),
        "a step past the end is the last"
    );

    // Joining with an invite lands on the guide.
    let made = site
        .post(&mut admin, "/admin/invites", "days=3&uses=1")
        .await;
    let link = shown_invite(&made.body);
    let code = link.trim_start_matches("/join?code=");
    let mut robin = Browser::default();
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
    assert_eq!(joined.location(), "/welcome");

    // Deleting the steps sends the next joiner Home again.
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!("do=delete&id={hello}"),
    )
    .await;
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!("do=delete&id={watch}"),
    )
    .await;
    let none = site.get(&mut admin, "/welcome").await;
    assert!(none.body.contains("There is no guide yet."));
    let made = site
        .post(&mut admin, "/admin/invites", "days=3&uses=1")
        .await;
    let link = shown_invite(&made.body);
    let code = link.trim_start_matches("/join?code=");
    let mut blake = Browser::default();
    let joined = site
        .post(
            &mut blake,
            "/join",
            &format!(
                "code={code}&username=Blake&password={0}&password_again={0}",
                encoded("blake's own password")
            ),
        )
        .await;
    assert_ne!(joined.location(), "/welcome");

    // Members can't write it.
    let refused = site.get(&mut robin, "/admin/invites/join-pages").await;
    assert_ne!(refused.status, StatusCode::OK);
}

#[tokio::test]
async fn a_name_is_never_used_for_two_rows_on_the_general_page() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let page = site.get(&mut admin, "/admin/settings").await;
    let mut seen = std::collections::HashSet::new();
    // The settings form itself (other small forms on the page, such as the
    // update check, have their own fields).
    let start = page.body.find("action=\"/admin/settings\"").unwrap();
    let form = &page.body[start..];
    let form = &form[..form.find("</form>").unwrap_or(form.len())];
    let mut rest = form;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let is_control = ["input ", "select ", "textarea "]
            .iter()
            .any(|kind| tag.starts_with(kind));
        if !is_control {
            continue;
        }
        let Some(from) = tag.find(" name=\"") else {
            continue;
        };
        let value = &tag[from + 7..];
        let name = value.split('"').next().unwrap_or_default();
        // A radio group shares one name by design; the hidden "shown" field
        // lists every switch on the page; the form's own token repeats.
        let shared = tag.contains("type=\"radio\"")
            || tag.contains("type=\"hidden\"") && (name == "shown" || name.contains("csrf"));
        if shared {
            continue;
        }
        // The admin's own look switches are one group under one name, told
        // apart by their values.
        let name = match tag.find(" value=\"") {
            Some(at) if name == "look" => {
                let value = tag[at + 8..].split('"').next().unwrap_or_default();
                format!("look={value}")
            }
            _ => name.to_owned(),
        };
        assert!(seen.insert(name.clone()), "{name} is used twice");
    }
    assert!(seen.len() > 3, "the page has its controls: {seen:?}");
}

// ---- Before joining, steps for each app, and start pages (Group F) ----

/// Joins with a fresh one-use invite (in `groups`) and returns the answer to
/// the join form; `extra` is added to the form (the rules tick, say).
async fn join_as(
    site: &Site,
    admin: &mut Browser,
    who: &mut Browser,
    name: &str,
    groups: &[i64],
    extra: &str,
) -> Answer {
    let boxes: String = groups.iter().map(|id| format!("&group={id}")).collect();
    let made = site
        .post(admin, "/admin/invites", &format!("days=3&uses=1{boxes}"))
        .await;
    let link = shown_invite(&made.body);
    let code = link.trim_start_matches("/join?code=");
    site.post(
        who,
        "/join",
        &format!(
            "code={code}&username={name}&password={0}&password_again={0}{extra}",
            encoded(&format!("{name}'s own password"))
        ),
    )
    .await
}

async fn account_count(site: &Site) -> i64 {
    site.db
        .read(|db| db.query_row("SELECT COUNT(*) FROM accounts", [], |row| row.get(0)))
        .await
        .unwrap()
}

async fn agreements(site: &Site) -> Vec<(String, i64)> {
    site.db
        .read(|db| {
            db.prepare(
                "SELECT a.username, g.version FROM join_agreements g
                   JOIN accounts a ON a.id = g.account_id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
        })
        .await
        .unwrap()
}

fn rules_form(about: &str, rules: &str) -> String {
    format!("do=rules&about={}&rules={}", encoded(about), encoded(rules))
}

#[tokio::test]
async fn join_page_unchanged_without_rules() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let made = site
        .post(&mut admin, "/admin/invites", "days=3&uses=1")
        .await;
    let link = shown_invite(&made.body);
    let page = site.get(&mut Browser::default(), &link).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.body.contains("name=\"agree\""), "{}", page.body);
    assert!(!page.body.contains("About this server"));
    // Joining works exactly as before, and nothing is kept about rules.
    let code = link.trim_start_matches("/join?code=");
    let joined = site
        .post(
            &mut Browser::default(),
            "/join",
            &format!(
                "code={code}&username=Robin&password={0}&password_again={0}",
                encoded("robin's own password")
            ),
        )
        .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER, "{}", joined.body);
    assert!(agreements(&site).await.is_empty());
}

#[tokio::test]
async fn rules_must_be_ticked() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let saved = site
        .post(
            &mut admin,
            "/admin/invites/join-pages",
            &rules_form("A small club.", "Be kind."),
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/invites/join-pages?notice=rules_saved"
    );
    let made = site
        .post(&mut admin, "/admin/invites", "days=3&uses=1")
        .await;
    let link = shown_invite(&made.body);
    let page = site.get(&mut Browser::default(), &link).await;
    assert!(page.body.contains("About this server") && page.body.contains("A small club."));
    assert!(page.body.contains("I agree to these rules") && page.body.contains("Be kind."));
    assert!(
        page.body.contains("name=\"agree\"")
            && page.body.contains("name=\"rules_version\" value=\"1\"")
    );

    let before = account_count(&site).await;
    let code = link.trim_start_matches("/join?code=");
    let form = |extra: &str| {
        format!(
            "code={code}&username=Robin&password={0}&password_again={0}{extra}",
            encoded("robin's own password")
        )
    };
    // No tick: the form comes back with the words, no account, link unspent.
    let mut robin = Browser::default();
    let refused = site
        .post(&mut robin, "/join", &form("&rules_version=1"))
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert!(
        refused
            .body
            .contains("Tick the box to agree to the rules before joining.")
    );
    assert!(
        refused.body.contains("value=\"Robin\""),
        "what was typed comes back"
    );
    assert_eq!(account_count(&site).await, before);
    // A tick for a version that isn't the current one doesn't count either.
    for stale in [
        "&agree=1&rules_version=0",
        "&agree=1&rules_version=2",
        "&agree=1&rules_version=x",
        "&agree=1",
    ] {
        let refused = site.post(&mut robin, "/join", &form(stale)).await;
        assert_eq!(refused.status, StatusCode::OK, "{stale}");
        assert_eq!(account_count(&site).await, before, "{stale}");
    }
    let still = site.get(&mut Browser::default(), &link).await;
    assert!(
        still.body.contains("name=\"agree\""),
        "the invite is still good"
    );
    assert_eq!(
        site.db
            .read(
                |db| db.query_row("SELECT COUNT(*) FROM invite_uses", [], |row| row
                    .get::<_, i64>(0))
            )
            .await
            .unwrap(),
        0
    );

    // Ticked: the account is made and the agreement kept with the version.
    let joined = site
        .post(&mut robin, "/join", &form("&agree=1&rules_version=1"))
        .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER, "{}", joined.body);
    assert_eq!(agreements(&site).await, [("Robin".to_string(), 1)]);
    let account = site.get(&mut robin, "/account").await;
    assert!(
        account.body.contains("You agreed to the rules on "),
        "{}",
        account.body
    );
}

#[tokio::test]
async fn changed_rules_ask_only_new_members_and_old_agreements_stay() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &rules_form("", "First rules."),
    )
    .await;
    let mut robin = Browser::default();
    let joined = join_as(
        &site,
        &mut admin,
        &mut robin,
        "Robin",
        &[],
        "&agree=1&rules_version=1",
    )
    .await;
    assert_eq!(joined.status, StatusCode::SEE_OTHER);
    // Editing only the about text keeps the version; editing the rules raises it.
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &rules_form("Hello.", "First rules."),
    )
    .await;
    assert_eq!(rules_version(&site).await, 1);
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &rules_form("Hello.", "Second rules."),
    )
    .await;
    assert_eq!(rules_version(&site).await, 2);
    // Robin still agreed to version 1; a new member must agree to 2.
    let mut blake = Browser::default();
    let old = join_as(
        &site,
        &mut admin,
        &mut blake,
        "Blake",
        &[],
        "&agree=1&rules_version=1",
    )
    .await;
    assert_eq!(
        old.status,
        StatusCode::OK,
        "the rules changed under the form"
    );
    let new = join_as(
        &site,
        &mut admin,
        &mut blake,
        "Blake",
        &[],
        "&agree=1&rules_version=2",
    )
    .await;
    assert_eq!(new.status, StatusCode::SEE_OTHER, "{}", new.body);
    let mut kept = agreements(&site).await;
    kept.sort();
    assert_eq!(kept, [("Blake".to_string(), 2), ("Robin".to_string(), 1)]);
}

async fn rules_version(site: &Site) -> i64 {
    site.db
        .read(|db| db.query_row("SELECT version FROM join_rules", [], |row| row.get(0)))
        .await
        .unwrap()
}

#[tokio::test]
async fn about_and_rules_are_text_not_html() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let nasty =
        "<b>bold</b> <script>alert(1)</script>\n\nSecond <i>paragraph</i> [x](javascript:alert(1))";
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &rules_form(nasty, nasty),
    )
    .await;
    let made = site
        .post(&mut admin, "/admin/invites", "days=3&uses=1")
        .await;
    let page = site
        .get(&mut Browser::default(), &shown_invite(&made.body))
        .await;
    assert!(
        page.body.contains("&lt;b&gt;bold&lt;/b&gt;"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("<b>bold") && !page.body.contains("<script>alert"));
    assert!(!page.body.contains("<i>paragraph") && !page.body.contains("<a href=\"javascript"));
    assert_eq!(
        page.body.matches("class=\"join-text\"").count(),
        4,
        "two paragraphs each"
    );
    // The admin's own boxes show it escaped as well.
    let editor = site.get(&mut admin, "/admin/invites/join-pages").await;
    assert!(!editor.body.contains("<script>alert"), "{}", editor.body);
    assert!(editor.body.contains("Before joining"));
}

#[tokio::test]
async fn only_admins_set_the_rules_and_too_long_texts_are_refused() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    let refused = site
        .post(
            &mut robin,
            "/admin/invites/join-pages",
            &rules_form("mine", "mine"),
        )
        .await;
    assert_ne!(refused.status, StatusCode::OK);
    assert_eq!(rules_version(&site).await, 0);
    let stranger = site
        .post(
            &mut Browser::default(),
            "/admin/invites/join-pages",
            &rules_form("x", "x"),
        )
        .await;
    assert_ne!(stranger.status, StatusCode::OK);
    let saved: String = site
        .db
        .read(|db| {
            db.query_row("SELECT about || rules FROM join_rules", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(saved, "", "neither a member nor a stranger changed it");

    let long = site
        .post(
            &mut admin,
            "/admin/invites/join-pages",
            &rules_form(&"x".repeat(2001), "r"),
        )
        .await;
    assert_eq!(long.location(), "/admin/invites/join-pages?problem=about");
    let long = site
        .post(
            &mut admin,
            "/admin/invites/join-pages",
            &rules_form("a", &"x".repeat(4001)),
        )
        .await;
    assert_eq!(long.location(), "/admin/invites/join-pages?problem=rules");
    assert_eq!(rules_version(&site).await, 0, "nothing was saved");
}

/// A connection (an app) to give steps and invites to, made up.
async fn make_connection(site: &Site, name: &str) -> i64 {
    let name = name.to_string();
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES (?1, 'other', 'http://192.0.2.10:8096', 0)",
                [name],
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn steps_for_an_app_reach_only_members_given_that_app() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let jellyfin = make_connection(&site, "Jellyfin").await;
    let plex = make_connection(&site, "Plex").await;
    for (title, shown_to) in [
        ("Welcome all", "everyone".to_string()),
        ("Using Jellyfin", jellyfin.to_string()),
        ("Using Plex", plex.to_string()),
    ] {
        let added = site
            .post(
                &mut admin,
                "/admin/invites/join-pages",
                &format!(
                    "do=add&title={}&body=text&label=&url=&for={shown_to}",
                    encoded(title)
                ),
            )
            .await;
        assert_eq!(
            added.location(),
            "/admin/invites/join-pages?notice=added",
            "{title}"
        );
    }
    // Tampered "Shown to" is refused, and the editor offers each app by name.
    for bad in ["abc", "99999", "-1"] {
        let refused = site
            .post(
                &mut admin,
                "/admin/invites/join-pages",
                &format!("do=add&title=t&body=b&label=&url=&for={bad}"),
            )
            .await;
        assert_eq!(
            refused.location(),
            "/admin/invites/join-pages?problem=app",
            "{bad}"
        );
    }
    let editor = site
        .get(&mut admin, "/admin/invites/join-pages?add=after")
        .await;
    assert!(editor.body.contains("Shown to") && editor.body.contains(">Everyone<"));
    assert!(editor.body.contains(">Jellyfin<") && editor.body.contains(">Plex<"));

    // Robin joins with no app; Blake's invite gave Jellyfin.
    let mut robin = Browser::default();
    let joined = join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    assert_eq!(joined.location(), "/welcome");
    let page = site.get(&mut robin, "/welcome").await;
    assert!(
        page.body.contains("Step 1 of 1") && page.body.contains("Welcome all"),
        "{}",
        page.body
    );
    assert!(!page.body.contains("Using Jellyfin"));

    let mut blake = Browser::default();
    join_as(&site, &mut admin, &mut blake, "Blake", &[], "").await;
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO invite_apps (invite_id, connection_id)
                 SELECT invite_id, ?1 FROM invite_uses WHERE username = 'Blake'",
                [jellyfin],
            )
        })
        .await
        .unwrap();
    let first = site.get(&mut blake, "/welcome").await;
    assert!(first.body.contains("Step 1 of 2"), "{}", first.body);
    let second = site.get(&mut blake, "/welcome?step=2").await;
    assert!(second.body.contains("Using Jellyfin") && !second.body.contains("Using Plex"));
    let past = site.get(&mut blake, "/welcome?step=9").await;
    assert!(past.body.contains("Step 2 of 2"));

    // Removing the app takes its steps with it.
    site.db
        .call(move |db| db.execute("DELETE FROM app_connections WHERE id = ?1", [jellyfin]))
        .await
        .unwrap();
    let after = site.get(&mut blake, "/welcome").await;
    assert!(after.body.contains("Step 1 of 1"), "{}", after.body);
}

#[tokio::test]
async fn a_guide_of_only_other_apps_steps_is_skipped_for_a_member_without_them() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let plex = make_connection(&site, "Plex").await;
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!("do=add&title=Plex&body=text&label=&url=&for={plex}"),
    )
    .await;
    let mut robin = Browser::default();
    let joined = join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    assert_eq!(
        joined.location(),
        "/",
        "no step for this member: straight on"
    );
}

// Start pages.

async fn make_board(site: &Site, admin: &mut Browser, name: &str, visibility: &str) -> i64 {
    site.post(admin, "/admin/dashboards", &format!("add=1&name={name}"))
        .await;
    let (name, visibility) = (name.to_string(), visibility.to_string());
    site.db
        .call(move |db| {
            db.execute(
                "UPDATE dashboards SET visibility = ?2 WHERE name = ?1",
                (&name, &visibility),
            )?;
            db.query_row(
                "SELECT id FROM dashboards WHERE name = ?1",
                [&name],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

async fn put_in_group(site: &Site, who: &str, group: i64) {
    let who = who.to_string();
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO group_members (group_id, account_id)
                 SELECT ?2, id FROM accounts WHERE username = ?1",
                (&who, group),
            )
        })
        .await
        .unwrap();
}

/// Signs `name` in again, with the password `join_as` gave them.
async fn sign_in_answer(site: &Site, name: &str, extra: &str) -> (Browser, Answer) {
    let mut browser = Browser::default();
    let answer = site
        .post(
            &mut browser,
            "/login",
            &format!(
                "username={name}&password={}{extra}",
                encoded(&format!("{name}'s own password"))
            ),
        )
        .await;
    (browser, answer)
}

async fn group_start(site: &Site, admin: &mut Browser, group: i64, word: &str) -> Answer {
    site.post(
        admin,
        "/admin/users/groups/start-page",
        &format!("group={group}&start={}", encoded(word)),
    )
    .await
}

#[tokio::test]
async fn no_choice_lands_on_home_and_a_group_choice_is_used_after_sign_in() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let board = make_board(&site, &mut admin, "Media", "signed_in").await;
    let team = site.make_group(&mut admin, "Team").await;
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    put_in_group(&site, "Robin", team).await;
    let (_, plain) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(plain.location(), "/", "no choice: Home");

    let saved = group_start(&site, &mut admin, team, &format!("dashboard:{board}")).await;
    assert_eq!(
        saved.location(),
        "/admin/users/groups?notice=start_saved#group-start-pages"
    );
    // A line in the activity log, under the group's name.
    let logged: i64 = site
        .db
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM activity
                  WHERE event = 'group_start_page_changed' AND subject = 'Team'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(logged, 1);
    let groups = site.get(&mut admin, "/admin/users/groups").await;
    assert!(
        groups
            .body
            .contains(&format!("<option value=\"dashboard:{board}\" selected")),
        "{}",
        groups.body
    );
    let (mut robin, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(landed.location(), format!("/dashboard?id={board}"));
    // Going to / still shows Home.
    let front = site.get(&mut robin, "/").await;
    assert_eq!(front.status, StatusCode::OK);
    assert!(front.headers.get("location").is_none());
}

#[tokio::test]
async fn own_choice_beats_the_group_and_two_groups_go_by_name() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let (a, b, c) = (
        make_board(&site, &mut admin, "Alpha", "signed_in").await,
        make_board(&site, &mut admin, "Beta", "signed_in").await,
        make_board(&site, &mut admin, "Gamma", "signed_in").await,
    );
    let zebras = site.make_group(&mut admin, "Zebras").await;
    let apes = site.make_group(&mut admin, "Apes").await;
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    put_in_group(&site, "Robin", zebras).await;
    put_in_group(&site, "Robin", apes).await;
    group_start(&site, &mut admin, zebras, &format!("dashboard:{a}")).await;
    group_start(&site, &mut admin, apes, &format!("dashboard:{b}")).await;
    let (_, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(
        landed.location(),
        format!("/dashboard?id={b}"),
        "Apes before Zebras"
    );

    // Their own choice, made on their Account page, wins.
    let (mut robin, _) = sign_in_answer(&site, "Robin", "").await;
    let page = site.get(&mut robin, "/account").await;
    assert!(
        page.body.contains("Start page") && page.body.contains(&format!("value=\"dashboard:{c}\"")),
        "{}",
        page.body
    );
    let saved = site
        .post(
            &mut robin,
            "/account/start-page",
            &format!("start=dashboard%3A{c}"),
        )
        .await;
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.body);
    let (_, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(landed.location(), format!("/dashboard?id={c}"));
    // Back to Home removes it, and the group's choice is next.
    site.post(&mut robin, "/account/start-page", "start=home")
        .await;
    let (_, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(landed.location(), format!("/dashboard?id={b}"));
}

#[tokio::test]
async fn a_choice_they_cannot_open_is_skipped_and_never_chosen_by_hand() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let hidden = make_board(&site, &mut admin, "Admins only", "admins").await;
    let open = make_board(&site, &mut admin, "Family", "signed_in").await;
    let apes = site.make_group(&mut admin, "Apes").await;
    let zebras = site.make_group(&mut admin, "Zebras").await;
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    put_in_group(&site, "Robin", apes).await;
    put_in_group(&site, "Robin", zebras).await;
    group_start(&site, &mut admin, apes, &format!("dashboard:{hidden}")).await;
    let (_, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(
        landed.location(),
        "/",
        "not shared with them: Home, never a refusal"
    );
    // The next group's choice is tried when the first can't be opened.
    group_start(&site, &mut admin, zebras, &format!("dashboard:{open}")).await;
    let (mut robin, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(landed.location(), format!("/dashboard?id={open}"));
    // A form can't set one they can't open, one that isn't there, or junk.
    for bad in [
        format!("dashboard%3A{hidden}"),
        "dashboard%3A99999".to_string(),
        "app%3A1".to_string(),
        "javascript%3Aalert(1)".to_string(),
        "https%3A%2F%2Fevil.example%2F".to_string(),
        String::new(),
    ] {
        let refused = site
            .post(&mut robin, "/account/start-page", &format!("start={bad}"))
            .await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{bad}");
    }
    // A member can't set a group's.
    let refused = group_start(&site, &mut robin, apes, "home").await;
    assert_ne!(refused.status, StatusCode::OK);
    let junk = group_start(&site, &mut admin, apes, "https://evil.example/").await;
    assert_eq!(junk.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_next_address_wins_and_deleting_the_dashboard_clears_the_choice() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let board = make_board(&site, &mut admin, "Media", "signed_in").await;
    let team = site.make_group(&mut admin, "Team").await;
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    put_in_group(&site, "Robin", team).await;
    group_start(&site, &mut admin, team, &format!("dashboard:{board}")).await;
    let (_, with_next) = sign_in_answer(&site, "Robin", "&next=%2Faccount").await;
    assert_eq!(with_next.location(), "/account");
    // An address on another site is never followed.
    let (_, evil) = sign_in_answer(&site, "Robin", "&next=%2F%2Fevil.example").await;
    assert!(
        !evil.location().contains("evil.example"),
        "{}",
        evil.location()
    );
    site.db
        .call(move |db| db.execute("DELETE FROM dashboards WHERE id = ?1", [board]))
        .await
        .unwrap();
    let left: i64 = site
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM start_pages", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(left, 0);
    let (_, landed) = sign_in_answer(&site, "Robin", "").await;
    assert_eq!(landed.location(), "/");
}

#[tokio::test]
async fn joining_lands_on_the_start_page_after_the_guide_or_straight_away() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let board = make_board(&site, &mut admin, "Media", "signed_in").await;
    let team = site.make_group(&mut admin, "Team").await;
    group_start(&site, &mut admin, team, &format!("dashboard:{board}")).await;
    // No guide: straight to it.
    let mut robin = Browser::default();
    let joined = join_as(&site, &mut admin, &mut robin, "Robin", &[team], "").await;
    assert_eq!(
        joined.location(),
        format!("/dashboard?id={board}"),
        "{}",
        joined.body
    );
    // With a guide: the guide first, and Finish and Skip go to the start page.
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        "do=add&title=One&body=a&label=&url=&for=everyone",
    )
    .await;
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        "do=add&title=Two&body=b&label=&url=&for=everyone",
    )
    .await;
    let mut blake = Browser::default();
    let joined = join_as(&site, &mut admin, &mut blake, "Blake", &[team], "").await;
    assert_eq!(joined.location(), "/welcome");
    let first = site.get(&mut blake, "/welcome").await;
    let target = format!("href=\"/dashboard?id={board}\"");
    assert!(first.body.contains(&target), "Skip: {}", first.body);
    let last = site.get(&mut blake, "/welcome?step=2").await;
    assert!(last.body.contains(&target), "Finish: {}", last.body);
}

#[tokio::test]
async fn a_join_with_a_made_up_code_shows_neither_the_about_text_nor_the_rules() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let saved = site
        .post(
            &mut admin,
            "/admin/invites/join-pages",
            &rules_form("A small club.", "Be kind."),
        )
        .await;
    assert_eq!(
        saved.location(),
        "/admin/invites/join-pages?notice=rules_saved"
    );
    // The change is in the activity log, without the texts; saving the same
    // texts again adds nothing.
    async fn log_lines(site: &Site) -> Result<i64, bottleship::db::DbError> {
        site.db
            .read(|db| {
                db.query_row(
                    "SELECT COUNT(*) FROM activity WHERE event = 'join_rules_changed'
                        AND coalesce(subject, '') || coalesce(before, '') || coalesce(after, '') NOT LIKE '%club%'
                        AND coalesce(subject, '') || coalesce(before, '') || coalesce(after, '') NOT LIKE '%kind%'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
            })
            .await
    }
    assert_eq!(log_lines(&site).await.unwrap(), 1);
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &rules_form("A small club.", "Be kind."),
    )
    .await;
    assert_eq!(log_lines(&site).await.unwrap(), 1);
    let before = account_count(&site).await;
    let mut stranger = Browser::default();
    // A code that looks like one, and a word that doesn't: both get the
    // "not valid" page, with nothing about this server, and make no account
    // (the form is not even drawn with a password that is too short).
    for code in ["ABCD-EFGH-JKLM-NPQR", "nonsense"] {
        let page = site
            .post(
                &mut stranger,
                "/join",
                &format!("code={code}&username=Robin&password=x&password_again=x"),
            )
            .await;
        assert!(
            !page.body.contains("A small club.") && !page.body.contains("Be kind."),
            "{code}: {}",
            page.body
        );
        assert!(!page.body.contains("name=\"agree\""), "{code}");
        assert!(!page.body.contains("About this server"), "{code}");
    }
    assert_eq!(account_count(&site).await, before);
}

// Join pages: the editor as a list of rows with a preview, words that fill
// themselves in, ready-made steps, and a file of steps.

#[tokio::test]
async fn the_old_welcome_address_goes_to_join_pages() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let old = site.get(&mut admin, "/admin/welcome").await;
    assert_eq!(old.location(), "/admin/invites/join-pages");
    let page = site.get(&mut admin, "/admin/invites/join-pages").await;
    assert!(page.body.contains("<h1") && page.body.contains("Join pages"));
}

#[tokio::test]
async fn words_in_braces_are_filled_in_for_the_person_reading_and_in_the_preview() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let files = make_connection(&site, "Files").await;
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!(
            "do=add&title={}&body={}&label=&url=&for={files}",
            encoded("Hi {username}"),
            encoded("Open {app name} at {app address}. {site name} {nothing}")
        ),
    )
    .await;
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO invite_apps (invite_id, connection_id)
                 SELECT invite_id, ?1 FROM invite_uses WHERE username = 'Robin'",
                [files],
            )
        })
        .await
        .unwrap();
    let page = site.get(&mut robin, "/welcome").await;
    assert!(page.body.contains("Hi Robin"), "{}", page.body);
    assert!(page.body.contains("Open Files at"), "{}", page.body);
    assert!(
        !page.body.contains("{username}")
            && !page.body.contains("{app name}")
            && !page.body.contains("{site name}")
    );
    assert!(
        page.body.contains("{nothing}"),
        "other braces stay as typed"
    );

    // The preview follows what is typed, with a sample name, and shows only text.
    let preview = site
        .get(
            &mut admin,
            &format!(
                "/admin/invites/join-pages/preview?title={}&body={}&label=Go&n=1&of=2",
                in_address("Hello {username}"),
                in_address("**bold** <script>x</script>")
            ),
        )
        .await;
    assert_eq!(preview.status, StatusCode::OK);
    assert!(preview.body.contains("Hello sam") && preview.body.contains("<strong>bold</strong>"));
    assert!(!preview.body.contains("<script>x"));
    assert!(preview.body.contains("Step 1 of 2") && preview.body.contains("Go"));
    // Members cannot ask for it.
    let refused = site
        .get(
            &mut robin,
            "/admin/invites/join-pages/preview?title=x&body=y",
        )
        .await;
    assert_ne!(refused.status, StatusCode::OK);
}

#[tokio::test]
async fn ready_made_steps_are_general_and_a_request_step_needs_a_request_app() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let files = make_connection(&site, "Files").await;
    for form in [
        "do=preset&preset=house_rules",
        "do=preset&preset=ask_help",
        "do=preset&preset=join_chat",
        &format!("do=preset&preset=install_app&for={files}"),
    ] {
        let added = site
            .post(&mut admin, "/admin/invites/join-pages", form)
            .await;
        assert_eq!(
            added.location(),
            "/admin/invites/join-pages?notice=added",
            "{form}"
        );
    }
    // A step made for an app needs an app; an unknown step is refused.
    for form in [
        "do=preset&preset=install_app",
        "do=preset&preset=install_app&for=99999",
        "do=preset&preset=nonsense",
    ] {
        let refused = site
            .post(&mut admin, "/admin/invites/join-pages", form)
            .await;
        assert!(refused.location().contains("problem="), "{form}");
    }
    let page = site.get(&mut admin, "/admin/invites/join-pages").await;
    for words in [
        "House rules",
        "Ask for help",
        "Join the chat",
        "Install the app",
    ] {
        assert!(page.body.contains(words), "{words}");
    }
    for word in ["film", "series", "movie", "Jellyfin", "Plex", "Emby"] {
        assert!(!page.body.contains(word), "{word}");
    }
    assert!(
        !page.body.contains("Make a request in"),
        "no request app yet"
    );
    site.db
        .call(|db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES ('Requests', 'seerr', 'http://192.0.2.11:5055', 0)",
                [],
            )
        })
        .await
        .unwrap();
    let page = site.get(&mut admin, "/admin/invites/join-pages").await;
    assert!(page.body.contains("Make a request in Requests"));
}

#[tokio::test]
async fn the_starter_steps_come_back_without_doubling_and_the_steps_can_be_saved_and_loaded() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let first = site
        .post(&mut admin, "/admin/invites/join-pages", "do=starter")
        .await;
    assert_eq!(first.location(), "/admin/invites/join-pages?notice=starter");
    site.post(&mut admin, "/admin/invites/join-pages", "do=starter")
        .await;
    assert_eq!(step_count(&site).await, 3, "asking twice adds nothing new");

    // A set with a step that has a button, then the file.
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        "do=set_add&set_name=Family",
    )
    .await;
    let family: i64 = site
        .db
        .read(|db| {
            db.query_row(
                "SELECT id FROM join_sets WHERE name = 'Family'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    site.post(
        &mut admin,
        "/admin/invites/join-pages",
        &format!("do=add&title=Chat&body=hello&label=Open&url=https%3A%2F%2Fchat.example&must_click=1&set={family}"),
    )
    .await;
    let file = site
        .get(&mut admin, "/admin/invites/join-pages/export")
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert!(file.body.contains("House rules") && file.body.contains("Family"));
    assert!(file.body.contains("https://chat.example"));
    assert!(!file.body.contains("connection") && !file.body.contains("invite"));
    // Members cannot download it.
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    let refused = site
        .get(&mut robin, "/admin/invites/join-pages/export")
        .await;
    assert_ne!(refused.status, StatusCode::OK);

    // Loading it adds the same steps again, after the ones there; a set that
    // is there is used, not made twice.
    let loaded = site
        .post(
            &mut admin,
            "/admin/invites/join-pages",
            &format!("do=import&file_text={}", encoded(&file.body)),
        )
        .await;
    assert_eq!(
        loaded.location(),
        "/admin/invites/join-pages?notice=loaded&n=4"
    );
    assert_eq!(step_count(&site).await, 8);
    let sets: i64 = site
        .db
        .read(|db| db.query_row("SELECT COUNT(*) FROM join_sets", [], |row| row.get(0)))
        .await
        .unwrap();
    assert_eq!(sets, 1);

    // Anything else is refused as a whole.
    for bad in [
        "not a file",
        "{\"format\":\"other\",\"version\":1,\"sets\":[]}",
        "{\"format\":\"bottleship-join-steps\",\"version\":1,\"sets\":[{\"name\":null,\"steps\":[{\"phase\":\"after\",\"title\":\"Fine\",\"body\":\"ok\"},{\"phase\":\"after\",\"title\":\"\",\"body\":\"x\"}]}]}",
        "{\"format\":\"bottleship-join-steps\",\"version\":1,\"sets\":[{\"name\":null,\"steps\":[{\"phase\":\"after\",\"title\":\"Bad\",\"body\":\"x\",\"button_label\":\"Go\",\"button_url\":\"javascript:alert(1)\"}]}]}",
    ] {
        let refused = site
            .post(
                &mut admin,
                "/admin/invites/join-pages",
                &format!("do=import&file_text={}", encoded(bad)),
            )
            .await;
        assert_eq!(
            refused.location(),
            "/admin/invites/join-pages?problem=file",
            "{bad}"
        );
    }
    assert_eq!(
        step_count(&site).await,
        8,
        "nothing from a refused file was kept"
    );
}

async fn step_count(site: &Site) -> i64 {
    site.db
        .read(|db| db.query_row("SELECT COUNT(*) FROM welcome_steps", [], |row| row.get(0)))
        .await
        .unwrap()
}

// The alert for a join says which invite and which apps.

#[tokio::test]
async fn the_alert_for_a_join_says_which_invite_and_which_apps() {
    let site = Site::new().await;
    let mut admin = site.signed_in("Sam", PASSWORD).await;
    let files = make_connection(&site, "Files").await;
    let wiki = make_connection(&site, "Wiki").await;

    // An invite with no apps.
    let mut robin = Browser::default();
    join_as(&site, &mut admin, &mut robin, "Robin", &[], "").await;
    // An invite that gives accounts in two apps.
    let made = site.post(&mut admin, "/admin/invites", "days=3").await;
    let code = shown_invite(&made.body)
        .trim_start_matches("/join?code=")
        .to_string();
    site.db
        .call(move |db| {
            db.execute(
                "INSERT INTO invite_apps (invite_id, connection_id)
                 SELECT (SELECT MAX(id) FROM invites), c FROM (SELECT ?1 AS c UNION SELECT ?2)",
                [files, wiki],
            )
        })
        .await
        .unwrap();
    let mut blake = Browser::default();
    site.post(
        &mut blake,
        "/join",
        &format!(
            "code={code}&username=Blake&password={0}&password_again={0}",
            encoded("blake's own password")
        ),
    )
    .await;

    let note = |name: &'static str| {
        let db = site.db.clone();
        async move {
            db.read(move |db| bottleship::alerts::join_note(db, name))
                .await
                .unwrap()
        }
    };
    let robin_note = note("Robin").await.unwrap();
    assert!(
        robin_note.starts_with("Joined with the invite made by Sam on ")
            && robin_note.ends_with("Accounts in: no apps."),
        "{robin_note}"
    );
    let blake_note = note("Blake").await.unwrap();
    assert!(
        blake_note.ends_with("Accounts in: Files, Wiki."),
        "{blake_note}"
    );
    // Sam made an account without an invite: nothing to add.
    assert_eq!(note("Sam").await, None);
    // The in-app notification list says the same.
    site.db
        .call(|db| {
            let event = bottleship::events::Event {
                kind: bottleship::events::EventKind::MemberJoined,
                subject: "Blake".to_string(),
                at: 1,
                address: None,
                urgent: false,
            };
            bottleship::notifications::note_alert(db, &event, 1)
        })
        .await
        .unwrap();
    let bodies: Vec<String> = site
        .db
        .read(|db| {
            db.prepare("SELECT body FROM notifications WHERE kind = 'member_joined'")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert!(
        bodies.iter().any(
            |body| body.contains("Joined with the invite made by Sam on ")
                && body.contains("Accounts in: Files, Wiki.")
        ),
        "{bodies:?}"
    );
    // The event programs hear still holds just the name.
    let subjects: Vec<String> = site
        .db
        .read(|db| {
            db.prepare("SELECT subject FROM event_outbox WHERE kind = 'member_joined' ORDER BY id")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .await
        .unwrap();
    assert!(subjects.contains(&"Robin".to_string()) && subjects.contains(&"Blake".to_string()));
}
