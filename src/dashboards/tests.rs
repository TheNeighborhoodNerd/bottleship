#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;
use crate::auth::Rank;

fn tile(access: TileAccess) -> Tile {
    Tile {
        machine_id: None,
        machine: None,
        id: TileId::new(1),
        kind: TileKind::Note,
        title: "Hi".to_string(),
        address: String::new(),
        home_address: String::new(),
        address_here: String::new(),
        body: String::new(),
        width: 1,
        height: 1,
        access,
        up: None,
        widget: None,
        icon: None,
        options: serde_json::Map::new(),
        bookmarks: Vec::new(),
        reads: Vec::new(),
        local: None,
    }
}

fn dashboard(access: Access, home_only: bool) -> Dashboard {
    Dashboard {
        id: DashboardId::new(1),
        name: "Family".to_string(),
        access,
        home_only,
        tiles: Vec::new(),
    }
}

fn member(rank: Rank) -> Viewer {
    Viewer::Member {
        rank,
        groups: Vec::new(),
    }
}

#[test]
fn only_web_addresses_are_taken() {
    assert_eq!(
        check_address(" https://jellyfin.lan:8096/web "),
        Ok("https://jellyfin.lan:8096/web".to_string())
    );
    assert!(check_address("http://192.168.1.5").is_ok());
    for bad in [
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/html,hi",
        "jellyfin.lan",
        "https://",
        "https:///path",
        "https://user@evil.example",
        "https://a b",
        "https://a\nb",
        // No machine, or a port that can't exist: such a tile would
        // show "Down" for ever with nothing saying why.
        "http://:80",
        "http://host:99999",
        "http://host:port",
        "https://[]:443",
    ] {
        assert!(check_address(bad).is_err(), "{bad:?}");
    }
    assert_eq!(check_address(""), Err(TileRefused::AddressMissing));
}

#[test]
fn a_tile_form_reports_every_problem_and_is_tidied() {
    let form = TileForm {
        kind: TileKind::App,
        title: "  ".to_string(),
        address: "ftp://x".to_string(),
        body: "ignored".to_string(),
        width: 9,
        height: 0,
        access: TileAccess::Same,
        widget: None,
        machine: None,
    };
    assert_eq!(
        check_tile(&form),
        Err(vec![TileRefused::TitleMissing, TileRefused::AddressNotWeb])
    );
    let good = TileForm {
        title: " Jellyfin ".to_string(),
        address: "http://jellyfin.lan".to_string(),
        access: TileAccess::Narrower(Access::Everyone),
        ..form
    };
    let tidy = check_tile(&good).unwrap();
    assert_eq!(tidy.title, "Jellyfin");
    assert_eq!((tidy.width, tidy.height), (MAX_WIDTH, 1));
    // Only notes keep words, and an app its one-line description (#528);
    // "everyone" on a tile means "same".
    assert_eq!(tidy.body, "ignored");
    assert_eq!(tidy.access, TileAccess::Same);
    let link = TileForm {
        kind: TileKind::Link,
        ..good.clone()
    };
    assert_eq!(check_tile(&link).unwrap().body, "");
}

/// #528: a description is one line of plain words, cut to what a tile keeps,
/// and HTML in it stays words (the page escapes it).
#[test]
fn an_apps_description_is_one_line_and_cut() {
    let long = "word ".repeat(100);
    let form = TileForm {
        kind: TileKind::App,
        title: "Jellyfin".to_string(),
        address: "http://jellyfin.lan".to_string(),
        body: format!("  Films\n and   <b>shows</b>\r\n{long}"),
        width: 1,
        height: 1,
        access: TileAccess::Same,
        widget: None,
        machine: None,
    };
    let tidy = check_tile(&form).unwrap();
    assert!(tidy.body.starts_with("Films and <b>shows</b> word"));
    assert!(!tidy.body.contains('\n'));
    assert_eq!(tidy.body.chars().count(), MAX_DESCRIPTION_CHARS);
}

#[test]
fn a_home_only_dashboard_hides_even_from_admins_away_from_home() {
    let board = dashboard(Access::SignedIn, true);
    assert!(!may_see_dashboard(&board, &Viewer::Admin, false));
    assert!(may_see_dashboard(&board, &Viewer::Admin, true));
    assert!(may_see_dashboard(&board, &member(Rank::User), true));
    assert!(!may_see_dashboard(&board, &Viewer::Anonymous, true));
}

