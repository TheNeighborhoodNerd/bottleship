//! Every address Bottleship answers and what answers it (#138: split out of
//! `web/mod.rs`, unchanged).

use super::*;

pub fn router(state: AppState) -> Router {
    use pages::common::{
        ACCOUNT, ACCOUNT_EMAIL, ADMIN_ACTIVITY, ADMIN_ALERTS_DISMISS, ADMIN_APP, ADMIN_APP_ADD,
        ADMIN_APP_DELETE, ADMIN_APP_ICON, ADMIN_APPS_DELETE_MANY, ADMIN_APPS_MOVE_MANY,
        ADMIN_APPS_ORGANISE, ADMIN_BACKUPS, ADMIN_BACKUPS_DOWNLOAD, ADMIN_BACKUPS_PASSPHRASE,
        ADMIN_BACKUPS_SCHEDULE, ADMIN_CADDY, ADMIN_CADDY_ACCESS_LOG, ADMIN_CADDY_ADMIN_HOME_ONLY,
        ADMIN_CADDY_DOMAIN, ADMIN_CADDY_DOMAIN_TAKE_OVER, ADMIN_CADDY_FORGET_CHECK,
        ADMIN_CADDY_OFFLINE, ADMIN_CADDY_ONLINE, ADMIN_CADDY_OTHER_PROXIES,
        ADMIN_CADDY_OUTSIDE_CHECK, ADMIN_CADDY_OWN_EXTRA, ADMIN_CADDY_SAFETY_HEADERS,
        ADMIN_CADDY_SEND, ADMIN_CADDY_STRICT_LIMITS, ADMIN_CADDY_TUNNEL, ADMIN_CADDY_WRITE_ONLY,
        ADMIN_DASHBOARD, ADMIN_DASHBOARD_DELETE, ADMIN_DASHBOARDS, ADMIN_GROUP_DELETE,
        ADMIN_GROUPS, ADMIN_HOME, ADMIN_INVITES, ADMIN_INVITES_CANCEL, ADMIN_JELLYFIN,
        ADMIN_JELLYFIN_CHECK, ADMIN_JELLYFIN_FORGET, ADMIN_JELLYFIN_IMPORT, ADMIN_LANDING,
        ADMIN_LOOK, ADMIN_LOOK_CSS, ADMIN_LOOK_CSS_REMOVE, ADMIN_MAIL, ADMIN_MAIL_FORGET,
        ADMIN_MAIL_TEST, ADMIN_PAGE, ADMIN_PAGE_DELETE, ADMIN_PAGE_MOVE, ADMIN_PAGE_PICTURE_DELETE,
        ADMIN_PAGES, ADMIN_PLEX_BACK, ADMIN_PLEX_CHECK, ADMIN_PLEX_CONNECT, ADMIN_PLEX_FORGET,
        ADMIN_PLEX_IMPORT, ADMIN_PLEX_SERVER, ADMIN_SETTINGS, ADMIN_SIGN_IN_MESSAGE, ADMIN_SITE,
        ADMIN_SITE_ACCESS, ADMIN_SITE_ADD, ADMIN_SITE_DELETE, ADMIN_SITE_HIDDEN, ADMIN_SITE_MOVE,
        ADMIN_SITE_UPLOAD, ADMIN_SITE_USE_VERSION, ADMIN_SUBDOMAIN_NEW, ADMIN_SUBDOMAINS,
        ADMIN_TILE_ADD, ADMIN_TILE_DELETE, ADMIN_TILE_MOVE, ADMIN_TILE_SAVE, ADMIN_TILE_SIZE,
        ADMIN_TILES_ARRANGE, ADMIN_UNBLOCK, ADMIN_USER_ACCESS, ADMIN_USER_APPS, ADMIN_USER_DELETE,
        ADMIN_USER_EMAIL, ADMIN_USER_NEW, ADMIN_USER_PASSWORD, ADMIN_USERS, CHANGE_PASSWORD,
        DASHBOARD, DASHBOARD_STATUS, DASHBOARDS, EMAIL_CONFIRM, FORGOT, FORGOT_ADMIN, FORGOT_EMAIL,
        HOME, JOIN, JOIN_CODE, PAGE_PICTURE, PAGES, RESET, SETUP, SETUP_RESTORE, SIGN_IN,
        SIGN_IN_CODE, SIGN_IN_JELLYFIN, SIGN_IN_PLEX, SIGN_IN_PLEX_BACK, SIGN_IN_SET_UP, SIGN_OUT,
        SIGN_OUT_EVERYWHERE, SIGN_OUT_ONE, SITE_ENTER, SITES_MENU, TWO_FACTOR_CONFIRM,
        TWO_FACTOR_REMOVE, TWO_FACTOR_START,
    };
    use pages::{
        account, admin, admin_activity, admin_apps, admin_backups, admin_branding, admin_caddy,
        admin_dashboards, admin_groups, admin_landing, admin_look, admin_pages, admin_settings,
        admin_sidebar, admin_sites, admin_users, dashboards, setup, sign_in, site_menu, site_pages,
        two_factor,
    };

    let routes = Routes::new()
        .public_get("/healthz", healthz)
        .public_get(ui::STYLESHEET_PATH, ui::stylesheet)
        .public_get("/static/{*file}", assets::serve)
        .public_get(ui::DASHBOARD_SCRIPT_PATH, ui::dashboard_script)
        .public_get(ui::BOARD_EDIT_SCRIPT_PATH, ui::board_edit_script)
        .public_get(theme::THEME_PATH, theme::theme_stylesheet)
        .public_get(theme::PAGE_THEME_PATH, theme::page_theme_stylesheet)
        .public_get("/home-backdrops/{slot}", page_files::backdrop)
        .public_get(theme::CUSTOM_CSS_PATH, theme::custom_stylesheet)
        .public_get(crate::theme::look::BACKGROUND_PATH, theme::background)
        .public_get("/static/fonts/{file}", theme::font)
        .public_get("/static/plugins/{file}", theme::plugin_stylesheet)
        .public_get("/static/skies/{file}", theme::sky)
        .public_get("/static/previews/{theme}/{file}", theme::preview)
        .public_get("/static/scenes/{file}", theme::scene_art)
        .public_get("/static/art/{file}", theme::live_art)
        .public_get("/static/themes/{key}/{kind}/{file}", theme::downloaded_file)
        .public_get(theme::THEME_OFF_PATH, admin_look::theme_off)
        .public_get(theme::PLUGINS_OFF_PATH, admin_look::theme_off)
        .public_get(theme::THEME_ON_PATH, admin_look::theme_on)
        .public_get(pages::building_blocks::PATH, pages::building_blocks::show)
        // Getting in.
        .public_get("/robots.txt", seo::robots)
        .public_get("/sitemap.xml", seo::sitemap)
        .public_get(ui::FAVICON_PATH, seo::favicon)
        .public_get(crate::auth::identity::PUBLIC_KEY_PATH, seo::user_key)
        .public_get(ui::LOGO_PATH, seo::logo)
        .public_fallback(pages::not_found::show)
        .public_get(HOME, pages::home::front_door)
        .public_get(pages::common::HOME_BUILTIN, pages::home::builtin)
        .public_get(pages::common::PAGE_FILES, super::page_files::files)
        .public_get(pages::common::PAGE_FILES_ROOT, super::page_files::files)
        .public_get(pages::common::SETTINGS, settings_redirect)
        .public_post(pages::view::ACCOUNT_VIEW, pages::view::save)
        .public_get(SETUP, setup::show)
        .public_post(SETUP, setup::submit)
        .public_upload(SETUP_RESTORE, setup::restore)
        .public_get(SIGN_IN, sign_in::show)
        .public_post(SIGN_IN, sign_in::submit)
        .public_post(SIGN_IN_CODE, sign_in::submit_code)
        .public_post(SIGN_IN_JELLYFIN, sign_in::submit_jellyfin)
        .public_post(SIGN_IN_PLEX, pages::plex_login::start)
        .public_get(SIGN_IN_PLEX_BACK, pages::plex_login::back)
        .public_post(pages::common::SIGN_IN_PROVIDER, pages::other_logins::start)
        .public_get(
            pages::common::SIGN_IN_PROVIDER_BACK,
            pages::other_logins::back,
        )
        .public_post(SIGN_IN_SET_UP, sign_in::submit_set_up)
        .public_post(
            pages::common::SIGN_IN_PASSKEY_START,
            passkeys::sign_in_start,
        )
        .public_post(
            pages::common::SIGN_IN_PASSKEY_FINISH,
            passkeys::sign_in_finish,
        )
        .public_post(
            pages::common::SIGN_IN_PASSKEY_ANY_START,
            passkeys::sign_in_any_start,
        )
        .public_post(
            pages::common::SIGN_IN_PASSKEY_ANY_FINISH,
            passkeys::sign_in_any_finish,
        )
        // Signed in.
        .admin_get_with(ADMIN_HOME, admin::show)
        .member_get_with(ACCOUNT, account::show)
        .member_post_with(SIGN_OUT, account::sign_out)
        .member_post_with(SIGN_OUT_ONE, account::sign_out_one)
        .member_post_with(SIGN_OUT_EVERYWHERE, account::sign_out_everywhere)
        .member_post_with(TWO_FACTOR_START, two_factor::start)
        .member_post_with(TWO_FACTOR_CONFIRM, two_factor::confirm)
        .member_post_with(TWO_FACTOR_REMOVE, two_factor::remove)
        .member_post_with(pages::common::ACCOUNT_PASSKEYS_START, passkeys::add_start)
        .member_post_with(pages::common::ACCOUNT_PASSKEYS_FINISH, passkeys::add_finish)
        .member_post_with(
            pages::common::ACCOUNT_PASSKEYS_REMOVE,
            pages::passkeys::remove,
        )
        .member_post_with(
            pages::common::CONFIRM_PASSKEY_START,
            passkeys::confirm_start,
        )
        .member_post_with(
            pages::common::CONFIRM_PASSKEY_FINISH,
            passkeys::confirm_finish,
        )
        .member_post_with(
            pages::common::CONFIRM_PASSKEY_HIGH_RISK,
            passkeys::confirm_high_risk_finish,
        )
        .member_post_with(CHANGE_PASSWORD, account::change_password)
        .member_post_with(pages::common::ACCOUNT_LOOK, account::save_look)
        .member_post_with(pages::common::ACCOUNT_COLOURS, account::save_colours)
        .member_post_with(pages::common::ACCOUNT_MENU, account::save_menu)
        .member_post_with(
            pages::common::ACCOUNT_START_PAGE,
            pages::start_page::save_own,
        )
        .admin_get_with(pages::common::ADMIN_MENU, account::admin_menu)
        .member_post_with(ACCOUNT_EMAIL, account::save_email)
        // What's new after an update (#491).
        .member_get_with(pages::common::WHATS_NEW, pages::whats_new::show)
        .member_post_with(pages::common::WHATS_NEW_SEEN, pages::whats_new::seen)
        .member_post_with(
            pages::common::ACCOUNT_WHATS_NEW,
            pages::whats_new::save_wanted,
        )
        .admin_post_with(
            pages::common::ADMIN_SETTINGS_WHATS_NEW,
            pages::whats_new::save_site,
        )
        .member_post_with(pages::common::ACCOUNT_DATA, pages::own_data::download)
        .member_post_with(pages::common::ACCOUNT_DELETE, pages::own_data::delete)
        .member_post_with(
            pages::common::ACCOUNT_WAYS_PROVIDER,
            pages::other_logins::add_provider,
        )
        .member_post_with(
            pages::common::ACCOUNT_WAYS_JELLYFIN,
            pages::other_logins::add_jellyfin,
        )
        .member_post_with(
            pages::common::ACCOUNT_WAYS_PLEX,
            pages::other_logins::add_plex,
        )
        .member_get_with(
            pages::common::ACCOUNT_WAYS_PLEX_BACK,
            pages::other_logins::plex_back,
        )
        .member_post_with(
            pages::common::ACCOUNT_WAYS_REMOVE,
            pages::other_logins::remove,
        )
        .member_post_with(
            pages::common::ACCOUNT_WAYS_PASSWORD,
            pages::other_logins::set_password,
        )
        .public_get(EMAIL_CONFIRM, pages::email_links::confirm_page)
        .public_post(EMAIL_CONFIRM, pages::email_links::confirm)
        .public_get(FORGOT, pages::forgot::show)
        .public_post(FORGOT_EMAIL, pages::forgot::ask_by_email)
        .public_post(FORGOT_ADMIN, pages::forgot::tell_an_admin)
        .public_get(RESET, pages::forgot::reset_form)
        .public_post(RESET, pages::forgot::reset)
        .admin_post_with(ADMIN_ALERTS_DISMISS, pages::admin::dismiss_alert)
        .admin_get_with(ADMIN_USER_EMAIL, admin_users::email_form)
        .admin_get_with(pages::common::ADMIN_USER_PLACES, pages::places::of_one)
        .member_get_with(pages::common::ACCOUNT_PLACES, pages::places::mine)
        .admin_post_with(ADMIN_USER_EMAIL, admin_users::save_email)
        .admin_get_with(ADMIN_USER_ACCESS, admin_users::access_form)
        .admin_post_with(ADMIN_USER_ACCESS, admin_users::save_access)
        .admin_get_with(ADMIN_USER_APPS, admin_users::app_remove_confirm)
        .two_step_admin_post_with(ADMIN_USER_APPS, admin_users::app_save)
        // The websites menu: anyone may open these addresses, and the access
        // check decides what each visitor is shown or let into.
        .public_get(SITES_MENU, site_menu::show)
        .public_get(SITE_ENTER, site_menu::enter)
        .public_get(pages::common::HUB_SITE_ENTER, hub_pass::enter)
        // Dashboards: the access check decides what each visitor sees.
        .public_get(DASHBOARDS, dashboards::list)
        .public_get(DASHBOARD, dashboards::show)
        .member_post_with(pages::common::DASHBOARD_HOME, dashboards::make_home)
        .public_get(DASHBOARD_STATUS, dashboards::status)
        .public_get(pages::common::DASHBOARD_CSS, dashboards::board_css)
        .public_get(pages::common::TILE_ICON, dashboards::tile_icon)
        .public_get(pages::common::LINE_PICTURE, dashboards::line_picture)
        // Template pages, the same way.
        .public_get(PAGES, site_pages::index)
        .public_get("/p/{slug}", site_pages::show)
        .public_get(pages::common::PRIVACY, pages::privacy::show)
        .member_post_with(pages::common::PRIVACY_OK, pages::privacy::ok)
        .member_post_with(pages::common::PRIVACY_CHOICE, pages::privacy::choice)
        .admin_post_with(pages::common::PRIVACY_ADMIN, pages::privacy::save)
        .admin_post_with(pages::common::PRIVACY_APP, pages::privacy::mark)
        // Messages may be up to 5,000 characters in any script, so more than
        // the usual form limit (review, 2026-11-18).
        .public_post_limited(pages::common::CONTACT, site_pages::contact, 64 * 1024)
        // Bottleship's API for programs (step 35).
        .script_route("/api/v1/me", axum::routing::get(pages::api_v1::me))
        .script_route(
            "/api/v1/collections/{slug}/rows",
            axum::routing::get(pages::api_v1::rows).post(pages::api_v1::add_row),
        )
        .script_route(
            "/api/v1/collections/{slug}/rows/{id}",
            axum::routing::put(pages::api_v1::change_row).delete(pages::api_v1::delete_row),
        )
        .script_route(
            "/api/v1/connections/{id}/read",
            axum::routing::get(pages::api_v1::read_connection),
        )
        // Scripts with an admin token, and Git webhooks (step 34).
        .public_post_unlimited("/api/sites/{address}/upload", pages::api_sites::upload)
        .public_post_limited(
            "/hooks/git/{site}",
            pages::admin_site_git::hook,
            crate::gitpublish::MAX_HOOK_BYTES,
        )
        // Containers C4: a stack's Git host says there's a new version.
        .public_post_limited(
            pages::common::STACK_HOOK,
            pages::admin_stack_git::hook,
            crate::gitpublish::MAX_HOOK_BYTES,
        )
        .public_get(PAGE_PICTURE, site_pages::picture)
        // The admin backend.
        .admin_get_with(ADMIN_USERS, admin_users::list)
        .admin_get_with(ADMIN_USER_NEW, admin_users::new_form)
        .admin_post_with(ADMIN_USER_NEW, admin_users::create)
        .admin_post_with(ADMIN_USERS, admin_users::save_row)
        .admin_get_with(ADMIN_USER_DELETE, admin_users::confirm_delete)
        .admin_post_with(ADMIN_USER_DELETE, admin_users::delete)
        .admin_get_with(ADMIN_USER_PASSWORD, admin_users::confirm_new_password)
        .admin_post_with(ADMIN_USER_PASSWORD, admin_users::new_password)
        .admin_get_with(ADMIN_INVITES, pages::admin_invites::show)
        .admin_get_with(pages::common::ADMIN_JOIN_PAGES, pages::admin_welcome::show)
        .admin_post_with(pages::common::ADMIN_JOIN_PAGES, pages::admin_welcome::save)
        .admin_get_with(
            pages::common::ADMIN_JOIN_PAGES_PREVIEW,
            pages::admin_welcome::preview,
        )
        .admin_get_with(
            pages::common::ADMIN_JOIN_PAGES_EXPORT,
            pages::admin_welcome::export,
        )
        .admin_get_with(
            pages::common::ADMIN_WELCOME,
            pages::admin_welcome::old_address,
        )
        .admin_post_with(pages::common::ADMIN_WELCOME, pages::admin_welcome::save)
        .member_get_with(pages::common::WELCOME, pages::welcome::show)
        .admin_post_with(ADMIN_INVITES, pages::admin_invites::make)
        .admin_post_with(ADMIN_INVITES_CANCEL, pages::admin_invites::cancel)
        .public_get(JOIN, pages::join::show)
        .public_post(JOIN, pages::join::submit)
        .public_post(JOIN_CODE, pages::join::submit_code)
        .admin_get_with(ADMIN_GROUPS, admin_groups::list)
        .admin_get_with(
            pages::common::ADMIN_PAGE_ACCESS,
            pages::admin_page_access::show,
        )
        .admin_post_with(
            pages::common::ADMIN_PAGE_ACCESS,
            pages::admin_page_access::save,
        )
        .admin_post_with(ADMIN_GROUPS, admin_groups::create)
        .admin_post_with(
            pages::common::ADMIN_GROUP_START_PAGE,
            pages::start_page::save_group,
        )
        .admin_get_with(ADMIN_GROUP_DELETE, admin_groups::confirm_delete)
        .admin_post_with(ADMIN_GROUP_DELETE, admin_groups::delete)
        .admin_get_with(ADMIN_SETTINGS, admin_settings::show)
        .admin_post_with(ADMIN_SETTINGS, admin_settings::save)
        .admin_post_with(ADMIN_SIGN_IN_MESSAGE, admin_settings::save_sign_in_message)
        .admin_upload_with(
            pages::common::ADMIN_SETTINGS_LOGO,
            admin_branding::save_logo,
            LOGO_REQUEST_BYTES,
        )
        .admin_post_with(
            pages::common::ADMIN_SETTINGS_LOGO_REMOVE,
            admin_branding::remove_logo,
        )
        .admin_post_with(
            pages::common::ADMIN_SETTINGS_ICONS,
            admin_settings::save_icon_downloads,
        )
        // Branding (step 24): name, tagline, icon, wide logo.
        .admin_get_with(pages::common::ADMIN_BRANDING, admin_branding::show)
        .admin_post_with(pages::common::ADMIN_BRANDING, admin_branding::save)
        .admin_upload_with(
            pages::common::ADMIN_BRANDING_ICON,
            admin_branding::save_icon,
            LOGO_REQUEST_BYTES,
        )
        .admin_post_with(
            pages::common::ADMIN_BRANDING_ICON_REMOVE,
            admin_branding::remove_icon,
        )
        // The sidebar editor and icon picker (step 24).
        .admin_get_with(pages::common::ADMIN_SIDEBAR, admin_sidebar::show)
        .admin_post_with(pages::common::ADMIN_SIDEBAR_SAVE, admin_sidebar::save)
        .admin_post_with(pages::common::ADMIN_SIDEBAR_MOVE, admin_sidebar::move_row)
        .admin_post_with(pages::common::ADMIN_SIDEBAR_LINK, admin_sidebar::add_link)
        .admin_post_with(
            pages::common::ADMIN_SIDEBAR_LINK_DELETE,
            admin_sidebar::delete_link,
        )
        .admin_get_with(pages::common::ADMIN_SIDEBAR_ICON, admin_sidebar::picker)
        .admin_post_with(pages::common::ADMIN_SIDEBAR_ICON_PICK, admin_sidebar::pick)
        .admin_upload_with(
            pages::common::ADMIN_SIDEBAR_ICON_UPLOAD,
            admin_sidebar::upload,
            LOGO_REQUEST_BYTES,
        )
        .admin_post_with(
            pages::common::ADMIN_SIDEBAR_ICON_ADDRESS,
            admin_sidebar::address,
        )
        .admin_post_with(
            pages::common::ADMIN_SIDEBAR_ICON_WEBSITE,
            admin_sidebar::website,
        )
        .admin_get_with("/admin/icon-preview/{name}", admin_sidebar::preview)
        .member_get_with("/icon/{source}/{key}", admin_sidebar::serve)
        .admin_post_with(
            pages::common::ADMIN_SETTINGS_NOT_FOUND,
            admin_pages::save_not_found,
        )
        .admin_post_with(
            pages::common::ADMIN_SETTINGS_UPDATES,
            admin_settings::save_updates,
        )
        .admin_post_with(
            pages::common::ADMIN_SETTINGS_UPDATES_CHECK,
            admin_settings::check_updates,
        )
        .admin_post_with(
            pages::common::ADMIN_UPDATES_HIDE,
            admin_settings::hide_update,
        )
        // Running the site (step 22): banners, maintenance, visitor counts.
        .admin_get_with(
            pages::common::ADMIN_ANNOUNCEMENTS,
            pages::admin_announcements::show,
        )
        .admin_post_with(
            pages::common::ADMIN_ANNOUNCEMENTS,
            pages::admin_announcements::add,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_ANNOUNCEMENTS_MASTODON,
            pages::admin_announcements::mastodon,
        )
        .admin_post_with(
            pages::common::ADMIN_ANNOUNCEMENTS_END,
            pages::admin_announcements::end,
        )
        .admin_post_with(
            pages::common::ADMIN_ANNOUNCEMENTS_DELETE,
            pages::admin_announcements::delete,
        )
        .admin_get_with(
            pages::common::ADMIN_MAINTENANCE,
            pages::admin_maintenance::show,
        )
        .admin_post_with(
            pages::common::ADMIN_MAINTENANCE,
            pages::admin_maintenance::switch_on,
        )
        .admin_post_with(
            pages::common::ADMIN_MAINTENANCE_SITE,
            pages::admin_maintenance::switch_on_site,
        )
        .admin_post_with(
            pages::common::ADMIN_MAINTENANCE_OFF,
            pages::admin_maintenance::switch_off,
        )
        .admin_get_with(pages::common::ADMIN_VISITS, pages::admin_visits::show)
        .admin_post_with(
            pages::common::ADMIN_VISITS_FUNNELS,
            pages::visit_funnels::save,
        )
        .public_get("/go/{name}", pages::visit_funnels::go)
        .admin_get_with(pages::common::ADMIN_MAP, pages::admin_map::show)
        .admin_get_with(
            pages::common::ADMIN_MAP_PLAYING,
            pages::map_streams::playing,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MAP_STREAMS,
            pages::map_streams::switch_on,
        )
        .two_step_admin_post_with(pages::common::ADMIN_MAP_HOME, pages::map_streams::save_home)
        .admin_get_with(ADMIN_DASHBOARDS, admin_dashboards::list)
        .admin_get_with(
            pages::common::ADMIN_BOARD_APPS,
            pages::admin_board_apps::show,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_APPS,
            pages::admin_board_apps::save,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_APPS_DELETE,
            pages::admin_board_apps::delete,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_APPS_TEST,
            pages::admin_board_apps::test,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_APPS_ICON,
            pages::admin_board_apps::get_icon,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_EDIT,
            pages::admin_board_edit::edit,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_CARD,
            pages::admin_board_card::show,
        )
        .admin_get_with(
            pages::common::ADMIN_BOARD_ITEM,
            pages::admin_board_item::show,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_ITEM,
            pages::admin_board_item::save,
        )
        .public_get(pages::common::SEARCH, pages::search::show)
        .public_get(pages::common::SEARCH_JSON, pages::search::answers)
        .admin_get_with(pages::common::ADMIN_SEARCH, pages::admin_search::show)
        .admin_post_with(pages::common::ADMIN_SEARCH, pages::admin_search::save)
        .admin_post_with(
            pages::common::ADMIN_SEARCH_DELETE,
            pages::admin_search::delete,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_TASK,
            pages::admin_board_item::tick,
        )
        .public_get(pages::common::DASHBOARD_PICTURE, dashboards::board_picture)
        .admin_upload_with(
            pages::common::ADMIN_BOARD_PICTURE,
            pages::admin_board_settings::save_picture,
            crate::boards::pictures::MAX_BYTES + 16 * 1024,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_PICTURE_REMOVE,
            pages::admin_board_settings::remove_picture,
        )
        .admin_get_with(
            pages::common::ADMIN_BOARD_SETTINGS,
            pages::admin_board_settings::show,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_SETTINGS,
            pages::admin_board_settings::save,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_COLUMNS,
            pages::admin_board_settings::save_columns,
        )
        .admin_get_with(
            pages::common::ADMIN_BOARD_REMOVE,
            pages::admin_board_edit::confirm_remove,
        )
        // Settings → Server → Import (#481); the old address still answers.
        .admin_get_with(pages::common::ADMIN_IMPORT, pages::admin_homepage::show)
        // An app's own file, from the host it runs on.
        .two_step_admin_post_with(
            pages::common::ADMIN_IMPORT_HOST,
            pages::admin_import_host::bring,
        )
        // A file an import knows by name, from the folder a host gave for it.
        .two_step_admin_get_with(
            pages::common::ADMIN_IMPORT_KNOWN,
            pages::admin_import_known::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_IMPORT_KNOWN,
            pages::admin_import_known::bring,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_IMPORT_TRAEFIK,
            pages::admin_import_caddy::traefik,
        )
        // A Caddyfile's sites.
        .two_step_admin_upload_with(
            pages::common::ADMIN_IMPORT_CADDY,
            pages::admin_import_caddy::upload,
            pages::admin_import_caddy::UPLOAD,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_IMPORT_CADDY_HERE,
            pages::admin_import_caddy::here,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_IMPORT_CADDY_TEXT,
            pages::admin_import_caddy::text,
            pages::admin_import_caddy::TEXT_FORM,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_IMPORT_CADDY_TICK,
            pages::admin_import_caddy::tick,
            pages::admin_import_caddy::LIST_FORM,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_IMPORT_CADDY_CONFIRM,
            pages::admin_import_caddy::confirm,
            pages::admin_import_caddy::LIST_FORM,
        )
        // Its parts for stacks, container alerts and device names.
        .two_step_admin_upload_with(
            pages::common::ADMIN_IMPORT_STACKS,
            pages::admin_imports::stacks,
            pages::admin_imports::STACKS_UPLOAD,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_IMPORT_STACKS_OPEN,
            pages::admin_imports::stacks_open,
            pages::admin_stack_edit::EDIT_FORM_BYTES,
        )
        .two_step_admin_upload_with(
            pages::common::ADMIN_IMPORT_ALERTS,
            pages::admin_imports::alerts,
            pages::admin_imports::ALERTS_UPLOAD,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_IMPORT_ALERTS_CONFIRM,
            pages::admin_imports::alerts_confirm,
            pages::admin_imports::ALERTS_FORM,
        )
        .admin_upload_with(
            pages::common::ADMIN_IMPORT_DEVICES,
            pages::admin_imports::devices,
            pages::admin_imports::DEVICES_UPLOAD,
        )
        .admin_post_with(
            pages::common::ADMIN_IMPORT_DEVICES_CONFIRM,
            pages::admin_imports::devices_confirm,
        )
        .admin_upload_with(
            pages::common::ADMIN_IMPORT_HOMELABLE,
            pages::admin_imports::homelable,
            pages::admin_imports::HOMELABLE_UPLOAD,
        )
        .admin_upload_with(
            pages::common::ADMIN_IMPORT_HOMELABLE_CONFIRM,
            pages::admin_imports::homelable_confirm,
            crate::imports::homelable::MAX_CONFIRM_BYTES,
        )
        // Beszel's setup.
        .two_step_admin_upload_with(
            pages::common::ADMIN_IMPORT_BESZEL,
            pages::admin_import_beszel::upload,
            pages::admin_import_beszel::UPLOAD,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_IMPORT_BESZEL_CONFIRM,
            pages::admin_import_beszel::confirm,
            pages::admin_import_beszel::LIST_FORM,
        )
        // Import from Homepage, Homarr or Organizr (steps 42, 45f).
        .admin_get_with(
            pages::common::ADMIN_HOMEPAGE_IMPORT,
            pages::admin_homepage::show,
        )
        .admin_upload_with(
            pages::common::ADMIN_HOMEPAGE_IMPORT,
            pages::admin_homepage::read,
            // Homarr's database is the big one; the others are capped again
            // when they are read.
            crate::homepage::homarr_db::MAX_BYTES + 16 * 1024,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_HOMARR_IMPORT_CONFIRM,
            pages::admin_homarr::confirm,
        )
        .admin_post_with(
            pages::common::ADMIN_HOMEPAGE_IMPORT_CONFIRM,
            pages::admin_homepage::confirm,
        )
        .admin_post_with(
            pages::common::ADMIN_HOMEPAGE_IMPORT_TICK,
            pages::admin_homepage::tick,
        )
        .admin_post_with(
            pages::common::ADMIN_BOARD_REFRESH,
            admin_dashboards::refresh,
        )
        .admin_post_with(ADMIN_DASHBOARDS, admin_dashboards::save)
        .admin_get_with(ADMIN_DASHBOARD_DELETE, admin_dashboards::confirm_delete)
        .admin_post_with(ADMIN_DASHBOARD_DELETE, admin_dashboards::delete)
        .two_step_admin_get_with(
            pages::common::ADMIN_BOARD_ACTIONS,
            pages::board_actions::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_BOARD_ACTIONS,
            pages::board_actions::ask,
        )
        .admin_get_with(ADMIN_DASHBOARD, admin_dashboards::edit)
        .admin_post_with(ADMIN_TILE_ADD, admin_dashboards::add_tile)
        .admin_post_with(ADMIN_TILE_SAVE, admin_dashboards::save_tile)
        .admin_post_with(ADMIN_TILE_DELETE, admin_dashboards::delete_tile)
        .admin_post_with(ADMIN_TILE_MOVE, admin_dashboards::move_tile)
        .admin_post_with(ADMIN_TILE_SIZE, admin_dashboards::resize_tile)
        .admin_get_with(pages::common::ADMIN_TILE_ICON, admin_sidebar::tile_picker)
        // Step 49b: a widget's numbers over time.
        .admin_get_with(
            pages::common::ADMIN_TILE_HISTORY,
            pages::admin_history::show,
        )
        // Step 49c: alert rules on those numbers.
        .admin_post_with(
            pages::common::ADMIN_TILE_RULE_ADD,
            pages::admin_history::add_rule,
        )
        .admin_post_with(
            pages::common::ADMIN_TILE_RULE_DELETE,
            pages::admin_history::delete_rule,
        )
        .admin_post_with(
            pages::common::ADMIN_TILE_ICON_PICK,
            admin_sidebar::tile_pick,
        )
        .admin_upload_with(
            pages::common::ADMIN_TILE_ICON_UPLOAD,
            admin_sidebar::tile_upload,
            LOGO_REQUEST_BYTES,
        )
        .admin_post_with(
            pages::common::ADMIN_TILE_ICON_ADDRESS,
            admin_sidebar::tile_address,
        )
        .admin_post_with(
            pages::common::ADMIN_TILE_ICON_WEBSITE,
            admin_sidebar::tile_website,
        )
        .admin_post_with(ADMIN_TILES_ARRANGE, admin_dashboards::arrange)
        .admin_upload_with(
            pages::common::ADMIN_BOARD_SAVE,
            admin_dashboards::save_board,
            BOARD_SAVE_REQUEST_BYTES,
        )
        .admin_get_with(ADMIN_PAGES, admin_pages::list)
        .admin_post_with(ADMIN_PAGES, admin_pages::create)
        .admin_get_with(ADMIN_PAGE, admin_pages::edit)
        .admin_upload_with(ADMIN_PAGE, admin_pages::save, PAGE_REQUEST_BYTES)
        .admin_post_with(ADMIN_PAGE_MOVE, admin_pages::move_page)
        .admin_get_with(ADMIN_PAGE_DELETE, admin_pages::confirm_delete)
        .admin_post_with(ADMIN_PAGE_DELETE, admin_pages::delete)
        .admin_post_with(ADMIN_PAGE_PICTURE_DELETE, admin_pages::delete_picture)
        .admin_site_upload_with(pages::common::ADMIN_PAGE_HTML, pages::admin_page_html::save)
        .admin_post_with(
            pages::common::ADMIN_PAGE_HTML_VERSION,
            pages::admin_page_html::use_version,
        )
        .admin_post_with(
            pages::common::ADMIN_OUTSIDE_ALLOW,
            pages::outside_panel::allow,
        )
        .admin_post_with(
            pages::common::ADMIN_OUTSIDE_STOP,
            pages::outside_panel::stop,
        )
        .admin_post_with(
            pages::common::ADMIN_OUTSIDE_KEEP_LOCAL,
            pages::outside_panel::keep_local,
        )
        .admin_get_with(ADMIN_LANDING, admin_landing::show)
        .admin_post_with(ADMIN_LANDING, admin_landing::save)
        .admin_post_with(pages::common::ADMIN_LANDING_MAKE, admin_landing::make)
        .admin_post_with(
            pages::common::ADMIN_LANDING_BACKDROPS,
            admin_landing::save_backdrops,
        )
        .admin_post_with(
            pages::common::ADMIN_LANDING_GROUPS,
            admin_landing::save_groups,
        )
        .admin_site_upload_with(
            pages::common::ADMIN_LANDING_HTML,
            admin_landing::upload_html,
        )
        .admin_get(
            pages::common::ADMIN_LANDING_AI_RULES,
            admin_landing::ai_rules,
        )
        .admin_get_with(ADMIN_LOOK, admin_look::show)
        .admin_get_with(pages::common::ADMIN_LOOK_MORE, pages::admin_look_more::show)
        .admin_get_with(
            pages::common::ADMIN_LOOK_MORE_PICTURE,
            pages::admin_look_more::show_picture,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_MORE_GET,
            pages::admin_look_more::get,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_MORE_REMOVE,
            pages::admin_look_more::remove,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_TEMPLATE,
            pages::admin_look_template::list,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_TEMPLATE_EDIT,
            pages::admin_look_template::edit,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_TEMPLATE_SAMPLE,
            pages::admin_look_template::sample_stylesheet,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_TEMPLATE_COLOURS,
            pages::admin_look_template::worked_out,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_TEMPLATE_PICTURE_SHOWN,
            pages::admin_look_template::shown_picture,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_TEMPLATE_EXPORT,
            pages::admin_look_template::export,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_NEW,
            pages::admin_look_template::new,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_SAVE,
            pages::admin_look_template::save,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_ALL,
            pages::admin_look_template::save_all,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_PICTURE_REMOVE,
            pages::admin_look_template::remove_picture,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_APPLY,
            pages::admin_look_template::apply,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_COPY,
            pages::admin_look_template::copy,
        )
        .admin_post_with(
            pages::common::ADMIN_LOOK_TEMPLATE_DELETE,
            pages::admin_look_template::delete,
        )
        .admin_upload_with(
            pages::common::ADMIN_LOOK_TEMPLATE_PICTURE,
            pages::admin_look_template::add_picture,
            LOOK_REQUEST_BYTES,
        )
        .admin_upload_with(
            pages::common::ADMIN_LOOK_TEMPLATE_IMPORT,
            pages::admin_look_template::import,
            crate::theme::package::MAX_PACKAGE_BYTES + 64 * 1024,
        )
        .admin_get(pages::common::ADMIN_THEME_OLD, admin_look::old_address)
        .admin_get_with(
            pages::common::ADMIN_PAGE_HTML_DOWNLOAD,
            pages::admin_page_html::download,
        )
        // The preview is gone (2026-11-20); its old addresses lead to Look.
        .admin_get(pages::common::ADMIN_LOOK_DRAFT, admin_look::old_address)
        .admin_get(pages::common::ADMIN_LOOK_PREVIEW, admin_look::old_address)
        .admin_upload_with(
            pages::common::ADMIN_LOOK_APPLY,
            admin_look::apply,
            LOOK_REQUEST_BYTES,
        )
        .admin_post_with(pages::common::ADMIN_LOOK_UNDO, admin_look::undo)
        .admin_get_with(
            pages::common::ADMIN_COLLECTIONS,
            pages::admin_collections::list,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTIONS,
            pages::admin_collections::create,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTIONS_READY,
            pages::admin_collections::create_ready,
        )
        .admin_get_with(
            pages::common::ADMIN_COLLECTION,
            pages::admin_collections::settings,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTION_SAVE,
            pages::admin_collections::save,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTION_FIELD_ADD,
            pages::admin_collections::add_field,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTION_NOTICE,
            pages::collection_notice::save,
        )
        .script_route(
            "/notice/{secret}",
            axum::routing::post(pages::collection_notice::receive),
        )
        .admin_upload_with(
            pages::common::ADMIN_COLLECTION_IMPORT,
            pages::admin_collections::import,
            crate::collections::csv::MAX_BYTES + 64 * 1024,
        )
        .member_get_with(
            pages::common::COLLECTION_EXPORT,
            pages::admin_collections::export,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTION_FIELD_REMOVE,
            pages::admin_collections::remove_field,
        )
        .admin_post_with(
            pages::common::ADMIN_COLLECTION_DELETE,
            pages::admin_collections::delete,
        )
        .member_get_with(pages::common::COLLECTION, pages::admin_collections::rows)
        .member_get_with(
            pages::common::COLLECTION_ROW,
            pages::admin_collections::edit_row,
        )
        .member_post_with(
            pages::common::COLLECTION_ROW_ADD,
            pages::admin_collections::add_row,
        )
        .member_post_with(
            pages::common::COLLECTION_ROW_SAVE,
            pages::admin_collections::save_row,
        )
        .member_post_with(
            pages::common::COLLECTION_ROW_DELETE,
            pages::admin_collections::delete_row,
        )
        .member_post_with(
            pages::common::COLLECTION_ROW_MOVE,
            pages::admin_collections::move_row,
        )
        .member_post_with(
            pages::common::COLLECTION_ROW_RESTORE,
            pages::admin_collections::restore,
        )
        .public_get("/data/{file}", pages::admin_collections::data)
        .two_step_admin_get_with(pages::common::ADMIN_PLUGINS, pages::admin_plugins::show)
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_LIBRARY,
            pages::admin_plugins::library_check,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_UNSIGNED,
            pages::admin_plugins::unsigned,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_LIBRARY_GET,
            pages::admin_plugins::library_get,
        )
        .two_step_admin_upload_with(
            pages::common::ADMIN_PLUGINS,
            pages::admin_plugins::check,
            PLUGIN_REQUEST_BYTES,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_INSTALL,
            pages::admin_plugins::install,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_CANCEL,
            pages::admin_plugins::cancel,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_CONFIRM,
            pages::admin_plugins::confirm,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_ON,
            pages::admin_plugins::switch_on,
        )
        .admin_post_with(
            pages::common::ADMIN_PLUGINS_OFF,
            pages::admin_plugins::switch_off,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_PLUGINS_REMOVE,
            pages::admin_plugins::remove,
        )
        .admin_get_with(
            pages::common::ADMIN_LOOK_PACKAGE_PREVIEW,
            pages::admin_look_packages::preview,
        )
        .admin_upload_with(ADMIN_LOOK_CSS, admin_look::upload_css, CSS_REQUEST_BYTES)
        .admin_post_with(ADMIN_LOOK_CSS_REMOVE, admin_look::remove_css)
        .admin_get_with(
            pages::common::ADMIN_HUB_SITE,
            pages::admin_hub_sites::details,
        )
        .admin_post_with(
            pages::common::ADMIN_HUB_SITE,
            pages::admin_hub_sites::rename,
        )
        .admin_get_with(
            pages::common::ADMIN_HUB_SITE_NEW,
            pages::admin_hub_sites::new_form,
        )
        .admin_post_with(
            pages::common::ADMIN_HUB_SITE_NEW,
            pages::admin_hub_sites::add,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_HUB_SITE_TAKE_OVER,
            pages::admin_hub_sites::take_over,
        )
        .admin_get_with(
            pages::common::ADMIN_HUB_SITE_REMOVE,
            pages::admin_hub_sites::confirm_remove,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_HUB_SITE_REMOVE,
            pages::admin_hub_sites::remove,
        )
        .admin_post_with(
            pages::common::ADMIN_HUB_SITE_FOLD,
            pages::admin_hub_sites::fold,
        )
        .admin_get_with(pages::common::ADMIN_REDIRECTS, pages::admin_redirects::show)
        .admin_post_with(pages::common::ADMIN_REDIRECTS, pages::admin_redirects::add)
        .admin_post_with(
            pages::common::ADMIN_REDIRECTS_DELETE,
            pages::admin_redirects::delete,
        )
        .admin_get_with(ADMIN_ACTIVITY, admin_activity::show)
        .admin_get_with(
            pages::common::ADMIN_ACTIVITY_ALERTS,
            pages::admin_activity_alerts::show,
        )
        .admin_post_with(ADMIN_UNBLOCK, admin_activity::unblock)
        // Connect to Caddy: any admin may read it; only an admin who signed
        // in with two-factor may change anything.
        .admin_get_with(ADMIN_CADDY, admin_caddy::show)
        .two_step_admin_post_with(ADMIN_CADDY_DOMAIN, admin_caddy::save_domain)
        .two_step_admin_post_with(ADMIN_CADDY_DOMAIN_TAKE_OVER, admin_caddy::take_over_domain)
        .two_step_admin_post_with(ADMIN_CADDY_SEND, admin_caddy::send)
        .two_step_admin_post_with(ADMIN_CADDY_WRITE_ONLY, admin_caddy::write_only)
        .two_step_admin_post_with(ADMIN_CADDY_ONLINE, admin_caddy::go_online)
        .two_step_admin_get_with(ADMIN_CADDY_OTHER_PROXIES, admin_caddy::other_proxies)
        .two_step_admin_post_with(ADMIN_CADDY_OTHER_PROXIES, admin_caddy::show_other_proxies)
        .two_step_admin_post_with(ADMIN_CADDY_OFFLINE, admin_caddy::go_offline)
        .two_step_admin_post_with(
            pages::common::ADMIN_TRAEFIK_LOOK,
            pages::admin_traefik::look,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_TRAEFIK_AGAIN,
            pages::admin_traefik::again_now,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_TRAEFIK_USE,
            pages::admin_traefik::use_it,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_TRAEFIK_STOP,
            pages::admin_traefik::stop,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_TRAEFIK_STOP,
            pages::admin_traefik::stop_now,
        )
        .two_step_admin_get_with(pages::common::ADMIN_CADDYFILE, pages::admin_caddyfile::show)
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDYFILE_TEXT,
            pages::admin_caddyfile::text,
        )
        // Room for a whole Caddyfile, as a form sends it.
        .two_step_admin_post_limited(
            pages::common::ADMIN_CADDYFILE_PREVIEW,
            pages::admin_caddyfile::preview,
            crate::caddy::edit::MAX_BYTES * 4,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDYFILE_SAVE,
            pages::admin_caddyfile::save,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDY_FOUND,
            pages::admin_caddyfile::save_found,
        )
        .two_step_admin_post_with(
            ADMIN_CADDY_ADMIN_HOME_ONLY,
            admin_caddy::save_admin_home_only,
        )
        .two_step_admin_post_with(ADMIN_CADDY_STRICT_LIMITS, admin_caddy::save_strict_limits)
        .two_step_admin_post_with(ADMIN_CADDY_ACCESS_LOG, admin_caddy::save_access_log)
        .two_step_admin_post_with(ADMIN_CADDY_SAFETY_HEADERS, admin_caddy::save_safety_headers)
        .two_step_admin_post_with(ADMIN_CADDY_OWN_EXTRA, admin_caddy::save_own_extra)
        .two_step_admin_post_with(ADMIN_CADDY_TUNNEL, admin_caddy::save_tunnel)
        .two_step_admin_post_with(ADMIN_CADDY_OUTSIDE_CHECK, admin_caddy::start_outside_check)
        .two_step_admin_post_with(ADMIN_CADDY_FORGET_CHECK, admin_caddy::forget_outside_check)
        // Edge warnings (step 28).
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDY_EDGE_SEEN,
            pages::admin_edge::mark_seen,
        )
        .two_step_admin_post_with(pages::common::ADMIN_CADDY_NEW_KEY, admin_caddy::new_key)
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDY_SELF_TEST,
            pages::admin_edge::run_self_test,
        )
        .public_get("/.bottleship/self-test/{code}", pages::admin_edge::probe)
        .two_step_admin_post_with(pages::common::ADMIN_CADDY_PIHOLE, admin_caddy::save_pihole)
        // Publishing a site from Git (step 34).
        .two_step_admin_post_with(pages::common::ADMIN_SITE_GIT, pages::admin_site_git::save)
        .two_step_admin_post_with(
            pages::common::ADMIN_SITE_GIT_REMOVE,
            pages::admin_site_git::remove,
        )
        .admin_post_with(
            pages::common::ADMIN_SITE_GIT_PUBLISH,
            pages::admin_site_git::publish_now,
        )
        // Onboarding and app access (step 37).
        .admin_get_with(
            pages::common::ADMIN_APP_ACCESS,
            pages::app_access::admin_show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_APP_ACCESS_DECIDE,
            pages::app_access::decide,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_APP_ACCESS_RETRY,
            pages::app_access::retry,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_APP_ACCESS_LOCK_DONE,
            pages::app_access::lock_done,
        )
        .member_post_with(pages::common::ACCOUNT_APPS_ASK, pages::app_access::ask)
        .member_post_with(
            pages::common::ACCOUNT_APPS_SEEN,
            pages::app_access::show_password,
        )
        // Uptime and the status page (step 40).
        .admin_get_with(pages::common::ADMIN_UPTIME, pages::uptime_pages::show)
        .admin_get_with(
            pages::common::ADMIN_UPTIME_CHECK,
            pages::uptime_pages::check_page,
        )
        .admin_get_with(
            pages::common::ADMIN_UPTIME_EDIT,
            pages::uptime_pages::check_page,
        )
        .two_step_admin_post_with(pages::common::ADMIN_UPTIME_EDIT, pages::uptime_web::edit)
        .admin_get_with(
            pages::common::ADMIN_UPTIME_NEW,
            pages::uptime_pages::new_page,
        )
        .admin_get_with(
            pages::common::ADMIN_UPTIME_STATUS,
            pages::uptime_pages::status_settings_page,
        )
        .admin_get_with(pages::common::ADMIN_MONITOR, pages::monitor::show)
        .admin_get_with(pages::common::ADMIN_MONITOR_ITEM, pages::monitor::detail)
        .admin_get_with(
            pages::common::ADMIN_STATUS_HEARTBEATS,
            pages::status_heartbeats::list,
        )
        .admin_get_with(
            pages::common::ADMIN_STATUS_HEARTBEAT,
            pages::status_heartbeats::one,
        )
        .admin_get_with(
            pages::common::ADMIN_STATUS_GRAPHS,
            pages::status_graphs::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STATUS_GRAPH_SAVE,
            pages::query_graphs::save,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STATUS_GRAPH_PUT,
            pages::query_graphs::put,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STATUS_GRAPH_REMOVE,
            pages::query_graphs::remove,
        )
        .admin_get_with(
            pages::common::ADMIN_STATUS_ALERTS,
            pages::admin_alerts::old_status_alerts,
        )
        .admin_post_with(
            pages::common::ADMIN_MONITOR_CHECK,
            pages::monitor::check_now,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_ALERTS,
            pages::monitor::save_alerts,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_PAUSE,
            pages::uptime_actions::pause,
        )
        .admin_get_with(
            pages::common::ADMIN_MONITOR_MAINTENANCE,
            pages::uptime_maintenance::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_MAINTENANCE,
            pages::uptime_maintenance::add,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_MAINTENANCE_DELETE,
            pages::uptime_maintenance::delete,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_GROUP,
            pages::uptime_actions::organise_check,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_GROUPS,
            pages::uptime_actions::change_group,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_ORGANISE,
            pages::uptime_actions::delete_label,
        )
        .admin_get_with(
            pages::common::ADMIN_MONITOR_DELETE,
            pages::uptime_actions::confirm_delete,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_DELETE,
            pages::uptime_actions::delete,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_MONITOR_BULK,
            pages::uptime_actions::bulk,
            pages::uptime_actions::LIST_FORM,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_MONITOR_BULK_DELETE,
            pages::uptime_actions::bulk_delete,
            pages::uptime_actions::LIST_FORM,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MONITOR_RESTORE,
            pages::uptime_actions::restore,
        )
        .admin_get_with(pages::common::ADMIN_MACHINES, pages::admin_machines::show)
        .admin_get_with(
            pages::common::ADMIN_MACHINES_STAND_IN,
            pages::admin_machines::stand_in,
        )
        .admin_get_with(
            pages::common::ADMIN_MACHINES_PORTAINER,
            pages::admin_portainer_hosts::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_PORTAINER,
            pages::admin_portainer_hosts::find,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_PORTAINER_CERTIFICATE,
            pages::admin_portainer_hosts::certificate,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_PORTAINER_ADD,
            pages::admin_portainer_hosts::add,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_PORTAINER_BACK,
            pages::admin_portainer_hosts::back,
        )
        .admin_get_with(pages::common::ADMIN_MACHINE, pages::admin_machines::machine)
        .admin_get_with(
            pages::common::ADMIN_MACHINES_CODES,
            pages::admin_machines::codes,
        )
        .two_step_admin_post_with(pages::common::ADMIN_MACHINES, pages::admin_machines::add)
        .admin_get_with(pages::common::CONTAINERS, pages::containers_section::show)
        .admin_get_with(pages::common::MACHINES, pages::machines_view::list)
        .admin_get_with(pages::common::MACHINES_ONE, pages::machines_view::one)
        .two_step_admin_post_with(
            pages::common::MACHINES_SYSTEM_CHANGE,
            pages::machines_system_changes::act,
        )
        .two_step_admin_get_with(
            pages::common::MACHINES_SYSTEM_LOGS,
            pages::machines_system::part,
        )
        .two_step_admin_get_with(
            pages::common::MACHINES_CONTAINER,
            pages::container_page::show,
        )
        .two_step_admin_get_with(pages::common::CONTAINERS_ONE, pages::container_page::show)
        .two_step_admin_get_with(
            pages::common::MACHINES_CONTAINER_LOGS_TXT,
            pages::container_logs::download,
        )
        .two_step_admin_get_with(
            pages::common::MACHINES_LOGS_MERGED,
            pages::merged_logs::show,
        )
        .two_step_admin_get_with(
            pages::common::MACHINES_LOGS_MERGED_ZIP,
            pages::merged_logs::download,
        )
        .two_step_admin_get_with(
            pages::common::MACHINES_STORAGE,
            pages::machine_storage::show,
        )
        .two_step_admin_get_with(
            pages::common::CONTAINERS_STORAGE,
            pages::machine_storage::show,
        )
        .two_step_admin_get_with(pages::common::CONTAINERS_LOGS, pages::containers_logs::show)
        .two_step_admin_get_with(
            pages::common::CONTAINERS_TEMPLATES,
            pages::admin_templates::list_inside,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_PRUNE,
            pages::machine_storage::prune,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_CHECK_UPDATES,
            pages::machines_updates::check_now,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_BULK,
            pages::machines_bulk::apply,
        )
        .two_step_admin_get_with(pages::common::MACHINES_BULK, pages::machines_bulk::show)
        .two_step_admin_get_with(
            pages::common::CONTAINERS_CHANGES,
            pages::machines_changes::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_WINDOW,
            pages::machine_window::save,
        )
        // Containers C3: a stack's page, its actions, the editor and the
        // review. The editor's forms carry a stack's text, so they may be
        // bigger than other forms.
        .two_step_admin_get_with(pages::common::ADMIN_STACK, pages::admin_stack::show)
        .two_step_admin_post_with(pages::common::ADMIN_STACK_ACT, pages::admin_stack::act)
        .two_step_admin_post_with(pages::common::ADMIN_STACK_FIX_Z, pages::admin_stack::fix_z)
        .two_step_admin_get_with(
            pages::common::ADMIN_STACK_EDIT,
            pages::admin_stack_edit::edit,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_STACK_EDIT,
            pages::admin_stack_edit::make_draft,
            pages::admin_stack_edit::EDIT_FORM_BYTES,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_STACK_NEW,
            pages::admin_stack_edit::new_form,
        )
        .two_step_admin_get_with(pages::common::ADMIN_TEMPLATES, pages::admin_templates::list)
        .two_step_admin_get_with(
            pages::common::ADMIN_TEMPLATES_USE,
            pages::admin_templates::use_form_page,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_TEMPLATES_USE,
            pages::admin_templates::use_post,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_STACK_NEW,
            pages::admin_stack_edit::new_post,
            pages::admin_stack_edit::EDIT_FORM_BYTES,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_STACK_CONVERT,
            pages::admin_stack_convert::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_CONVERT,
            pages::admin_stack_convert::post,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_STACK_COPY,
            pages::admin_stack_copy::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_COPY,
            pages::admin_stack_copy::post,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_TEMPLATES_CUSTOM,
            pages::admin_templates_custom::form,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_TEMPLATES_CUSTOM,
            pages::admin_templates_custom::post,
            pages::admin_stack_edit::EDIT_FORM_BYTES,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_STACK_TEMPLATE,
            pages::admin_templates_custom::from_stack_form,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_TEMPLATE,
            pages::admin_templates_custom::from_stack_post,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_STACK_REVIEW,
            pages::admin_stack_edit::review_page,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_WRITE,
            pages::admin_stack_edit::write,
        )
        // Containers C4: deploying a stack from Git.
        .two_step_admin_post_with(pages::common::ADMIN_STACK_GIT, pages::admin_stack_git::save)
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_GIT_REVIEW,
            pages::admin_stack_git::review,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_GIT_APPROVE,
            pages::admin_stack_git::approve,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_GIT_CHECK,
            pages::admin_stack_git::check_now,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_STACK_GIT_REMOVE,
            pages::admin_stack_git::remove,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_QUEUE_CANCEL,
            pages::machine_window::cancel,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_REGISTRY_ADD,
            pages::machine_registries::add,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_REGISTRY_REMOVE,
            pages::machine_registries::remove,
        )
        .admin_get_with(pages::common::MACHINES_USAGE, pages::machines_usage::show)
        .public_get(pages::common::NOTIFICATIONS, pages::notifications::gone)
        .public_get(pages::common::NOTIFICATIONS_OLD, pages::notifications::gone)
        .member_get_with(pages::common::REPORT, pages::reports::show)
        .member_post_with(pages::common::REPORT, pages::reports::send)
        .member_get_with(pages::common::REPORT_ONE, pages::reports::one)
        .member_post_with(pages::common::REPORT_ANSWER, pages::reports::answer_report)
        .member_upload_with(
            pages::common::REPORT_IMAGE,
            pages::reports::add_image,
            crate::reports::images::MAX_BYTES + 64 * 1024,
        )
        .member_get_with(pages::common::REPORT_IMAGE, pages::reports::image)
        .admin_get_with(
            pages::common::ADMIN_REPORTS_IMAGE,
            pages::reports::admin_image,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_NOTE,
            pages::reports::admin_note,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_ASSIGN,
            pages::reports::admin_assign,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_URGENT,
            pages::reports::admin_urgent,
        )
        .admin_get_with(pages::common::ADMIN_REPORTS, pages::reports::admin_show)
        .admin_post_with(
            pages::common::ADMIN_REPORTS_REPLY,
            pages::reports::admin_reply,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_STATUS,
            pages::reports::admin_status,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_DELETE,
            pages::reports::admin_delete,
        )
        .admin_post_with(pages::common::ADMIN_REPORTS_DEV, pages::reports::admin_dev)
        .two_step_admin_post_with(
            pages::common::ADMIN_REPORTS_KEEP,
            pages::reports::admin_keep,
        )
        .admin_get_with(
            pages::common::ADMIN_REPORTS_DELETE_ASK,
            pages::reports::admin_delete_ask,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_EMAIL,
            pages::reports::admin_email,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_EMAIL_CLEAR,
            pages::reports::admin_email_clear,
        )
        .member_post_with(pages::common::REPORT_EMAIL, pages::reports::member_email)
        .two_step_admin_post_with(
            pages::common::ADMIN_REPORTS_FORGE_CONNECT,
            pages::reports::forge_connect,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_REPORTS_FORGE_CHOICES,
            pages::reports::forge_choices,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_REPORTS_FORGE_DISCONNECT,
            pages::reports::forge_disconnect,
        )
        .admin_get_with(
            pages::common::ADMIN_REPORTS_FORGE_PREVIEW,
            pages::reports::forge_preview,
        )
        .admin_post_with(
            pages::common::ADMIN_REPORTS_FORGE_SEND,
            pages::reports::forge_send,
        )
        .member_get_with(
            pages::common::NOTIFICATIONS_LATEST,
            pages::notifications::latest,
        )
        .member_post_with(
            pages::common::NOTIFICATIONS_DELETE,
            pages::notifications::delete,
        )
        .member_post_with(
            pages::common::NOTIFICATIONS_DELETE_READ,
            pages::notifications::delete_read,
        )
        .member_post_with(
            pages::common::NOTIFICATIONS_READ_ALL,
            pages::notifications::read_all,
        )
        .member_post_with(
            pages::common::NOTIFICATIONS_READ,
            pages::notifications::read,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_CODE,
            pages::admin_machines::new_code,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_REMOVE,
            pages::admin_machines::remove,
        )
        .admin_post_with(
            pages::common::ADMIN_MACHINES_CARD_HIDE,
            pages::admin_machines::hide_card,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_ACTION,
            pages::admin_machines::action,
        )
        .admin_post_with(
            pages::common::ADMIN_MACHINES_RECHECK,
            pages::admin_machines::recheck,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_CHANGE,
            pages::container_changes::change,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_POD,
            pages::machine_pods::action,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_POD_CREATE,
            pages::machine_pods::create,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_STORAGE_CREATE,
            pages::storage_create::create,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_IMAGE,
            pages::machine_images::act,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_IMAGE_SEARCH,
            pages::machine_images::search,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_IMAGE_EXPORT,
            pages::machine_image_files::export,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_IMAGE_UPLOAD,
            pages::machine_image_files::upload_form,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_MACHINES_IMAGE_IMPORT,
            pages::machine_image_files::import,
            pages::machine_image_files::upload_bytes(),
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_CONSOLE,
            pages::container_console::form,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_CONSOLE,
            pages::container_console::open,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_CONSOLE_SOCKET,
            pages::container_console_socket::socket,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_CONTAINER_NEW,
            pages::container_new::new_form,
        )
        .two_step_admin_post_limited(
            pages::common::ADMIN_MACHINES_CONTAINER_NEW,
            pages::container_new::new_post,
            // An Edit sends every box twice: as typed, and as it was.
            MAX_EDIT_FORM_BYTES,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_RECREATE,
            pages::container_new_review::recreate,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_REVEAL,
            pages::container_reveal::reveal,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_UNIT,
            pages::admin_machines::unit_action,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_WATCHER,
            pages::admin_machines::watcher,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_REACH,
            pages::admin_machines::reach,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_LIMITS,
            pages::admin_machines::limits,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_DRIVE,
            pages::admin_machines::drive,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_DRIVE_LIMIT,
            pages::admin_machines::drive_limit,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_EXPECTED,
            pages::admin_machines::expected,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_ALLOW,
            pages::admin_machines::allow,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_OWN_UPDATE,
            pages::machines_own_update::start,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_OWN_UPDATE,
            pages::machines_own_update::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MACHINES_ALLOW_PASSKEY,
            pages::admin_machines::allow_passkey,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_FILE,
            pages::machines_file::show,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_LOGS,
            pages::admin_machines::logs,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_MACHINES_LOGS_LINES,
            pages::admin_machines::log_lines,
        )
        // Ghostship's ends (step 44a): no session, no CSRF; the Noise
        // handshake is the only way in.
        .script_route(
            pages::common::GHOSTSHIP_PAIR,
            axum::routing::get(pages::admin_machines::pair),
        )
        .script_route(
            pages::common::GHOSTSHIP_CONNECT,
            axum::routing::get(pages::admin_machines::connect),
        )
        .two_step_admin_post_with(pages::common::ADMIN_UPTIME_SAVE, pages::uptime_pages::save)
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_HEARTBEAT_MAKE,
            pages::uptime_pages::make_heartbeat,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_HEARTBEAT_REMOVE,
            pages::uptime_pages::remove_heartbeat,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_HEARTBEAT_EDIT,
            pages::uptime_pages::edit_heartbeat,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_HEARTBEAT_PAUSE,
            pages::uptime_pages::pause_heartbeat,
        )
        // Import checks from Uptime Kuma (#486): its database can be big.
        .admin_get_with(pages::common::ADMIN_UPTIME_IMPORT, pages::admin_kuma::show)
        .admin_upload_with(
            pages::common::ADMIN_UPTIME_IMPORT,
            pages::admin_kuma::read,
            pages::admin_kuma::MAX_UPLOAD,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_IMPORT_CONFIRM,
            pages::admin_kuma::confirm,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_CHECK_ADD,
            pages::uptime_pages::add_port_check,
        )
        // Web page checks, and trying an address first (#521).
        .two_step_admin_post_with(pages::common::ADMIN_UPTIME_WEB_ADD, pages::uptime_web::add)
        .admin_post_with(
            pages::common::ADMIN_UPTIME_WEB_TEST,
            pages::uptime_web::test,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_CHECK_REMOVE,
            pages::uptime_pages::remove_port_check,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_CHECK_LOGIN,
            pages::uptime_pages::change_port_login,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_METRICS_MAKE,
            pages::uptime_pages::make_scrape_token,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_METRICS_REMOVE,
            pages::uptime_pages::remove_scrape_token,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_STATUS,
            pages::uptime_pages::save_status,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_STATUS_INCIDENT,
            pages::uptime_pages::save_incident,
        )
        .public_get(pages::common::STATUS, pages::uptime_pages::status)
        // A check's badge: a picture for anyone who has its address.
        .public_get(crate::uptime::badges::PATH, pages::uptime_badge::show)
        .admin_get_with(
            pages::common::ADMIN_UPTIME_BADGE_PREVIEW,
            pages::uptime_badge::preview,
        )
        .two_step_admin_post_with(pages::common::ADMIN_UPTIME_BADGE, pages::uptime_badge::save)
        .two_step_admin_post_with(
            pages::common::ADMIN_UPTIME_BADGE_ADDRESS,
            pages::uptime_badge::new_address,
        )
        // Bottleship's own metrics (step 49f): a scrape token, no session.
        .script_route(
            crate::own_metrics::PATH,
            axum::routing::get(pages::uptime_pages::metrics),
        )
        // A job's heartbeat (step 49e): no session, no CSRF; the secret in the
        // address is the only way in, and it can only say how the job went.
        .script_route(
            crate::uptime::heartbeats::PATH,
            axum::routing::get(pages::uptime_pages::heartbeat).post(pages::uptime_pages::heartbeat),
        )
        .script_route(
            crate::uptime::heartbeats::SIGNAL_PATH,
            axum::routing::get(pages::uptime_pages::heartbeat_with)
                .post(pages::uptime_pages::heartbeat_with),
        )
        // Notifications (step 38).
        .admin_get_with(pages::common::ADMIN_ALERTS_PAGE, pages::admin_alerts::show)
        .admin_get_with(
            pages::common::ADMIN_CLOUDFLARE,
            pages::admin_cloudflare::show,
        )
        .admin_get_with(
            pages::common::ADMIN_CLOUDFLARE_ONLINE,
            pages::admin_cloudflare_online::show,
        )
        // The network map (step 44): admins only.
        .admin_get_with(pages::common::ADMIN_NETWORK, pages::admin_network::show)
        .admin_get_with(pages::common::ADMIN_NETWORK_MAP, pages::network_map::show)
        .admin_get_with(
            pages::common::ADMIN_NETWORK_TRAFFIC,
            pages::network_map::traffic,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_LAYOUT,
            pages::network_map::choose_layout,
        )
        // The container map (step 51): two-step admins, as the machine pages.
        .two_step_admin_get_with(
            pages::common::ADMIN_CONTAINERS,
            pages::admin_containers::show,
        )
        // Container alert rules (C6): the same.
        .two_step_admin_get_with(
            pages::common::ADMIN_CONTAINER_ALERTS,
            pages::admin_container_alerts::show,
        )
        // Scheduled jobs (C4): the same.
        .two_step_admin_get_with(
            pages::common::ADMIN_CONTAINER_JOBS,
            pages::admin_container_jobs::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONTAINER_JOBS,
            pages::admin_container_jobs::save,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONTAINERS_GRAFANA,
            pages::admin_containers::grafana,
        )
        .admin_get_with(
            pages::common::ADMIN_NETWORK_DEVICE,
            pages::admin_network::device,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_DEVICE,
            pages::admin_network::save,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_DIAGRAM,
            pages::network_diagram::save,
        )
        .admin_get_with(
            pages::common::ADMIN_NETWORK_DIAGRAM_SVG,
            pages::network_diagram::export_svg,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_RACKS,
            pages::network_racks::save,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_NETWORK_SCAN_NOW,
            pages::network_scan::scan_now,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_FORGET,
            pages::admin_network::forget,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_GONE,
            pages::admin_network::save_gone,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_HISTORY_DAYS,
            pages::admin_network::save_history,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_HISTORY_FORGET,
            pages::admin_network::forget_history,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_MOMENTS,
            pages::network_past::save,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_MOMENT_REMOVE,
            pages::network_past::remove,
        )
        // Links to the network map (0.0.6): made and removed by admins,
        // opened by anyone who has one.
        .two_step_admin_post_with(
            pages::common::ADMIN_NETWORK_SHARES,
            pages::network_share::make,
        )
        .admin_post_with(
            pages::common::ADMIN_NETWORK_SHARE_REMOVE,
            pages::network_share::remove,
        )
        .public_get(pages::common::SHARED_MAP, pages::network_share::show)
        .public_post(pages::common::SHARED_MAP, pages::network_share::unlock)
        .admin_get_with(
            pages::common::ADMIN_NETWORK_HISTORY,
            pages::network_map::history,
        )
        // Intrusion alerts from Suricata (step 50b): admins only.
        .two_step_admin_get_with(pages::common::ADMIN_FEATURES, pages::admin_features::show)
        .two_step_admin_post_with(pages::common::ADMIN_FEATURES, pages::admin_features::save)
        .admin_get_with(pages::common::ADMIN_SECURITY, pages::admin_security::show)
        .two_step_admin_post_with(
            pages::common::ADMIN_SECURITY_FLOOR,
            pages::admin_security::save_floor,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_SECURITY_MUTE,
            pages::admin_security::mute_form,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_SECURITY_MUTE,
            pages::admin_security::mute,
        )
        .admin_post_with(
            pages::common::ADMIN_SECURITY_UNMUTE,
            pages::admin_security::unmute,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_NETWORK_WAKE,
            pages::admin_network::wake,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_TOKEN,
            pages::admin_cloudflare::save_token,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_CHECK,
            pages::admin_cloudflare::check,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_MODE,
            pages::admin_cloudflare::save_mode,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_PUBLISH,
            pages::admin_cloudflare::publish,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_ONLINE_ADDRESS,
            pages::admin_cloudflare_online::save_address,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_ONLINE_WAY,
            pages::admin_cloudflare_online::use_tunnel,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_ONLINE_TOKEN,
            pages::admin_cloudflare_online::save_token,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_ONLINE_TRUST,
            pages::admin_cloudflare_online::trust,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_ONLINE_GO,
            pages::admin_cloudflare_online::go_online,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_TUNNEL_SHOW,
            pages::admin_cloudflare::show_tunnel,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CLOUDFLARE_TUNNEL_REMOVE,
            pages::admin_cloudflare::remove_tunnel,
        )
        .two_step_admin_post_with(pages::common::ADMIN_ALERTS_SAVE, pages::admin_alerts::save)
        .two_step_admin_post_with(
            pages::common::ADMIN_CONTAINER_ALERTS_SAVE,
            pages::admin_container_alerts::save,
        )
        // Admin tokens (step 34).
        .admin_get_with(pages::common::ADMIN_TOKENS, pages::admin_tokens::show)
        .two_step_admin_post_with(pages::common::ADMIN_TOKENS, pages::admin_tokens::make)
        .two_step_admin_post_with(
            pages::common::ADMIN_TOKENS_REVOKE,
            pages::admin_tokens::revoke,
        )
        // Contact form messages (step 33).
        .admin_get_with(pages::common::ADMIN_MESSAGES, pages::admin_messages::show)
        .admin_post_with(
            pages::common::ADMIN_MESSAGES_CHANGE,
            pages::admin_messages::change,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_MESSAGES_DELETE,
            pages::admin_messages::delete,
        )
        // Integrations (step 31).
        .admin_get_with(
            pages::common::ADMIN_INTEGRATIONS,
            pages::admin_integrations::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_INTEGRATIONS_SWITCH,
            pages::admin_integrations::switch,
        )
        // Make your own: a custom API on a form.
        .admin_get_with(
            pages::common::ADMIN_CUSTOM_API,
            pages::admin_custom_api::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CUSTOM_API,
            pages::admin_custom_api::make,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CUSTOM_API_REMOVE,
            pages::admin_custom_api::remove,
        )
        // App connections (step 29).
        .admin_get_with(
            pages::common::ADMIN_CONNECTIONS,
            pages::admin_connections::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONNECTIONS,
            pages::admin_connections::add,
        )
        .two_step_admin_get_with(
            pages::common::ADMIN_CONNECTIONS_EDIT,
            pages::admin_connections::edit,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONNECTIONS_SAVE,
            pages::admin_connections::save,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONNECTIONS_REMOVE,
            pages::admin_connections::remove,
        )
        .admin_post_with(
            pages::common::ADMIN_FOUND_HIDE,
            pages::admin_connections::hide,
        )
        .admin_post_with(
            pages::common::ADMIN_FOUND_UNHIDE,
            pages::admin_connections::unhide,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONNECTIONS_CHECK,
            pages::admin_connections::check,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONNECTIONS_ZONES,
            pages::connection_zones::save,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CONNECTIONS_TEST,
            pages::admin_connections::test,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDY_PIHOLE_SEND,
            admin_caddy::send_pihole,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDY_PIHOLE_REMOVE,
            admin_caddy::remove_pihole,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_CADDY_FRONT_PROXY,
            pages::admin_edge::save_front_proxy,
        )
        // The phone, away from home, opening the outside-check link.
        .public_get(
            crate::caddy::home_trust::OUTSIDE_CHECK_PATH,
            admin_caddy::outside_check,
        )
        // The login gate: apps behind Bottleship's sign-in.
        .admin_get_with(ADMIN_BACKUPS, admin_backups::show)
        .two_step_admin_post_with(ADMIN_BACKUPS_PASSPHRASE, admin_backups::save_passphrase)
        .two_step_admin_post_with(ADMIN_BACKUPS_SCHEDULE, admin_backups::save_schedule)
        .two_step_admin_post_with(ADMIN_BACKUPS_DOWNLOAD, admin_backups::download)
        .admin_get_with(ADMIN_MAIL, pages::admin_mail::show)
        .two_step_admin_post_with(ADMIN_JELLYFIN, pages::admin_jellyfin::save)
        .two_step_admin_post_with(ADMIN_JELLYFIN_CHECK, pages::admin_jellyfin::check)
        .two_step_admin_post_with(ADMIN_JELLYFIN_IMPORT, pages::admin_jellyfin::import)
        .two_step_admin_get_with(
            pages::common::ADMIN_IMPORT_PEOPLE,
            pages::admin_import_people::show,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_IMPORT_PEOPLE,
            pages::admin_import_people::start,
        )
        .two_step_admin_post_with(ADMIN_JELLYFIN_FORGET, pages::admin_jellyfin::forget)
        .two_step_admin_post_with(ADMIN_PLEX_CONNECT, pages::admin_plex::connect)
        .two_step_admin_get_with(ADMIN_PLEX_BACK, pages::admin_plex::back)
        .two_step_admin_post_with(ADMIN_PLEX_SERVER, pages::admin_plex::choose_server)
        .two_step_admin_post_with(ADMIN_PLEX_CHECK, pages::admin_plex::check)
        .two_step_admin_post_with(ADMIN_PLEX_IMPORT, pages::admin_plex::import)
        .two_step_admin_post_with(ADMIN_PLEX_FORGET, pages::admin_plex::forget)
        .admin_get_with(pages::common::ADMIN_LOGINS, pages::admin_logins::show)
        .two_step_admin_post_with(pages::common::ADMIN_LOGINS, pages::admin_logins::add)
        .two_step_admin_post_with(
            pages::common::ADMIN_LOGINS_RULES,
            pages::admin_logins::save_rules,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_LOGINS_CHECK,
            pages::admin_logins::check,
        )
        .two_step_admin_post_with(
            pages::common::ADMIN_LOGINS_REMOVE,
            pages::admin_logins::remove,
        )
        .two_step_admin_post_with(ADMIN_MAIL, pages::admin_mail::save)
        .two_step_admin_post_with(ADMIN_MAIL_TEST, pages::admin_mail::send_test)
        .two_step_admin_post_with(ADMIN_MAIL_FORGET, pages::admin_mail::forget)
        // Pages, Subdomains tab: apps running on the server and uploaded
        // websites, in one list (2026-11-20).
        .admin_get_with(ADMIN_SUBDOMAINS, pages::admin_subdomains::list)
        .admin_get_with(ADMIN_SUBDOMAIN_NEW, pages::admin_subdomains::new)
        .two_step_admin_post_with(ADMIN_APP_ADD, admin_apps::add)
        .admin_get_with(ADMIN_APP, admin_apps::edit)
        .two_step_admin_post_with(ADMIN_APP, admin_apps::save)
        .admin_get_with(ADMIN_APP_DELETE, admin_apps::confirm_delete)
        .two_step_admin_post_with(ADMIN_APP_DELETE, admin_apps::delete)
        .admin_post_with(ADMIN_APP_ICON, admin_apps::get_icon)
        .two_step_admin_post_with(ADMIN_APPS_ORGANISE, pages::admin_apps_many::organise)
        .two_step_admin_post_with(ADMIN_APPS_DELETE_MANY, pages::admin_apps_many::delete_many)
        .two_step_admin_post_with(ADMIN_APPS_MOVE_MANY, pages::admin_apps_many::move_many)
        // After signing in, on the way back to an app.
        .public_get(gate::GATE_CONTINUE_PATH, admin_apps::gate_continue)
        // Hosted websites. Uploads may be far bigger than other forms.
        .admin_site_upload_with(ADMIN_SITE_ADD, admin_sites::add)
        .admin_get_with(ADMIN_SITE, admin_sites::show)
        .admin_site_upload_with(ADMIN_SITE_UPLOAD, admin_sites::upload)
        .admin_post_with(ADMIN_SITE_USE_VERSION, admin_sites::use_version)
        .admin_post_with(ADMIN_SITE_ACCESS, admin_sites::set_access)
        .admin_post_with(ADMIN_SITE_MOVE, admin_sites::move_site)
        .admin_post_with(ADMIN_SITE_HIDDEN, admin_sites::set_hidden)
        .admin_get_with(ADMIN_SITE_DELETE, admin_sites::confirm_delete)
        .admin_post_with(ADMIN_SITE_DELETE, admin_sites::delete);
    behind_the_gate(routes, state)
}
/// The longest page form: its text, one picture, and room for the rest.
pub(super) const PAGE_REQUEST_BYTES: usize =
    crate::content::MAX_BODY_BYTES + crate::content::MAX_PICTURE_BYTES + 64 * 1024;
/// The longest logo upload request: the logo, and room for the rest.
pub(super) const LOGO_REQUEST_BYTES: usize = crate::auth::MAX_LOGO_BYTES + 64 * 1024;
/// The longest theme package upload request: the package, and room for the rest.
pub(super) const PLUGIN_REQUEST_BYTES: usize = crate::plugins::MAX_UPLOAD_BYTES + 64 * 1024;
/// The longest Look form: a background picture and room for the rest.
pub(super) const LOOK_REQUEST_BYTES: usize = crate::theme::look::MAX_BACKGROUND_BYTES + 64 * 1024;
/// The most the container form may send.
const MAX_EDIT_FORM_BYTES: usize = 512 * 1024;

/// The longest edit-mode save request: the board's JSON and the form around it.
pub(super) const BOARD_SAVE_REQUEST_BYTES: usize = crate::boards::save::MAX_SAVE_BYTES + 16 * 1024;

/// The longest custom-CSS upload request.
pub(super) const CSS_REQUEST_BYTES: usize = theme::MAX_CUSTOM_CSS_BYTES + 64 * 1024;