#[test]
fn a_tile_can_narrow_but_never_widen_its_dashboard() {
    let board = dashboard(Access::Admins, false);
    // Even an "everyone" tile on an admins-only dashboard stays hidden,
    // because the dashboard is checked first.
    assert!(!may_see_dashboard(&board, &member(Rank::SuperUser), false));
    let narrow = tile(TileAccess::Narrower(Access::RankAndAbove(Rank::PowerUser)));
    assert!(!may_see_tile(&narrow, &member(Rank::User)));
    assert!(may_see_tile(&narrow, &member(Rank::PowerUser)));
    assert!(may_see_tile(&tile(TileAccess::Same), &Viewer::Anonymous));
    assert!(!may_see_tile(
        &tile(TileAccess::Narrower(Access::Admins)),
        &member(Rank::SuperUser)
    ));
}

#[test]
fn api_keys_are_plain_and_pihole_passwords_may_have_spaces() {
    assert!(secret_fits(
        Service::from_key("sonarr").as_ref(),
        "d722ed44963a4b48acae7034e5e1beff"
    ));
    for bad in ["has space", "quote\"d", "back\\slash", "line\nbreak"] {
        assert!(
            !secret_fits(Service::from_key("jellyfin").as_ref(), bad),
            "{bad}"
        );
    }
    assert!(secret_fits(
        Service::from_key("pihole").as_ref(),
        "correct horse \"battery\""
    ));
    assert!(!secret_fits(
        Service::from_key("pihole").as_ref(),
        "line\nbreak"
    ));
    assert!(!secret_fits(
        Service::from_key("pihole").as_ref(),
        &"x".repeat(MAX_SECRET_BYTES + 1)
    ));
}

#[test]
fn the_tile_form_takes_a_place_as_maps_copy_it() {
    let weather = Service::from_key("weather");
    for good in ["52.52003, 13.40495", "52.5,13.4", " 40.7 , -74.0 , F "] {
        assert!(secret_fits(weather.as_ref(), good.trim()), "{good}");
    }
    for bad in ["Berlin", "52.5", "91,0", "52.5,13.4,K"] {
        assert!(!secret_fits(weather.as_ref(), bad), "{bad}");
    }
    let mut refused = Vec::new();
    let form = WidgetForm {
        service: weather,
        fetch_from: "https://api.open-meteo.com".into(),
        secret: SecretChange::Set("52.52003, 13.40495".into()),
        connection: None,
    };
    check_widget(Some(&form), &mut refused);
    assert!(refused.is_empty(), "{refused:?}");
    // Rounded where it is kept, as from the connection form.
    assert_eq!(
        crate::integrations::place_kept("52.52003, 13.40495").as_deref(),
        Some("52.5,13.4")
    );
}

// ----- the import's batch save (#296) ----------------------------------------

use crate::auth::{AdminSession, Auth, LoginOutcome, SecretKey, Session};

const AT: i64 = 1_800_000_000;

fn here() -> IpAddr {
    "192.168.1.20".parse().unwrap()
}

/// An empty Bottleship, its admin and its dashboards.
async fn store() -> (Dashboards, AdminSession, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let config = crate::config::Config::with_data_dir(folder.path().to_path_buf());
    let db = crate::db::open(&config).await.unwrap();
    let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
    auth.create_first_admin("Sam", "correct horse battery", AT)
        .await
        .unwrap();
    let LoginOutcome::LoggedIn(done) = auth
        .start_login("Sam", "correct horse battery", here(), AT)
        .await
        .unwrap()
    else {
        panic!("expected to be signed in");
    };
    let Session::Admin(admin) = done.session else {
        panic!("expected an admin");
    };
    (Dashboards::new(db, auth.widget_sealer()), admin, folder)
}

async fn count(store: &Dashboards, sql: &'static str) -> i64 {
    store
        .read(move |db| db.query_row(sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

fn form(kind: TileKind, title: &str, address: &str) -> TileForm {
    TileForm {
        kind,
        title: title.to_string(),
        address: address.to_string(),
        body: String::new(),
        width: 1,
        height: 1,
        access: TileAccess::Same,
        widget: None,
        machine: None,
    }
}

fn app(title: &str, address: &str) -> TileForm {
    form(TileKind::App, title, address)
}

/// A form vetted after looking its own places up (numbers and notes only
/// here, so nothing asks a name server).
async fn checked(form: &TileForm) -> Vetted {
    let looked = check::look_up_all(places_to_look_up(form)).await;
    vetted(form, &looked).unwrap()
}

async fn import_tile(heading: Option<&str>, title: &str) -> ImportTile {
    let heading = match heading {
        Some(words) => Some(checked(&form(TileKind::Heading, words, "")).await),
        None => None,
    };
    ImportTile {
        heading,
        tile: checked(&app(title, "http://192.168.1.5")).await,
        icon: None,
        letter: false,
    }
}

#[tokio::test]
async fn vetted_refuses_a_forbidden_address_and_lets_a_not_in_time_one_through() {
    let metadata = app("Cloud", "http://169.254.169.254/");
    let looked = check::look_up_all(places_to_look_up(&metadata)).await;
    assert_eq!(
        vetted(&metadata, &looked).unwrap_err(),
        [TileRefused::AddressForbidden]
    );
    let mut widget = form(TileKind::Widget, "Films", "");
    widget.widget = Some(WidgetForm {
        service: Service::from_key("jellyfin"),
        fetch_from: "http://169.254.169.254".to_string(),
        secret: SecretChange::Keep,
        connection: None,
    });
    let looked = check::look_up_all(places_to_look_up(&widget)).await;
    assert_eq!(
        vetted(&widget, &looked).unwrap_err(),
        [TileRefused::FetchFromForbidden]
    );
    let named = app("NAS", "http://nas.lan");
    let looked = check::look_up_all_unanswered(places_to_look_up(&named)).await;
    assert!(vetted(&named, &looked).unwrap().unchecked());
    assert!(!checked(&app("NAS", "http://192.168.1.5")).await.unchecked());
}

#[tokio::test]
async fn vetted_never_lets_a_protected_port_or_older_number_through_unchecked() {
    for address in [
        "http://proxy.lan:2019",
        "http://0xa9fea9fe/",
        "http://127.1:8096",
        "http://2130706433",
        "http://169.254.169.254./",
    ] {
        let tile = app("Sly", address);
        let looked = check::look_up_all_unanswered(places_to_look_up(&tile)).await;
        assert_eq!(
            vetted(&tile, &looked).unwrap_err(),
            [TileRefused::AddressForbidden],
            "{address}"
        );
    }
}

#[tokio::test]
async fn vetted_refuses_an_address_that_was_never_looked_up() {
    let nothing = check::look_up_all(Vec::new()).await;
    let one = app("NAS", "http://192.168.1.5");
    assert_eq!(
        vetted(&one, &nothing).unwrap_err(),
        [TileRefused::NotLookedUp]
    );
    // The same machine on another port is another place.
    let looked = check::look_up_all(places_to_look_up(&one)).await;
    let other = app("NAS", "http://192.168.1.5:8096");
    assert_eq!(
        vetted(&other, &looked).unwrap_err(),
        [TileRefused::NotLookedUp]
    );
    // A note leads nowhere.
    assert!(vetted(&form(TileKind::Note, "Media", ""), &nothing).is_ok());
}

#[test]
fn the_places_to_look_up_are_those_of_the_checked_tile() {
    assert_eq!(
        places_to_look_up(&app(" NAS ", "  HTTP://NAS.LAN:8096/web  ")),
        [("nas.lan".to_string(), 8096)]
    );
    // A tile that won't be saved, and one Bottleship never connects to for.
    assert!(places_to_look_up(&app("", "http://nas.lan")).is_empty());
    assert!(places_to_look_up(&form(TileKind::Link, "Wiki", "http://wiki.lan")).is_empty());
}

#[tokio::test]
async fn vetted_applies_the_tile_checks() {
    let nothing = check::look_up_all(Vec::new()).await;
    assert_eq!(
        vetted(&app(" ", "javascript:alert(1)"), &nothing).unwrap_err(),
        [TileRefused::TitleMissing, TileRefused::AddressNotWeb]
    );
}

#[tokio::test]
async fn import_tiles_puts_headings_only_above_added_tiles() {
    let (store, admin, _folder) = store().await;
    let tiles = vec![
        import_tile(Some("Media"), "Jellyfin").await,
        import_tile(Some("Media"), "Plex").await,
        // Without a heading: above every heading, not under "Media".
        import_tile(None, "Router").await,
        import_tile(Some("Tools"), "Wiki").await,
    ];
    let made = store
        .import_tiles(
            &admin,
            ImportInto::New("From Homepage".to_string()),
            tiles,
            here(),
            AT,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(made.added, 4);
    let (id, name) = made.dashboard.unwrap();
    assert_eq!(name, "From Homepage");
    let board = store.get(&admin, id).await.unwrap().unwrap();
    let titles: Vec<&str> = board.tiles.iter().map(|tile| tile.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Router", "Media", "Jellyfin", "Plex", "Tools", "Wiki"]
    );
    // As adding them by hand: each on the board, with its app and in Activity.
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM tiles WHERE board_app_id IS NOT NULL"
        )
        .await,
        4
    );
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM activity WHERE after LIKE 'added a tile: %'"
        )
        .await,
        6
    );
}

/// Where a tile sits on the board's Base layout: its column, row, width, height.
async fn base_place(store: &Dashboards, title: &str, what: &str) -> i64 {
    let sql = format!(
        "SELECT p.{what} FROM board_item_places p
           JOIN tiles t ON t.id = p.tile_id JOIN board_layouts l ON l.id = p.layout_id
          WHERE l.role = 'base' AND t.title = '{title}'"
    );
    store
        .read(move |db| db.query_row(&sql, [], |row| row.get(0)))
        .await
        .unwrap()
}

/// #527: a group's heading is the whole row, one cell tall, in every layout,
/// and each group's tiles stay under their own heading, in the file's order,
/// even where the group before left cells free in its last row.
#[tokio::test]
async fn a_heading_spans_the_row_and_each_group_stays_under_its_own() {
    let (store, admin, _folder) = store().await;
    let mut tiles = Vec::new();
    for name in ["A1", "A2", "A3", "A4", "A5", "A6"] {
        tiles.push(import_tile(Some("Media"), name).await);
    }
    for name in ["Wiki", "Notes"] {
        tiles.push(import_tile(Some("Tools"), name).await);
    }
    let made = store
        .import_tiles(
            &admin,
            ImportInto::New("Home".to_string()),
            tiles,
            here(),
            AT,
        )
        .await
        .unwrap()
        .unwrap();
    let (id, _) = made.dashboard.unwrap();
    let board = store.get(&admin, id).await.unwrap().unwrap();
    assert!(
        board
            .tiles
            .iter()
            .filter(|t| t.kind == TileKind::Heading)
            .count()
            == 2
    );
    // The whole row in Base (20 cells) and in Mobile (3), one cell tall.
    for (role, columns) in [("base", crate::boards::BASE_COLUMNS), ("mobile", 3)] {
        let sql = format!(
            "SELECT COUNT(*) FROM board_item_places p
               JOIN tiles t ON t.id = p.tile_id JOIN board_layouts l ON l.id = p.layout_id
              WHERE l.role = '{role}' AND t.kind = 'heading' AND p.x = 0 AND p.w = {columns} AND p.h = 1"
        );
        let wide: i64 = store
            .read(move |db| db.query_row(&sql, [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(wide, 2, "{role}");
    }
    let (media, tools) = (
        base_place(&store, "Media", "y").await,
        base_place(&store, "Tools", "y").await,
    );
    // Media's six tiles are all under Media and above Tools' heading.
    for name in ["A1", "A2", "A3", "A4", "A5", "A6"] {
        let y = base_place(&store, name, "y").await;
        assert!(
            y > media && y < tools,
            "{name} at {y}, Media {media}, Tools {tools}"
        );
    }
    // Apps are square, as Homarr's, and one cell on a phone.
    assert_eq!(base_place(&store, "A1", "w").await, 2);
    assert_eq!(base_place(&store, "A1", "h").await, 2);
    let small: i64 = store
        .read(|db| {
            db.query_row(
                "SELECT COUNT(*) FROM board_item_places p
                   JOIN tiles t ON t.id = p.tile_id JOIN board_layouts l ON l.id = p.layout_id
                  WHERE l.role = 'mobile' AND t.kind = 'app' AND p.w = 1 AND p.h = 1",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(small, 8);
    // Tools' tiles are under Tools' heading, not in the gap left above it.
    for name in ["Wiki", "Notes"] {
        assert!(base_place(&store, name, "y").await > tools, "{name}");
    }
}

#[tokio::test]
async fn import_tiles_gives_an_app_its_kept_icon_and_leaves_an_unkept_one_off() {
    let (store, admin, _folder) = store().await;
    store
        .run(|db| {
            db.execute(
                "INSERT INTO icons (source, slug, content_type, data, added_at)
                 VALUES ('selfhst', 'sonarr', 'image/webp', x'00', 1)",
                (),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut with = import_tile(None, "Sonarr").await;
    with.icon = Some("selfhst:sonarr".to_string());
    // An icon that isn't kept is not given, and does not stop the import.
    let mut without = import_tile(None, "Radarr").await;
    without.icon = Some("selfhst:radarr".to_string());
    let none = import_tile(None, "Plex").await;
    store
        .import_tiles(
            &admin,
            ImportInto::New("From Homepage".to_string()),
            vec![with, without, none],
            here(),
            AT,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM tiles WHERE icon = 'selfhst:sonarr' AND title = 'Sonarr'"
        )
        .await,
        1
    );
    assert_eq!(
        count(&store, "SELECT COUNT(*) FROM tiles WHERE icon IS NOT NULL").await,
        1
    );
}

#[tokio::test]
async fn import_tiles_makes_no_new_dashboard_when_nothing_goes_in() {
    let (store, admin, _folder) = store().await;
    let made = store
        .import_tiles(
            &admin,
            ImportInto::New("From Homepage".to_string()),
            Vec::new(),
            here(),
            AT,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!((made.dashboard, made.added), (None, 0));
    assert_eq!(count(&store, "SELECT COUNT(*) FROM dashboards").await, 0);
}

#[tokio::test]
async fn import_tiles_into_a_dashboard_deleted_meanwhile_saves_nothing() {
    let (store, admin, _folder) = store().await;
    let id = store
        .add(&admin, "Mine", here(), AT)
        .await
        .unwrap()
        .unwrap();
    assert!(store.delete(&admin, id, here(), AT).await.unwrap());
    let tiles = vec![import_tile(Some("Media"), "Jellyfin").await];
    let refused = store
        .import_tiles(&admin, ImportInto::Existing(id), tiles, here(), AT)
        .await
        .unwrap();
    assert_eq!(refused.unwrap_err(), ImportRefused::DashboardGone);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM tiles").await, 0);
}

#[tokio::test]
async fn import_tiles_cannot_write_into_another_sites_dashboard() {
    let (store, admin, _folder) = store().await;
    store
        .run(|db| {
            db.execute(
                "INSERT INTO hub_sites (id, name, position, created) VALUES (2, 'Other', 1, 0)",
                [],
            )
        })
        .await
        .unwrap();
    let theirs = store
        .clone()
        .in_site(HubSiteId(2))
        .add(&admin, "Theirs", here(), AT)
        .await
        .unwrap()
        .unwrap();
    let tiles = vec![import_tile(None, "Jellyfin").await];
    let refused = store
        .import_tiles(&admin, ImportInto::Existing(theirs), tiles, here(), AT)
        .await
        .unwrap();
    assert_eq!(refused.unwrap_err(), ImportRefused::DashboardGone);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM tiles").await, 0);
}

#[tokio::test]
async fn import_tiles_takes_only_apps_and_notes() {
    let (store, admin, _folder) = store().await;
    let mut widget = form(TileKind::Widget, "Films", "");
    widget.widget = Some(WidgetForm {
        service: Service::from_key("jellyfin"),
        fetch_from: "http://192.168.1.5:8096".to_string(),
        secret: SecretChange::Set("abc123".to_string()),
        connection: None,
    });
    let mut machine = form(TileKind::Machine, "Server", "");
    machine.machine = Some("m1".to_string());
    let link = form(TileKind::Link, "Wiki", "http://wiki.lan");
    for other in [widget, machine, link] {
        // As a tile, and as a heading.
        for as_heading in [false, true] {
            let mut bad = import_tile(None, "Jellyfin").await;
            if as_heading {
                bad.heading = Some(checked(&other).await);
            } else {
                bad.tile = checked(&other).await;
            }
            let tiles = vec![import_tile(None, "Plex").await, bad];
            let refused = store
                .import_tiles(
                    &admin,
                    ImportInto::New("From Homepage".to_string()),
                    tiles,
                    here(),
                    AT,
                )
                .await
                .unwrap();
            assert_eq!(
                refused.unwrap_err(),
                ImportRefused::NotImportable,
                "{:?}",
                other.kind
            );
        }
    }
    assert_eq!(count(&store, "SELECT COUNT(*) FROM tiles").await, 0);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM dashboards").await, 0);
}

#[tokio::test]
async fn import_tiles_saves_all_or_nothing() {
    let (store, admin, _folder) = store().await;
    store
        .run(|db| {
            db.execute_batch(
                "CREATE TRIGGER break_one BEFORE INSERT ON tiles WHEN NEW.title = 'Breaks'
                 BEGIN SELECT RAISE(ABORT, 'broken on purpose'); END;",
            )
        })
        .await
        .unwrap();
    let tiles = vec![
        import_tile(Some("Media"), "Jellyfin").await,
        import_tile(Some("Media"), "Breaks").await,
    ];
    let failed = store
        .import_tiles(
            &admin,
            ImportInto::New("From Homepage".to_string()),
            tiles,
            here(),
            AT,
        )
        .await;
    assert!(failed.is_err());
    assert_eq!(count(&store, "SELECT COUNT(*) FROM tiles").await, 0);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM dashboards").await, 0);
}

/// Someone on the home network opens an app's home address; someone away
/// never gets it, and only an admin keeps it for the editor.
#[test]
fn the_home_address_is_for_people_at_home_only() {
    let mut app = tile(TileAccess::Same);
    app.address = "https://media.example.org".to_string();
    app.address_here = app.address.clone();
    app.home_address = "http://192.168.1.30:8096".to_string();

    let mut at_home = app.clone();
    for_viewer(&mut at_home, &Viewer::Anonymous, true);
    assert_eq!(at_home.address_here, "http://192.168.1.30:8096");

    let mut away = app.clone();
    for_viewer(&mut away, &Viewer::Anonymous, false);
    assert_eq!(away.address_here, "https://media.example.org");
    assert!(away.home_address.is_empty(), "never sent to an away viewer");

    let mut admin = app.clone();
    for_viewer(&mut admin, &Viewer::Admin, false);
    assert_eq!(admin.address_here, "https://media.example.org");
    assert_eq!(admin.home_address, "http://192.168.1.30:8096");
}

/// A line's link is the app's home address made whole: only an admin gets
/// it, whoever else sees the item (a public board too), from an item's own
/// lines and from the connections it reads.
#[test]
fn a_lines_link_is_for_admins_only() {
    let linked = |path: &str| {
        let mut line =
            crate::widgets::Line::new("Alien", "", None).with_link(Some(path.to_string()));
        line.link = line
            .link
            .map(|path| format!("http://192.168.1.30:7878{path}"));
        line
    };
    let mut app = tile(TileAccess::Same);
    app.reads.push(crate::boards::reads::Read {
        connection: 1,
        address: "http://192.168.1.30:7878".to_string(),
        name: "Radarr".to_string(),
        view: "movies",
        lines: Some(vec![linked("/movie/alien-1979")]),
        problem: None,
        missing: None,
        fetched_at: Some(AT),
    });
    for (viewer, at_home) in [
        (Viewer::Anonymous, true),
        (Viewer::Anonymous, false),
        (member(Rank::SuperUser), true),
    ] {
        let mut shown = app.clone();
        for_viewer(&mut shown, &viewer, at_home);
        let lines = shown.reads[0].lines.as_ref().unwrap();
        assert!(lines[0].link.is_none(), "{viewer:?} got a link");
        assert_eq!(lines[0].main, "Alien", "the rest of the line stays");
    }
    let mut admin = app.clone();
    for_viewer(&mut admin, &Viewer::Admin, false);
    assert_eq!(
        admin.reads[0].lines.as_ref().unwrap()[0].link.as_deref(),
        Some("http://192.168.1.30:7878/movie/alien-1979")
    );
}

const SONARR_AT: &str = "http://192.168.1.5:8989";

/// A Sonarr widget at one address, with a typed key or none, and maybe a
/// picked connection.
fn sonarr(title: &str, key: Option<&str>, connection: Option<i64>) -> TileForm {
    let mut widget = form(TileKind::Widget, title, "");
    widget.widget = Some(WidgetForm {
        service: Service::from_key("sonarr"),
        fetch_from: SONARR_AT.to_string(),
        secret: key.map_or(SecretChange::Keep, |key| SecretChange::Set(key.to_string())),
        connection,
    });
    widget
}

/// The connection a tile reads through.
async fn link_of(store: &Dashboards, tile: TileId) -> Option<i64> {
    store
        .read(move |db| {
            db.query_row(
                "SELECT connection_id FROM widgets WHERE tile_id = ?1",
                [tile.get()],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

/// A connection's sealed key, as stored.
async fn sealed_key(store: &Dashboards, connection: i64) -> Option<Vec<u8>> {
    store
        .read(move |db| {
            db.query_row(
                "SELECT secret FROM app_connections WHERE id = ?1",
                [connection],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

/// One more connection: this app at this address, with no key.
async fn another_connection(store: &Dashboards, kind: &'static str, address: &'static str) -> i64 {
    store
        .run(move |db| {
            db.execute(
                "INSERT INTO app_connections (name, kind, address, created_at)
                 VALUES (?1 || ' ' || ?2 || ' ' || (SELECT COUNT(*) FROM app_connections), ?1, ?2, 0)",
                (kind, address),
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
        .unwrap()
}

/// A board with one Sonarr tile that made the first connection, and a
/// second connection for the same app at the same address.
async fn two_connections_at_one_address() -> (
    Dashboards,
    AdminSession,
    tempfile::TempDir,
    DashboardId,
    (i64, i64),
) {
    let (store, admin, folder) = store().await;
    let board = store
        .add(&admin, "Home", here(), AT)
        .await
        .unwrap()
        .unwrap();
    let one = store
        .add_tile(
            &admin,
            board,
            sonarr("One", Some(KEY_ONE), None),
            true,
            here(),
            AT,
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let first = link_of(&store, one).await.unwrap();
    let second = another_connection(&store, "sonarr", SONARR_AT).await;
    assert_ne!(first, second);
    (store, admin, folder, board, (first, second))
}

const KEY_ONE: &str = "d722ed44963a4b48acae7034e5e1beff";
const KEY_TWO: &str = "0123456789abcdef0123456789abcdef";

/// #651: with two connections for one app at one address, a tile reads
/// through the one that was picked, and only that one's key counts.
#[tokio::test]
async fn a_tile_reads_through_the_connection_that_was_picked() {
    let (store, admin, _folder, board, (first, second)) = two_connections_at_one_address().await;
    let first_key = sealed_key(&store, first).await;
    assert!(first_key.is_some());
    let add = |form: TileForm| store.add_tile(&admin, board, form, true, here(), AT);
    // The second has no key, and the first one's doesn't stand in for it.
    let refused = add(sonarr("Two", None, Some(second))).await.unwrap();
    assert_eq!(refused.unwrap_err(), vec![TileRefused::SecretMissing]);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM widgets").await, 1);
    // A typed key with the second picked goes on the second, and the
    // first keeps its own.
    let three = add(sonarr("Three", Some(KEY_TWO), Some(second)))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(link_of(&store, three).await, Some(second));
    assert!(sealed_key(&store, second).await.is_some());
    assert_eq!(sealed_key(&store, first).await, first_key);
    // No key typed: the second one's saved key is used.
    let four = add(sonarr("Four", None, Some(second)))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(link_of(&store, four).await, Some(second));
    // The second is shared now: a typed key is refused for it, as it is
    // for the first, and neither key changes.
    let second_key = sealed_key(&store, second).await;
    let refused = add(sonarr("Five", Some(KEY_ONE), Some(second)))
        .await
        .unwrap();
    assert_eq!(refused.unwrap_err(), vec![TileRefused::SharedConnectionKey]);
    assert_eq!(sealed_key(&store, second).await, second_key);
    // Nothing picked: as before, the first for that app and address.
    let six = add(sonarr("Six", None, None))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(link_of(&store, six).await, Some(first));
    assert_eq!(
        count(&store, "SELECT COUNT(*) FROM app_connections").await,
        2
    );
}

/// #651: a picked connection that is gone, or is another app or another
/// address, is refused; it is never swapped for one that fits, and no new
/// connection is made.
#[tokio::test]
async fn a_picked_connection_that_does_not_fit_is_refused() {
    let (store, admin, _folder, board, _) = two_connections_at_one_address().await;
    let other_app = another_connection(&store, "radarr", SONARR_AT).await;
    let elsewhere = another_connection(&store, "sonarr", "http://192.168.1.6:8989").await;
    for picked in [9999, other_app, elsewhere] {
        for key in [None, Some(KEY_TWO)] {
            let refused = store
                .add_tile(
                    &admin,
                    board,
                    sonarr("Two", key, Some(picked)),
                    true,
                    here(),
                    AT,
                )
                .await
                .unwrap();
            assert_eq!(
                refused.unwrap_err(),
                vec![TileRefused::ConnectionOtherApp],
                "{picked}"
            );
        }
    }
    assert_eq!(count(&store, "SELECT COUNT(*) FROM widgets").await, 1);
    assert_eq!(
        count(&store, "SELECT COUNT(*) FROM app_connections").await,
        4
    );
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM app_connections WHERE secret IS NOT NULL"
        )
        .await,
        1
    );
}

/// #651: an edit that picks nothing leaves the tile on its connection;
/// picking another one is a move, and needs two-factor like any other.
#[tokio::test]
async fn an_edit_moves_a_tile_only_when_another_connection_is_picked() {
    let (store, admin, _folder, board, (first, second)) = two_connections_at_one_address().await;
    let tile = store
        .add_tile(
            &admin,
            board,
            sonarr("Two", Some(KEY_TWO), Some(second)),
            true,
            here(),
            AT,
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    store
        .run(move |db| {
            db.execute(
                "UPDATE widgets SET result = '{}', fetched_at = 1 WHERE tile_id = ?1",
                [tile.get()],
            )
        })
        .await
        .unwrap();
    let news = move |store: &Dashboards| {
        let store = store.clone();
        async move {
            store
                .read(move |db| {
                    db.query_row(
                        "SELECT result FROM widgets WHERE tile_id = ?1",
                        [tile.get()],
                        |row| row.get::<_, Option<String>>(0),
                    )
                })
                .await
                .unwrap()
        }
    };
    // Renamed, nothing picked, password alone: stays where it is.
    let saved = store
        .save_tile(
            &admin,
            tile,
            sonarr("Renamed", None, None),
            false,
            here(),
            AT,
        )
        .await
        .unwrap();
    assert!(saved.is_ok(), "{saved:?}");
    assert_eq!(link_of(&store, tile).await, Some(second));
    // Its own connection picked again changes nothing either.
    let saved = store
        .save_tile(
            &admin,
            tile,
            sonarr("Renamed", None, Some(second)),
            false,
            here(),
            AT,
        )
        .await
        .unwrap();
    assert!(saved.is_ok(), "{saved:?}");
    assert_eq!(link_of(&store, tile).await, Some(second));
    assert!(news(&store).await.is_some());
    // Another one picked: not with a password alone, and not one that
    // doesn't fit.
    let refused = store
        .save_tile(
            &admin,
            tile,
            sonarr("Renamed", None, Some(first)),
            false,
            here(),
            AT,
        )
        .await
        .unwrap();
    assert_eq!(refused.unwrap_err(), vec![TileRefused::WidgetNeedsTwoStep]);
    let refused = store
        .save_tile(
            &admin,
            tile,
            sonarr("Renamed", None, Some(9999)),
            true,
            here(),
            AT,
        )
        .await
        .unwrap();
    assert_eq!(refused.unwrap_err(), vec![TileRefused::ConnectionOtherApp]);
    assert_eq!(link_of(&store, tile).await, Some(second));
    // With two-factor it moves, and the old news goes.
    let saved = store
        .save_tile(
            &admin,
            tile,
            sonarr("Renamed", None, Some(first)),
            true,
            here(),
            AT,
        )
        .await
        .unwrap();
    assert!(saved.is_ok(), "{saved:?}");
    assert_eq!(link_of(&store, tile).await, Some(first));
    assert_eq!(news(&store).await, None);
}
