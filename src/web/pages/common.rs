//! Pieces shared by the account screens: where things live, redirects, the
//! redirects, and the page shown when Bottleship itself has a problem.

use axum::http::header::{LOCATION, SET_COOKIE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use crate::auth::{AccessDenied, AuthError, Exposure, LoggedIn};
use crate::web::form::FormAnswers;
use crate::web::text::Text;
use crate::web::ui::{Problem, Ui, hidden_field, page, secondary_button};
use crate::web::{AppState, Context, SessionToken, clear_session_cookie, session_cookie};

pub const HOME: &str = "/";
/// Bottleship's own Home, always reachable by signed-in people, whatever `/` shows.
pub const HOME_BUILTIN: &str = "/home";
/// The files of a page's HTML (#464), under the live version's secret
/// folder name (always served sandboxed).
pub const PAGE_FILES_PREFIX: &str = "/p-files/";
pub const PAGE_FILES: &str = "/p-files/{secret}/{*path}";
pub const PAGE_FILES_ROOT: &str = "/p-files/{secret}/";
pub const SETUP: &str = "/setup";
/// The first-run screen's "Restore from a backup" form.
pub const SETUP_RESTORE: &str = "/setup/restore";
pub const SIGN_IN: &str = "/login";
pub const SIGN_IN_CODE: &str = "/login/code";
pub const SIGN_IN_SET_UP: &str = "/login/set-up";
/// Passkeys (step 39): each ceremony's two steps, and removing one.
pub const SIGN_IN_PASSKEY_START: &str = "/login/passkey/start";
pub const SIGN_IN_PASSKEY_FINISH: &str = "/login/passkey/finish";
/// Passkey autofill: signing in with a passkey the browser offers on the
/// username field, with no name typed first.
pub const SIGN_IN_PASSKEY_ANY_START: &str = "/login/passkey/any/start";
pub const SIGN_IN_PASSKEY_ANY_FINISH: &str = "/login/passkey/any/finish";
pub const ACCOUNT_PASSKEYS_START: &str = "/account/passkeys/start";
pub const ACCOUNT_PASSKEYS_FINISH: &str = "/account/passkeys/finish";
pub const ACCOUNT_PASSKEYS_REMOVE: &str = "/account/passkeys/remove";
pub const CONFIRM_PASSKEY_START: &str = "/confirm/passkey/start";
pub const CONFIRM_PASSKEY_FINISH: &str = "/confirm/passkey/finish";
pub const CONFIRM_PASSKEY_HIGH_RISK: &str = "/confirm/passkey/finish-high-risk";
pub const SIGN_OUT: &str = "/logout";
/// The menu of websites a visitor may open.
pub const SITES_MENU: &str = "/sites";
/// Where a private website sends visitors to be let in (see
/// `crate::sites::visitors`).
pub const SITE_ENTER: &str = "/sites/enter";
/// On the main domain: a one-time ticket into another site of this
/// Bottleship for someone signed in (step 48d).
pub const HUB_SITE_ENTER: &str = "/sites/hub-enter";
pub const ADMIN_SITE_ACCESS: &str = "/admin/pages/subdomains/website/access";
pub const ADMIN_SITE_MOVE: &str = "/admin/pages/subdomains/website/move";
pub const ADMIN_SITE_HIDDEN: &str = "/admin/pages/subdomains/website/hidden";
pub const ADMIN_USER_DELETE: &str = "/admin/users/delete";
pub const ADMIN_USER_PASSWORD: &str = "/admin/users/password";
pub const ADMIN_INVITES: &str = "/admin/invites";
pub const ADMIN_MAIL: &str = "/admin/mail";
pub const ADMIN_MAIL_TEST: &str = "/admin/mail/test";
pub const ADMIN_MAIL_FORGET: &str = "/admin/mail/forget";
pub const ADMIN_INVITES_CANCEL: &str = "/admin/invites/cancel";
/// The page an invite link opens.
pub const JOIN: &str = "/join";
pub const JOIN_CODE: &str = "/join/code";
pub const ADMIN_HOME: &str = "/admin";
/// A site of the hub (step 48): its Details page, renaming, removing, adding
/// one, and remembering which groups an admin left open in the menu.
pub const ADMIN_HUB_SITE: &str = "/admin/site";
pub const ADMIN_HUB_SITE_REMOVE: &str = "/admin/site/remove";
pub const ADMIN_HUB_SITE_NEW: &str = "/admin/sites/new";
pub const ADMIN_HUB_SITE_TAKE_OVER: &str = "/admin/sites/new/take-over";
pub const ADMIN_HUB_SITE_FOLD: &str = "/admin/sites/fold";
pub const ACCOUNT: &str = "/account";
/// A person's own look switches (step 24, f90).
pub const ACCOUNT_LOOK: &str = "/account/look";
/// The colour sets in the account menu (step 26): a person's own colours only.
pub const ACCOUNT_COLOURS: &str = "/account/colours";
/// A person's own menu (#324): one change a post.
pub const ACCOUNT_MENU: &str = "/account/menu";
/// Where a person lands after signing in (their own choice).
pub const ACCOUNT_START_PAGE: &str = "/account/start-page";
/// A group's start page (admins).
pub const ADMIN_GROUP_START_PAGE: &str = "/admin/users/groups/start-page";
/// Settings, Menubar: each admin's own menu (#324; 2026-11-26: in Settings).
pub const ADMIN_MENU: &str = "/admin/menu";
pub const SIGN_OUT_ONE: &str = "/account/sign-out-one";
pub const SIGN_OUT_EVERYWHERE: &str = "/account/sign-out-everywhere";
pub const TWO_FACTOR_START: &str = "/account/two-factor/start";
pub const TWO_FACTOR_CONFIRM: &str = "/account/two-factor/confirm";
pub const TWO_FACTOR_REMOVE: &str = "/account/two-factor/remove";
pub const CHANGE_PASSWORD: &str = "/account/password";
pub const ACCOUNT_EMAIL: &str = "/account/email";
pub const FORGOT: &str = "/login/forgot";
pub const SIGN_IN_JELLYFIN: &str = "/login/jellyfin";
pub const SIGN_IN_PLEX: &str = "/login/plex";
pub const SIGN_IN_PLEX_BACK: &str = "/login/plex/back";
pub const SIGN_IN_PROVIDER: &str = "/login/with";
pub const SIGN_IN_PROVIDER_BACK: &str = "/login/with/back";
pub const ACCOUNT_WAYS_PROVIDER: &str = "/account/ways/provider";
pub const ACCOUNT_WAYS_JELLYFIN: &str = "/account/ways/jellyfin";
pub const ACCOUNT_WAYS_PLEX: &str = "/account/ways/plex";
pub const ACCOUNT_WAYS_PLEX_BACK: &str = "/account/ways/plex/back";
pub const ACCOUNT_WAYS_REMOVE: &str = "/account/ways/remove";
pub const ACCOUNT_WAYS_PASSWORD: &str = "/account/ways/password";
pub const ADMIN_LOGINS: &str = "/admin/logins";
pub const ADMIN_LOGINS_RULES: &str = "/admin/logins/rules";
pub const ADMIN_LOGINS_CHECK: &str = "/admin/logins/check";
pub const ADMIN_LOGINS_REMOVE: &str = "/admin/logins/remove";
pub const ADMIN_PLEX_CONNECT: &str = "/admin/plex/connect";
pub const ADMIN_PLEX_BACK: &str = "/admin/plex/back";
pub const ADMIN_PLEX_SERVER: &str = "/admin/plex/server";
pub const ADMIN_PLEX_CHECK: &str = "/admin/plex/check";
pub const ADMIN_PLEX_IMPORT: &str = "/admin/plex/import";
/// Where an import of people is confirmed and watched.
pub const ADMIN_IMPORT_PEOPLE: &str = "/admin/logins/import";
pub const ADMIN_PLEX_FORGET: &str = "/admin/plex/forget";
pub const ADMIN_JELLYFIN: &str = "/admin/jellyfin";
pub const ADMIN_JELLYFIN_CHECK: &str = "/admin/jellyfin/check";
pub const ADMIN_JELLYFIN_IMPORT: &str = "/admin/jellyfin/import";
pub const ADMIN_JELLYFIN_FORGET: &str = "/admin/jellyfin/forget";
pub const FORGOT_EMAIL: &str = "/login/forgot/email";
pub const FORGOT_ADMIN: &str = "/login/forgot/admin";
pub const RESET: &str = "/login/reset";
pub const ADMIN_ALERTS_DISMISS: &str = "/admin/alerts/dismiss";
pub const EMAIL_CONFIRM: &str = "/email/confirm";
pub const ADMIN_USER_EMAIL: &str = "/admin/users/email";
pub const ADMIN_USER_ACCESS: &str = "/admin/users/time";
/// One person's account in one app: a new password, or removing it.
pub const ADMIN_USER_APPS: &str = "/admin/users/apps";
pub const ADMIN_USERS: &str = "/admin/users";
pub const ADMIN_LOOK: &str = "/admin/look";
/// Where the Look page used to be; it sends people to [`ADMIN_LOOK`].
pub const ADMIN_THEME_OLD: &str = "/admin/theme";
/// Where the preview used to be (2026-11-20: no preview any more); both
/// lead to [`ADMIN_LOOK`].
pub const ADMIN_LOOK_DRAFT: &str = "/admin/look/draft";
pub const ADMIN_LOOK_PREVIEW: &str = "/admin/look/preview";
/// The Look form: the look is live at once.
pub const ADMIN_LOOK_APPLY: &str = "/admin/look/apply";
/// Puts back the look from before the last Apply.
pub const ADMIN_LOOK_UNDO: &str = "/admin/look/undo";
pub const ADMIN_COLLECTIONS: &str = "/admin/collections";
pub const ADMIN_COLLECTIONS_READY: &str = "/admin/collections/ready";
pub const ADMIN_COLLECTION: &str = "/admin/collection";
pub const ADMIN_COLLECTION_SAVE: &str = "/admin/collection/save";
pub const ADMIN_COLLECTION_FIELD_ADD: &str = "/admin/collection/field/add";
pub const ADMIN_COLLECTION_FIELD_REMOVE: &str = "/admin/collection/field/remove";
pub const ADMIN_COLLECTION_DELETE: &str = "/admin/collection/delete";
/// A collection's rows, for admins and the editors it names: `?c=<slug>`.
pub const COLLECTION: &str = "/collection";
pub const COLLECTION_ROW: &str = "/collection/row";
/// A table as a CSV file.
pub const COLLECTION_EXPORT: &str = "/collection/export";
/// Rows from a CSV file, by an admin.
pub const ADMIN_COLLECTION_IMPORT: &str = "/admin/collection/import";
pub const ADMIN_COLLECTION_NOTICE: &str = "/admin/collection/notice";
/// Where a donation site posts a notice (job 7, part B).
pub const NOTICE_PREFIX: &str = "/notice/";
pub const COLLECTION_ROW_ADD: &str = "/collection/row/add";
pub const COLLECTION_ROW_SAVE: &str = "/collection/row/save";
pub const COLLECTION_ROW_DELETE: &str = "/collection/row/delete";
pub const COLLECTION_ROW_MOVE: &str = "/collection/row/move";
pub const COLLECTION_ROW_RESTORE: &str = "/collection/row/restore";
pub const ADMIN_PLUGINS: &str = "/admin/plugins";
pub const ADMIN_PLUGINS_INSTALL: &str = "/admin/plugins/install";
pub const ADMIN_PLUGINS_CANCEL: &str = "/admin/plugins/cancel";
pub const ADMIN_PLUGINS_CONFIRM: &str = "/admin/plugins/confirm";
pub const ADMIN_PLUGINS_ON: &str = "/admin/plugins/on";
pub const ADMIN_PLUGINS_OFF: &str = "/admin/plugins/off";
pub const ADMIN_PLUGINS_REMOVE: &str = "/admin/plugins/remove";
pub const ADMIN_PLUGINS_UNSIGNED: &str = "/admin/plugins/unsigned";
/// Contact forms (step 33): where a page's form sends.
pub const CONTACT: &str = "/contact";
/// Admin tokens (step 34).
pub const ADMIN_TOKENS: &str = "/admin/tokens";
/// Settings → Server → Import (#481): moving from Organizr, Homepage or
/// Homarr. The same page as [`ADMIN_HOMEPAGE_IMPORT`], where its form sends.
pub const ADMIN_IMPORT: &str = "/admin/import";
/// The Import page's other parts: stacks, container alerts, device names.
pub const ADMIN_IMPORT_STACKS: &str = "/admin/import/stacks";
pub const ADMIN_IMPORT_STACKS_OPEN: &str = "/admin/import/stacks/open";
pub const ADMIN_IMPORT_ALERTS: &str = "/admin/import/alerts";
pub const ADMIN_IMPORT_ALERTS_CONFIRM: &str = "/admin/import/alerts/confirm";
pub const ADMIN_IMPORT_DEVICES: &str = "/admin/import/devices";
pub const ADMIN_IMPORT_DEVICES_CONFIRM: &str = "/admin/import/devices/confirm";
pub const ADMIN_IMPORT_BESZEL: &str = "/admin/import/beszel";
pub const ADMIN_IMPORT_BESZEL_CONFIRM: &str = "/admin/import/beszel/confirm";
pub const ADMIN_IMPORT_HOMELABLE: &str = "/admin/import/homelable";
pub const ADMIN_IMPORT_HOMELABLE_CONFIRM: &str = "/admin/import/homelable/confirm";
/// An app's own file, brought from the host it runs on (2026-12-17).
pub const ADMIN_IMPORT_HOST: &str = "/admin/import/from-host";
/// A file an import knows by name, found on a host (2026-12-25).
pub const ADMIN_IMPORT_KNOWN: &str = "/admin/import/known";
/// Asks a running Traefik for its addresses; the list after it is the
/// Caddyfile's.
pub const ADMIN_IMPORT_TRAEFIK: &str = "/admin/import/traefik";
/// A Caddyfile's sites (2026-12-17): the one on this server, a file, or
/// pasted text; then the list, and what it leads to.
pub const ADMIN_IMPORT_CADDY: &str = "/admin/import/caddyfile";
pub const ADMIN_IMPORT_CADDY_HERE: &str = "/admin/import/caddyfile/here";
pub const ADMIN_IMPORT_CADDY_TEXT: &str = "/admin/import/caddyfile/text";
pub const ADMIN_IMPORT_CADDY_TICK: &str = "/admin/import/caddyfile/tick";
pub const ADMIN_IMPORT_CADDY_CONFIRM: &str = "/admin/import/caddyfile/confirm";
/// Import from Homepage, Homarr or Organizr (steps 42, 45f). Still answers,
/// for old links; the menu leads to [`ADMIN_IMPORT`].
pub const ADMIN_HOMEPAGE_IMPORT: &str = "/admin/dashboards/import";
/// Homarr's own database, read by the same import page (#261).
pub const ADMIN_HOMARR_IMPORT_CONFIRM: &str = "/admin/dashboards/import/homarr";
pub const ADMIN_HOMEPAGE_IMPORT_CONFIRM: &str = "/admin/dashboards/import/confirm";
/// The import list's Tick all and Untick all buttons.
pub const ADMIN_HOMEPAGE_IMPORT_TICK: &str = "/admin/dashboards/import/tick";
/// Uptime and the status page (step 40).
pub const ADMIN_UPTIME: &str = "/admin/uptime";
/// The uptime monitor: what is up and down. Not a settings page.
pub const ADMIN_MONITOR: &str = "/admin/monitor";
pub const ADMIN_MONITOR_CHECK: &str = "/admin/monitor/check";
pub const ADMIN_MONITOR_ITEM: &str = "/admin/monitor/item";
/// Status, Heartbeats (0.0.5): the list, and one heartbeat (`?id=`).
pub const ADMIN_STATUS_HEARTBEATS: &str = "/admin/monitor/heartbeats";
pub const ADMIN_STATUS_HEARTBEAT: &str = "/admin/monitor/heartbeat";
/// Status, Graphs (0.0.5): `?reading=` and `?range=`.
pub const ADMIN_STATUS_GRAPHS: &str = "/admin/monitor/graphs";
/// Saving a graph from Prometheus or Grafana, putting it on a dashboard, and
/// removing it (0.0.6).
pub const ADMIN_STATUS_GRAPH_SAVE: &str = "/admin/monitor/graphs/save";
pub const ADMIN_STATUS_GRAPH_PUT: &str = "/admin/monitor/graphs/put";
pub const ADMIN_STATUS_GRAPH_REMOVE: &str = "/admin/monitor/graphs/remove";
/// The old Status, Alerts page (0.0.5), dropped on 2026-12-18: its
/// rules are at the top of Settings → Notifications. Kept so saved links
/// are sent on: plain to Notifications, `?host=<id>` to that host's page.
pub const ADMIN_STATUS_ALERTS: &str = "/admin/monitor/firing";
pub const ADMIN_MONITOR_ALERTS: &str = "/admin/monitor/alerts";
pub const ADMIN_MONITOR_PAUSE: &str = "/admin/monitor/pause";
pub const ADMIN_MONITOR_DELETE: &str = "/admin/monitor/delete";
pub const ADMIN_MONITOR_BULK: &str = "/admin/monitor/bulk";
pub const ADMIN_MONITOR_BULK_DELETE: &str = "/admin/monitor/bulk-delete";
pub const ADMIN_MONITOR_RESTORE: &str = "/admin/monitor/restore";
pub const ADMIN_MONITOR_MAINTENANCE: &str = "/admin/monitor/maintenance";
pub const ADMIN_MONITOR_MAINTENANCE_DELETE: &str = "/admin/monitor/maintenance/delete";
pub const ADMIN_MONITOR_GROUP: &str = "/admin/monitor/group";
pub const ADMIN_MONITOR_GROUPS: &str = "/admin/monitor/groups";
pub const ADMIN_MONITOR_ORGANISE: &str = "/admin/monitor/organise";
pub const ADMIN_MACHINES: &str = "/admin/machines";
/// The machines view for admins (#323), and one machine in it.
pub const MACHINES: &str = "/machines";
pub const MACHINES_ONE: &str = "/machines/one";
/// The system logs on a host's System tab: more lines, the chart, the file.
pub const MACHINES_SYSTEM_LOGS: &str = "/machines/system/logs";
pub const MACHINES_SYSTEM_CHANGE: &str = "/machines/system/change";
/// One container's own page (containers C1).
pub const MACHINES_CONTAINER: &str = "/machines/container";
/// The same page inside the Containers section (0.0.5); the old address
/// above still opens it.
pub const CONTAINERS_ONE: &str = "/containers/one";
/// A container's log as a text file (containers C1 task 7).
pub const MACHINES_CONTAINER_LOGS_TXT: &str = "/machines/container/logs.txt";
/// Several containers' logs in one list, and its zip (C6 Task 6, Dozzle's merged view).
pub const MACHINES_LOGS_MERGED: &str = "/machines/logs";
pub const MACHINES_LOGS_MERGED_ZIP: &str = "/machines/logs.zip";
/// One machine's images, volumes and networks (containers C1 task 8).
/// The old address of the storage view (images, volumes, networks, events, engine); still
/// served, so old links and bookmarks work.
pub const MACHINES_STORAGE: &str = "/machines/storage";
/// Where the storage view lives now: under Containers, which owns those parts.
pub const CONTAINERS_STORAGE: &str = "/containers/storage";
/// The log viewer, inside the Containers section.
pub const CONTAINERS_LOGS: &str = "/containers/logs";
/// "What is changing": the containers with a newer image.
pub const CONTAINERS_CHANGES: &str = "/containers/changes";
/// The Add an app page, inside the Containers section.
pub const CONTAINERS_TEMPLATES: &str = "/containers/templates";
/// Removes unused images, networks or volumes on a machine.
pub const ADMIN_MACHINES_PRUNE: &str = "/admin/machines/prune";
/// Asks a machine to check for newer images now (containers C2 task 12).
pub const ADMIN_MACHINES_CHECK_UPDATES: &str = "/admin/machines/check-updates";
/// Adds or removes a registry login kept on a machine (C2 task 12).
pub const ADMIN_MACHINES_REGISTRY_ADD: &str = "/admin/machines/registry-add";
pub const ADMIN_MACHINES_REGISTRY_REMOVE: &str = "/admin/machines/registry-remove";
/// Several containers, one action (C2 task 13), and the run's page.
pub const ADMIN_MACHINES_BULK: &str = "/admin/machines/bulk";
pub const MACHINES_BULK: &str = "/machines/bulk";
/// A machine's update window, and cancelling a queued update (C2 task 14).
pub const ADMIN_MACHINES_WINDOW: &str = "/admin/machines/window";
pub const ADMIN_MACHINES_QUEUE_CANCEL: &str = "/admin/machines/queue-cancel";
pub const MACHINES_USAGE: &str = "/machines/usage";
pub const ADMIN_MACHINE: &str = "/admin/machine";
/// Containers C3: one stack's page (two-step).
pub const ADMIN_STACK: &str = "/admin/stack";
/// Containers C3: a new stack on a machine (two-step).
pub const ADMIN_STACK_NEW: &str = "/admin/stack/new";
/// Containers C3: deploy, start, stop, restart, undo or remove a stack.
pub const ADMIN_STACK_ACT: &str = "/admin/stack/act";
/// Containers C3: the editor (GET), and making a draft from it (POST).
pub const ADMIN_STACK_EDIT: &str = "/admin/stack/edit";
/// Containers C3: a draft's changes before they are written.
pub const ADMIN_STACK_REVIEW: &str = "/admin/stack/review";
/// Containers C3: writing a draft.
pub const ADMIN_STACK_WRITE: &str = "/admin/stack/write";
/// Containers C3: a compose stack as quadlets (Podman).
pub const ADMIN_STACK_CONVERT: &str = "/admin/stack/convert";
/// C5 Task 13.
pub const ADMIN_STACK_COPY: &str = "/admin/stack/copy";
/// Containers C3: a draft adding the SELinux label to one mount.
pub const ADMIN_STACK_FIX_Z: &str = "/admin/stack/fix-z";
/// Containers C4: setting a stack's Git source up (POST, two-step).
pub const ADMIN_STACK_GIT: &str = "/admin/stack/git";
/// Containers C4: the waiting version from Git, fetched for review.
pub const ADMIN_STACK_GIT_REVIEW: &str = "/admin/stack/git/review";
/// Containers C4: approving and deploying a version from Git.
pub const ADMIN_STACK_GIT_APPROVE: &str = "/admin/stack/git/approve";
/// Containers C4: looking for a new version now.
pub const ADMIN_STACK_GIT_CHECK: &str = "/admin/stack/git/check";
/// Containers C4: no longer deploying from Git.
pub const ADMIN_STACK_GIT_REMOVE: &str = "/admin/stack/git/remove";
/// Containers C4: a Git host's webhook for a stack (public, signed).
pub const STACK_HOOK: &str = "/hooks/stack/{id}";
/// Containers C4: app templates for a machine, and filling one in.
pub const ADMIN_TEMPLATES: &str = "/admin/templates";
pub const ADMIN_TEMPLATES_USE: &str = "/admin/templates/use";
/// C5 Task 14: an admin's own templates.
pub const ADMIN_TEMPLATES_CUSTOM: &str = "/admin/templates/custom";
pub const ADMIN_STACK_TEMPLATE: &str = "/admin/stack/template";
pub const ADMIN_MACHINES_CODE: &str = "/admin/machines/code";
pub const ADMIN_MACHINES_REMOVE: &str = "/admin/machines/remove";
/// "Not now" on Overview's "Pair a host" card (stage 3).
pub const ADMIN_MACHINES_CARD_HIDE: &str = "/admin/machines/card/hide";
pub const ADMIN_MACHINES_ACTION: &str = "/admin/machines/action";
/// Ask one machine to read its containers again (#520).
pub const ADMIN_MACHINES_RECHECK: &str = "/admin/machines/recheck";
/// Rename or remove a container (C5 Task 2).
pub const ADMIN_MACHINES_CHANGE: &str = "/admin/machines/change";
/// Start, stop, restart or remove a pod (C5 Task 2b).
pub const ADMIN_MACHINES_POD: &str = "/admin/machines/pod";
/// Make an empty pod through the engine (C5 Task 2b).
pub const ADMIN_MACHINES_POD_CREATE: &str = "/admin/machines/pod/create";
/// Make a volume or a network (C5 Task 10).
pub const ADMIN_MACHINES_STORAGE_CREATE: &str = "/admin/machines/storage/create";
/// C5 Task 9: images.
pub const ADMIN_MACHINES_IMAGE: &str = "/admin/machines/image";
pub const ADMIN_MACHINES_IMAGE_SEARCH: &str = "/admin/machines/image/search";
pub const ADMIN_MACHINES_IMAGE_EXPORT: &str = "/admin/machines/image/export";
pub const ADMIN_MACHINES_IMAGE_UPLOAD: &str = "/admin/machines/image/upload";
pub const ADMIN_MACHINES_IMAGE_IMPORT: &str = "/admin/machines/image/import";
/// A container's console (C5 Task 8): the form and page, and its socket.
pub const ADMIN_MACHINES_CONSOLE: &str = "/admin/machines/console";
pub const ADMIN_MACHINES_CONSOLE_SOCKET: &str = "/admin/machines/console/socket";
/// Add, Duplicate and Edit a container (C5 Task 4).
pub const ADMIN_MACHINES_CONTAINER_NEW: &str = "/admin/machines/container/new";
/// Make a container again from its own settings (C5 Task 4).
pub const ADMIN_MACHINES_RECREATE: &str = "/admin/machines/recreate";
/// Show one hidden value of a container (C5 Task 7).
pub const ADMIN_MACHINES_REVEAL: &str = "/admin/machines/reveal";
/// Start, stop or restart a system service on a machine (step 49d-2).
pub const ADMIN_MACHINES_UNIT: &str = "/admin/machines/unit";
pub const ADMIN_MACHINES_ALLOW: &str = "/admin/machines/allow";
/// "Update Ghostship": pressing it, and the page of a run.
pub const ADMIN_MACHINES_OWN_UPDATE: &str = "/admin/machines/update-ghostship";
/// Ghostship's whole file for what is ticked (#624). Shows it; changes nothing.
pub const ADMIN_MACHINES_FILE: &str = "/admin/machines/file";
/// The host's own code and Bottleship's, told apart (#622).
pub const ADMIN_MACHINES_CODES: &str = "/admin/machines/codes";
pub const ADMIN_MACHINES_ALLOW_PASSKEY: &str = "/admin/machines/allow/passkey";
pub const ADMIN_MACHINES_WATCHER: &str = "/admin/machines/watcher";
pub const ADMIN_MACHINES_REACH: &str = "/admin/machines/reach";
pub const ADMIN_MACHINES_LIMITS: &str = "/admin/machines/limits";
pub const ADMIN_MACHINES_DRIVE: &str = "/admin/machines/drive";
/// An admin's own limit for one SMART reading of one drive (#593).
pub const ADMIN_MACHINES_DRIVE_LIMIT: &str = "/admin/machines/drive-limit";
/// Adding several hosts through Portainer (0.0.6), and its later steps.
pub const ADMIN_MACHINES_PORTAINER: &str = "/admin/machines/portainer";
pub const ADMIN_MACHINES_PORTAINER_CERTIFICATE: &str = "/admin/machines/portainer/certificate";
pub const ADMIN_MACHINES_PORTAINER_ADD: &str = "/admin/machines/portainer/add";
pub const ADMIN_MACHINES_PORTAINER_BACK: &str = "/admin/machines/portainer/back";
pub const ADMIN_MACHINES_STAND_IN: &str = "/admin/machines/ship-down.html";
/// Host watch: mark a finding expected (step 51c).
pub const ADMIN_MACHINES_EXPECTED: &str = "/admin/machines/expected";
pub const ADMIN_MACHINES_LOGS: &str = "/admin/machines/logs";
pub const ADMIN_MACHINES_LOGS_LINES: &str = "/admin/machines/logs/lines";
pub const GHOSTSHIP_PAIR: &str = "/ghostship/pair";
pub const GHOSTSHIP_CONNECT: &str = "/ghostship/connect";
pub const ADMIN_UPTIME_SAVE: &str = "/admin/uptime/save";
pub const ADMIN_NETWORK_DIAGRAM: &str = "/admin/network/diagram";
/// The diagram as a downloadable SVG picture.
pub const ADMIN_NETWORK_DIAGRAM_SVG: &str = "/admin/network-map/diagram.svg";
pub const ADMIN_NETWORK_RACKS: &str = "/admin/network/racks";
/// One check's settings, and Add a check (design critique 2026-11-28).
pub const ADMIN_UPTIME_CHECK: &str = "/admin/uptime/check";
pub const ADMIN_UPTIME_NEW: &str = "/admin/uptime/new";
pub const ADMIN_UPTIME_STATUS: &str = "/admin/uptime/status";
/// Posts or resolves the status page's incident (Status, 0.0.5).
pub const ADMIN_UPTIME_STATUS_INCIDENT: &str = "/admin/uptime/status/incident";
pub const ADMIN_UPTIME_HEARTBEAT_MAKE: &str = "/admin/uptime/heartbeats/make";
pub const ADMIN_UPTIME_HEARTBEAT_REMOVE: &str = "/admin/uptime/heartbeats/remove";
pub const ADMIN_UPTIME_HEARTBEAT_EDIT: &str = "/admin/uptime/heartbeats/edit";
pub const ADMIN_UPTIME_HEARTBEAT_PAUSE: &str = "/admin/uptime/heartbeats/pause";
pub const ADMIN_UPTIME_CHECK_ADD: &str = "/admin/uptime/checks/add";
pub const ADMIN_UPTIME_CHECK_REMOVE: &str = "/admin/uptime/checks/remove";
pub const ADMIN_UPTIME_CHECK_LOGIN: &str = "/admin/uptime/checks/login";
/// A check's badge: its choices, a new address, and the picture while choosing.
pub const ADMIN_UPTIME_BADGE: &str = "/admin/uptime/badge";
pub const ADMIN_UPTIME_BADGE_ADDRESS: &str = "/admin/uptime/badge/address";
pub const ADMIN_UPTIME_BADGE_PREVIEW: &str = "/admin/uptime/badge/preview";
/// Add a web page check, and try an address without saving it (#521).
pub const ADMIN_UPTIME_WEB_ADD: &str = "/admin/uptime/web/add";
pub const ADMIN_UPTIME_EDIT: &str = "/admin/uptime/edit";
pub const ADMIN_UPTIME_WEB_TEST: &str = "/admin/uptime/web/test";
/// Import checks from Uptime Kuma (#486): the upload form and the review.
pub const ADMIN_UPTIME_IMPORT: &str = "/admin/uptime/import";
/// Saves a reviewed Kuma import (two-step, "Confirm it's you").
pub const ADMIN_UPTIME_IMPORT_CONFIRM: &str = "/admin/uptime/import/confirm";
pub const ADMIN_UPTIME_METRICS_MAKE: &str = "/admin/uptime/metrics/make";
pub const ADMIN_UPTIME_METRICS_REMOVE: &str = "/admin/uptime/metrics/remove";
pub const STATUS: &str = "/status";
/// Notifications (step 38): where alerts go. (`/admin/alerts` is the
/// admins' own alerts list, from step 16.)
pub const ADMIN_ALERTS_PAGE: &str = "/admin/notifications";
pub const ADMIN_CLOUDFLARE: &str = "/admin/cloudflare";
pub const ADMIN_NETWORK: &str = "/admin/network";
/// The network map. Not a settings page.
pub const ADMIN_NETWORK_MAP: &str = "/admin/network-map";
/// `POST`: "Scan now" on one machine (Network → Scan).
pub const ADMIN_NETWORK_SCAN_NOW: &str = "/admin/network-map/scan";
/// The drawn map's live traffic numbers (JSON, admins only).
pub const ADMIN_NETWORK_TRAFFIC: &str = "/admin/network-traffic";
/// Tree or rings, saved for the admin who chose (#591).
pub const ADMIN_NETWORK_LAYOUT: &str = "/admin/network/layout";
/// Wake a device (step 52).
pub const ADMIN_NETWORK_WAKE: &str = "/admin/network/wake";
/// The container map (step 51).
pub const ADMIN_CONTAINERS: &str = "/admin/containers";
/// Container alert rules (C6, from the Dozzle study).
pub const ADMIN_CONTAINER_ALERTS: &str = "/admin/containers/alerts";
pub const ADMIN_CONTAINER_ALERTS_SAVE: &str = "/admin/containers/alerts/save";
/// Containers C4: the two scheduled jobs per machine (GET, POST).
pub const ADMIN_CONTAINER_JOBS: &str = "/admin/containers/jobs";
/// Settings > Containers: the Grafana address template (containers C1).
pub const ADMIN_CONTAINERS_GRAFANA: &str = "/admin/containers/grafana";
/// The containers view any admin may open (#323).
pub const CONTAINERS: &str = "/containers";
/// Each person's notifications (#323) had a page here (#467: "Notifications"
/// became "Alerts"; the Rust names stay). X dropped it on 2026-12-18: the
/// bell holds every alert. The address, and the older
/// [`NOTIFICATIONS_OLD`], send saved links to the home page with the bell
/// open on every alert.
pub const NOTIFICATIONS: &str = "/alerts";
/// Where they are sent: Bottleship's own Home (`/` may send people on to a
/// dashboard, losing the bell), the bell open on All.
pub const NOTIFICATIONS_GONE_TO: &str = "/home?bell=all";
/// The bell's "Mark read" for one alert (or one line of the same alert).
pub const NOTIFICATIONS_READ: &str = "/alerts/read";
pub const NOTIFICATIONS_DELETE: &str = "/alerts/delete";
pub const NOTIFICATIONS_DELETE_READ: &str = "/alerts/delete-read";
/// The bell's "Mark all read" (UI overhaul A1).
pub const NOTIFICATIONS_READ_ALL: &str = "/alerts/read-all";
pub const NOTIFICATIONS_OLD: &str = "/notifications";
/// The newest notification's id, asked by an open page that sounds (#587).
pub const NOTIFICATIONS_LATEST: &str = "/alerts/latest.json";
/// Report to Admin and Report to Dev (#468), for everyone signed in.
pub const REPORT: &str = "/report";
pub const REPORT_ONE: &str = "/reports/one";
pub const REPORT_ANSWER: &str = "/reports/reply";
/// A report's picture: `POST` adds one (member), `GET ?id=` shows one.
pub const REPORT_IMAGE: &str = "/report/image";
/// The same picture for an admin (any report).
pub const ADMIN_REPORTS_IMAGE: &str = "/admin/reports/image";
/// Settings → Reports: what people sent to the admins.
pub const ADMIN_REPORTS: &str = "/admin/reports";
pub const ADMIN_REPORTS_KEEP: &str = "/admin/reports/keep";
pub const ADMIN_REPORTS_DELETE_ASK: &str = "/admin/reports/delete-ask";
pub const ADMIN_REPORTS_REPLY: &str = "/admin/reports/reply";
pub const ADMIN_REPORTS_STATUS: &str = "/admin/reports/status";
pub const ADMIN_REPORTS_DELETE: &str = "/admin/reports/delete";
pub const ADMIN_REPORTS_DEV: &str = "/admin/reports/dev";
pub const ADMIN_REPORTS_EMAIL: &str = "/admin/reports/email";
pub const ADMIN_REPORTS_EMAIL_CLEAR: &str = "/admin/reports/email-clear";
pub const REPORT_EMAIL: &str = "/report/email";
pub const ADMIN_REPORTS_FORGE_CONNECT: &str = "/admin/reports/forge/connect";
pub const ADMIN_REPORTS_FORGE_CHOICES: &str = "/admin/reports/forge/choices";
pub const ADMIN_REPORTS_FORGE_DISCONNECT: &str = "/admin/reports/forge/disconnect";
pub const ADMIN_REPORTS_FORGE_PREVIEW: &str = "/admin/reports/forge/preview";
pub const ADMIN_REPORTS_FORGE_SEND: &str = "/admin/reports/forge/send";
pub const ADMIN_REPORTS_NOTE: &str = "/admin/reports/note";
pub const ADMIN_REPORTS_ASSIGN: &str = "/admin/reports/assign";
pub const ADMIN_REPORTS_URGENT: &str = "/admin/reports/urgent";
pub const ADMIN_NETWORK_DEVICE: &str = "/admin/network/device";
pub const ADMIN_NETWORK_FORGET: &str = "/admin/network/forget";
pub const ADMIN_NETWORK_GONE: &str = "/admin/network/gone";
/// Network history: how long it is kept (POST), forget it all (POST), and the
/// map's history answer (GET, JSON).
pub const ADMIN_NETWORK_HISTORY_DAYS: &str = "/admin/network/history";
pub const ADMIN_NETWORK_HISTORY_FORGET: &str = "/admin/network/history/forget";
pub const ADMIN_NETWORK_HISTORY: &str = "/admin/network-history";
pub const ADMIN_NETWORK_MOMENTS: &str = "/admin/network/moments";
pub const ADMIN_NETWORK_SHARES: &str = "/admin/network/shares";
pub const ADMIN_NETWORK_SHARE_REMOVE: &str = "/admin/network/shares/remove";
/// Where a link to the network map opens, for someone without an account.
pub const SHARED_MAP: &str = "/shared/map";
pub const ADMIN_NETWORK_MOMENT_REMOVE: &str = "/admin/network/moments/remove";
pub const ADMIN_SECURITY: &str = "/admin/security";
pub const ADMIN_SECURITY_FLOOR: &str = "/admin/security/floor";
pub const ADMIN_SECURITY_MUTE: &str = "/admin/security/mute";
pub const ADMIN_SECURITY_UNMUTE: &str = "/admin/security/unmute";
pub const ADMIN_CLOUDFLARE_TOKEN: &str = "/admin/cloudflare/token";
pub const ADMIN_CLOUDFLARE_CHECK: &str = "/admin/cloudflare/check";
pub const ADMIN_CLOUDFLARE_MODE: &str = "/admin/cloudflare/mode";
pub const ADMIN_CLOUDFLARE_PUBLISH: &str = "/admin/cloudflare/publish";
pub const ADMIN_CLOUDFLARE_ONLINE: &str = "/admin/cloudflare/online";
pub const ADMIN_CLOUDFLARE_ONLINE_ADDRESS: &str = "/admin/cloudflare/online/address";
pub const ADMIN_CLOUDFLARE_ONLINE_WAY: &str = "/admin/cloudflare/online/way";
pub const ADMIN_CLOUDFLARE_ONLINE_TOKEN: &str = "/admin/cloudflare/online/token";
pub const ADMIN_CLOUDFLARE_ONLINE_TRUST: &str = "/admin/cloudflare/online/trust";
pub const ADMIN_CLOUDFLARE_ONLINE_GO: &str = "/admin/cloudflare/online/go";
pub const ADMIN_CLOUDFLARE_TUNNEL_SHOW: &str = "/admin/cloudflare/tunnel/show";
pub const ADMIN_CLOUDFLARE_TUNNEL_REMOVE: &str = "/admin/cloudflare/tunnel/remove";
pub const ADMIN_ALERTS_SAVE: &str = "/admin/notifications/save";
/// Onboarding and app access (step 37).
pub const ADMIN_APP_ACCESS: &str = "/admin/app-access";
pub const ADMIN_APP_ACCESS_DECIDE: &str = "/admin/app-access/decide";
pub const ADMIN_APP_ACCESS_RETRY: &str = "/admin/app-access/retry";
pub const ADMIN_APP_ACCESS_LOCK_DONE: &str = "/admin/app-access/lock-done";
pub const ACCOUNT_APPS_ASK: &str = "/account/apps/ask";
pub const ACCOUNT_APPS_SEEN: &str = "/account/apps/password";
pub const ADMIN_TOKENS_REVOKE: &str = "/admin/tokens/revoke";
/// Publishing a site from Git (step 34).
pub const ADMIN_SITE_GIT: &str = "/admin/pages/subdomains/website/git";
pub const ADMIN_SITE_GIT_PUBLISH: &str = "/admin/pages/subdomains/website/git/publish";
pub const ADMIN_SITE_GIT_REMOVE: &str = "/admin/pages/subdomains/website/git/remove";
pub const ADMIN_MESSAGES: &str = "/admin/messages";
pub const ADMIN_MESSAGES_CHANGE: &str = "/admin/messages/change";
pub const ADMIN_MESSAGES_DELETE: &str = "/admin/messages/delete";
/// The official plugin library (step 32).
pub const ADMIN_PLUGINS_LIBRARY: &str = "/admin/plugins/library";
pub const ADMIN_PLUGINS_LIBRARY_GET: &str = "/admin/plugins/library/get";
pub const ADMIN_LOOK_PACKAGE_PREVIEW: &str = "/admin/look/package-preview";
pub const DASHBOARDS: &str = "/dashboards";
pub const PAGES: &str = "/pages";
/// A page's address is this followed by its name: `/p/help`.
pub const PAGE_PREFIX: &str = "/p/";
pub const PAGE_PICTURE: &str = "/page-picture";
pub const ADMIN_PAGES: &str = "/admin/pages";
pub const ADMIN_PAGE: &str = "/admin/page";
pub const ADMIN_PAGE_MOVE: &str = "/admin/pages/move";
pub const ADMIN_PAGE_DELETE: &str = "/admin/pages/delete";
pub const ADMIN_PAGE_PICTURE_DELETE: &str = "/admin/page/picture/delete";
pub const ADMIN_PAGE_HTML: &str = "/admin/page/html";
pub const ADMIN_PAGE_HTML_VERSION: &str = "/admin/page/html/version";
pub const ADMIN_PAGE_HTML_DOWNLOAD: &str = "/admin/page/html/download";
/// Allowing an outside site for a page, subdomain or own Home (#464).
pub const ADMIN_OUTSIDE_ALLOW: &str = "/admin/outside/allow";
pub const ADMIN_OUTSIDE_STOP: &str = "/admin/outside/stop";
/// The Home backdrops (#461): `/home-backdrops/1` to `/home-backdrops/6`.
pub const HOME_BACKDROPS_PREFIX: &str = "/home-backdrops/";
pub const ADMIN_OUTSIDE_KEEP_LOCAL: &str = "/admin/outside/keep-local";
pub const ADMIN_LANDING: &str = "/admin/landing";
pub const ADMIN_LANDING_GROUPS: &str = "/admin/landing/groups";
pub const ADMIN_LANDING_HTML: &str = "/admin/landing/html";
pub const ADMIN_LANDING_MAKE: &str = "/admin/landing/make";
pub const ADMIN_LANDING_AI_RULES: &str = "/admin/landing/ai-rules";
pub const ADMIN_LANDING_BACKDROPS: &str = "/admin/landing/backdrops";
pub const DASHBOARD: &str = "/dashboard";
/// Makes a board someone's own home, or goes back to the usual one.
pub const DASHBOARD_HOME: &str = "/dashboard/home";
pub const DASHBOARD_STATUS: &str = "/dashboard/status";
/// A board's own stylesheet: its layouts and where its items sit (step 48).
pub const DASHBOARD_CSS: &str = "/dashboard/board.css";
/// A board's background picture.
pub const DASHBOARD_PICTURE: &str = crate::boards::pictures::ADDRESS;
/// Uploads or removes it.
pub const ADMIN_BOARD_PICTURE: &str = "/admin/board/picture";
pub const ADMIN_BOARD_PICTURE_REMOVE: &str = "/admin/board/picture/remove";
/// Edit mode's save: the whole board at once, as a JSON file (step 48, 64b).
pub const ADMIN_BOARD_SAVE: &str = "/admin/board/save";
/// One item's settings page (step 48).
pub const ADMIN_BOARD_ITEM: &str = "/admin/board/item";
/// Step 48 (64b): one change from the board's no-JavaScript forms.
pub const ADMIN_BOARD_EDIT: &str = "/admin/board/edit";
/// One card as edit mode would show it, and its settings (`admin_board_card`).
pub const ADMIN_BOARD_CARD: &str = "/admin/board/card";
/// Asks before removing an item without JavaScript.
pub const ADMIN_BOARD_REMOVE: &str = "/admin/board/remove";
/// Search, as a page and as the dialog's JSON (step 48, 64g).
pub const SEARCH: &str = "/search";
pub const SEARCH_JSON: &str = "/search.json";
pub const ADMIN_SEARCH: &str = "/admin/search-engines";
pub const ADMIN_SEARCH_DELETE: &str = "/admin/search-engines/delete";
/// Ticks a box in a notebook item (step 48, 64e).
pub const ADMIN_BOARD_TASK: &str = "/admin/board/task";
/// A board's settings page (step 48, 64d).
pub const ADMIN_BOARD_SETTINGS: &str = "/admin/board/settings";
/// Each layout's columns, on Board settings.
pub const ADMIN_BOARD_COLUMNS: &str = "/admin/board/columns";
pub const ADMIN_DASHBOARDS: &str = "/admin/dashboards";
/// Apps every board can show (step 48, 64c).
pub const ADMIN_BOARD_APPS: &str = "/admin/board-apps";
pub const ADMIN_BOARD_APPS_DELETE: &str = "/admin/board-apps/delete";
pub const ADMIN_BOARD_APPS_TEST: &str = "/admin/board-apps/test";
/// The same for an app on dashboards.
pub const ADMIN_BOARD_APPS_ICON: &str = "/admin/board-apps/icon";
pub const ADMIN_DASHBOARD_DELETE: &str = "/admin/dashboards/delete";
/// Asks for every connected item to be read again now.
pub const ADMIN_BOARD_REFRESH: &str = "/admin/dashboards/refresh";

/// What an item's apps can be asked to do (step s64).
pub const ADMIN_BOARD_ACTIONS: &str = "/admin/dashboards/actions";
pub const ADMIN_DASHBOARD: &str = "/admin/dashboard";
pub const ADMIN_TILE_ADD: &str = "/admin/dashboard/tile/add";
pub const ADMIN_TILE_SAVE: &str = "/admin/dashboard/tile";
pub const ADMIN_TILE_DELETE: &str = "/admin/dashboard/tile/delete";
pub const ADMIN_TILE_MOVE: &str = "/admin/dashboard/tile/move";
pub const ADMIN_TILE_SIZE: &str = "/admin/dashboard/tile/size";
pub const ADMIN_TILE_ICON: &str = "/admin/dashboard/tile/icon";
/// A widget tile's history of numbers (step 49b).
pub const ADMIN_TILE_HISTORY: &str = "/admin/dashboard/tile/history";
/// Adding and deleting a number's alert rules (step 49c).
pub const ADMIN_TILE_RULE_ADD: &str = "/admin/dashboard/tile/rule/add";
pub const ADMIN_TILE_RULE_DELETE: &str = "/admin/dashboard/tile/rule/delete";
pub const ADMIN_TILE_ICON_PICK: &str = "/admin/dashboard/tile/icon/pick";
pub const ADMIN_TILE_ICON_UPLOAD: &str = "/admin/dashboard/tile/icon/upload";
pub const ADMIN_TILE_ICON_ADDRESS: &str = "/admin/dashboard/tile/icon/address";
pub const ADMIN_TILE_ICON_WEBSITE: &str = "/admin/dashboard/tile/icon/website";
/// A tile's icon, for anyone who may see the tile.
pub const TILE_ICON: &str = "/dashboard/tile-icon";
/// A line's picture on a board item (widget faces, part 4).
pub const LINE_PICTURE: &str = "/dashboard/line-picture";
pub const ADMIN_TILES_ARRANGE: &str = "/admin/dashboard/arrange";
/// "Get more themes" (0.0.6).
pub const ADMIN_LOOK_MORE: &str = "/admin/look/more";
pub const ADMIN_LOOK_MORE_PICTURE: &str = "/admin/look/more/picture";
pub const ADMIN_LOOK_MORE_GET: &str = "/admin/look/more/get";
pub const ADMIN_LOOK_MORE_REMOVE: &str = "/admin/look/more/remove";
pub const ADMIN_LOOK_CSS: &str = "/admin/look/css";
pub const ADMIN_LOOK_CSS_REMOVE: &str = "/admin/look/css/remove";
pub const ADMIN_USER_NEW: &str = "/admin/users/new";
/// Users, Groups tab.
pub const ADMIN_GROUPS: &str = "/admin/users/groups";
pub const ADMIN_GROUP_DELETE: &str = "/admin/users/groups/delete";
/// Users, Page access tab: who can open each page, subdomain and dashboard.
pub const ADMIN_PAGE_ACCESS: &str = "/admin/users/access";
pub const ADMIN_SETTINGS: &str = "/admin/settings";
pub const ADMIN_SETTINGS_UPDATES: &str = "/admin/settings/updates";
pub const ADMIN_SETTINGS_UPDATES_CHECK: &str = "/admin/settings/updates/check";
pub const ADMIN_UPDATES_HIDE: &str = "/admin/updates/hide";
pub const ADMIN_ANNOUNCEMENTS: &str = "/admin/announcements";
pub const ADMIN_ANNOUNCEMENTS_MASTODON: &str = "/admin/announcements/mastodon";
pub const ADMIN_ANNOUNCEMENTS_END: &str = "/admin/announcements/end";
pub const ADMIN_ANNOUNCEMENTS_DELETE: &str = "/admin/announcements/delete";
pub const ADMIN_MAINTENANCE: &str = "/admin/maintenance";
pub const ADMIN_FEATURES: &str = "/admin/features";
pub const ADMIN_MAINTENANCE_SITE: &str = "/admin/maintenance/site";
pub const ADMIN_MAINTENANCE_OFF: &str = "/admin/maintenance/off";
pub const ADMIN_VISITS: &str = "/admin/visits";
/// The privacy notice (job 8), and what saves an OK and the admin's part.
pub const PRIVACY: &str = "/privacy";
pub const PRIVACY_OK: &str = "/privacy/ok";
pub const PRIVACY_CHOICE: &str = "/privacy/choice";
pub const PRIVACY_APP: &str = "/admin/privacy/app";
pub const ACCOUNT_PLACES: &str = "/account/places";
pub const ADMIN_USER_PLACES: &str = "/admin/users/places";
pub const PRIVACY_ADMIN: &str = "/admin/privacy";
pub const ADMIN_VISITS_FUNNELS: &str = "/admin/visits/funnels";
/// Counted links (job 7): `/go/<name>`.
pub const GO_PREFIX: &str = "/go/";
pub const ADMIN_MAP: &str = "/admin/map";
/// Where the Streams view's script asks for the list again.
pub const ADMIN_MAP_PLAYING: &str = "/admin/map/playing";
/// Where the stream history switch and the home form send.
pub const ADMIN_MAP_STREAMS: &str = "/admin/map/streams";
pub const ADMIN_MAP_HOME: &str = "/admin/map/home";
pub const ADMIN_SIGN_IN_MESSAGE: &str = "/admin/settings/sign-in-message";
pub const ADMIN_SETTINGS_LOGO: &str = "/admin/settings/logo";
pub const ADMIN_SETTINGS_LOGO_REMOVE: &str = "/admin/settings/logo/remove";
pub const ADMIN_SETTINGS_NOT_FOUND: &str = "/admin/settings/not-found";
pub const ADMIN_REDIRECTS: &str = "/admin/redirects";
pub const ADMIN_REDIRECTS_DELETE: &str = "/admin/redirects/delete";
pub const ACCOUNT_DATA: &str = "/account/data";
pub const ACCOUNT_DELETE: &str = "/account/delete";
pub const ADMIN_ACTIVITY: &str = "/admin/activity";
/// Activity → Alerts (#619): every alert, with its whole message.
pub const ADMIN_ACTIVITY_ALERTS: &str = "/admin/activity/alerts";
pub const ADMIN_CADDY: &str = "/admin/caddy";
pub const ADMIN_CADDY_FOUND: &str = "/admin/caddy/found";
pub const ADMIN_CADDYFILE: &str = "/admin/caddy/file";
pub const ADMIN_CADDYFILE_TEXT: &str = "/admin/caddy/file/text";
pub const ADMIN_CADDYFILE_PREVIEW: &str = "/admin/caddy/file/preview";
pub const ADMIN_CADDYFILE_SAVE: &str = "/admin/caddy/file/save";
pub const ADMIN_CADDY_ADMIN_HOME_ONLY: &str = "/admin/caddy/admin-home-only";
pub const ADMIN_CADDY_STRICT_LIMITS: &str = "/admin/caddy/strict-limits";
/// The access log for GeoMetrikks, on or off (GeoMetrikks part 2).
pub const ADMIN_CADDY_ACCESS_LOG: &str = "/admin/caddy/access-log";
pub const ADMIN_CADDY_SAFETY_HEADERS: &str = "/admin/caddy/safety-headers";
/// Extra Caddy lines for Bottleship's own address (Setup C, task 4).
pub const ADMIN_CADDY_OWN_EXTRA: &str = "/admin/caddy/own-extra";
pub const ADMIN_CADDY_TUNNEL: &str = "/admin/caddy/tunnel";
/// Pages' Subdomains tab: every subdomain, for an app running on the server
/// or an uploaded website, and "Add a subdomain" (2026-11-20).
pub const ADMIN_SUBDOMAINS: &str = "/admin/pages/subdomains";
/// The second step of adding a subdomain: `?kind=app` or `?kind=website`.
pub const ADMIN_SUBDOMAIN_NEW: &str = "/admin/pages/subdomains/new";
/// One app's settings (GET), saving them (POST).
pub const ADMIN_APP: &str = "/admin/pages/subdomains/app";
pub const ADMIN_APP_ADD: &str = "/admin/pages/subdomains/app/add";
pub const ADMIN_BACKUPS: &str = "/admin/backups";
pub const ADMIN_BACKUPS_PASSPHRASE: &str = "/admin/backups/passphrase";
pub const ADMIN_BACKUPS_SCHEDULE: &str = "/admin/backups/schedule";
pub const ADMIN_BACKUPS_DOWNLOAD: &str = "/admin/backups/download";
pub const ADMIN_APP_DELETE: &str = "/admin/pages/subdomains/app/delete";
/// Tries again to get an app's icon (#673).
pub const ADMIN_APP_ICON: &str = "/admin/pages/subdomains/app/icon";
/// Tick several entries: the question before deleting or moving them.
pub const ADMIN_APPS_ORGANISE: &str = "/admin/pages/subdomains/organise";
pub const ADMIN_APPS_DELETE_MANY: &str = "/admin/pages/subdomains/delete-many";
pub const ADMIN_APPS_MOVE_MANY: &str = "/admin/pages/subdomains/move-many";
pub const ADMIN_CADDY_DOMAIN: &str = "/admin/caddy/domain";
pub const ADMIN_CADDY_DOMAIN_TAKE_OVER: &str = "/admin/caddy/domain/take-over";
pub const ADMIN_CADDY_SEND: &str = "/admin/caddy/send";
pub const ADMIN_CADDY_WRITE_ONLY: &str = "/admin/caddy/write-only";
pub const ADMIN_CADDY_ONLINE: &str = "/admin/caddy/online";
/// The Proxy page with Traefik picked.
pub const TRAEFIK_SIDE: &str = "/admin/caddy?proxy=traefik";
pub const ADMIN_TRAEFIK_LOOK: &str = "/admin/caddy/traefik/look";
pub const ADMIN_TRAEFIK_AGAIN: &str = "/admin/caddy/traefik/again";
pub const ADMIN_TRAEFIK_USE: &str = "/admin/caddy/traefik/use";
pub const ADMIN_TRAEFIK_STOP: &str = "/admin/caddy/traefik/stop";
pub const ADMIN_CADDY_OTHER_PROXIES: &str = "/admin/caddy/other-proxies";
pub const ADMIN_CADDY_OFFLINE: &str = "/admin/caddy/offline";
pub const ADMIN_CADDY_OUTSIDE_CHECK: &str = "/admin/caddy/outside-check";
pub const ADMIN_CADDY_FORGET_CHECK: &str = "/admin/caddy/forget-check";
/// Step 28: mark the edge warnings seen, and "a proxy stands before Caddy".
pub const ADMIN_CADDY_EDGE_SEEN: &str = "/admin/caddy/edge-seen";
pub const ADMIN_CADDY_FRONT_PROXY: &str = "/admin/caddy/front-proxy";
pub const ADMIN_CADDY_NEW_KEY: &str = "/admin/caddy/new-key";
pub const ADMIN_CADDY_SELF_TEST: &str = "/admin/caddy/self-test";
pub const ADMIN_CADDY_PIHOLE: &str = "/admin/caddy/pihole";
/// App connections (step 29).
pub const ADMIN_CONNECTIONS: &str = "/admin/connections";
/// The Apps page's tab of apps seen running on the hosts.
pub const ADMIN_CONNECTIONS_FOUND: &str = "/admin/connections?tab=found";
/// Integrations (step 31).
pub const ADMIN_INTEGRATIONS: &str = "/admin/integrations";
pub const ADMIN_INTEGRATIONS_SWITCH: &str = "/admin/integrations/switch";
pub const ADMIN_CUSTOM_API: &str = "/admin/integrations/custom";
pub const ADMIN_CUSTOM_API_REMOVE: &str = "/admin/integrations/custom/remove";
pub const ADMIN_CONNECTIONS_EDIT: &str = "/admin/connections/edit";
pub const ADMIN_CONNECTIONS_SAVE: &str = "/admin/connections/save";
pub const ADMIN_CONNECTIONS_REMOVE: &str = "/admin/connections/remove";
pub const ADMIN_CONNECTIONS_ZONES: &str = "/admin/connections/zones";
pub const ADMIN_CONNECTIONS_CHECK: &str = "/admin/connections/check";
pub const ADMIN_CONNECTIONS_TEST: &str = "/admin/connections/test";
pub const ADMIN_FOUND_HIDE: &str = "/admin/connections/hide";
pub const ADMIN_FOUND_UNHIDE: &str = "/admin/connections/unhide";
pub const ADMIN_CADDY_PIHOLE_SEND: &str = "/admin/caddy/pihole/send";
pub const ADMIN_CADDY_PIHOLE_REMOVE: &str = "/admin/caddy/pihole/remove";
/// The self-tests on the Caddy page.
pub const ADMIN_CADDY_SELF_TEST_PLACE: &str = "/admin/caddy?tab=checks#self-test-heading";
/// The edge warnings on the Caddy page.
pub const ADMIN_CADDY_EDGE_PLACE: &str = "/admin/caddy?tab=checks#edge-heading";
pub const ADMIN_UNBLOCK: &str = "/admin/activity/unblock";
/// Adding a website subdomain with its first upload.
pub const ADMIN_SITE_ADD: &str = "/admin/pages/subdomains/website/add";
/// One website subdomain (`?id=`).
pub const ADMIN_SITE: &str = "/admin/pages/subdomains/website";
pub const ADMIN_SITE_UPLOAD: &str = "/admin/pages/subdomains/website/upload";
pub const ADMIN_SITE_USE_VERSION: &str = "/admin/pages/subdomains/website/use-version";
pub const ADMIN_SITE_DELETE: &str = "/admin/pages/subdomains/website/delete";

/// Sends the browser to another page after a form. `303 See Other` makes the
/// browser fetch the next page with a plain GET, so refreshing it never
/// sends the form again.
pub fn redirect(to: &str) -> Response {
    // Built here rather than with axum's `Redirect::to`, which panics on a
    // value that can't be a header (a line break from a form, say); with
    // `panic = "abort"` that would stop the whole server. Anything that
    // can't be a header goes home instead.
    let location = HeaderValue::from_str(to).unwrap_or(HeaderValue::from_static("/"));
    (StatusCode::SEE_OTHER, [(LOCATION, location)]).into_response()
}

/// Adds a `Set-Cookie` header to an answer.
pub fn with_cookie(mut response: Response, cookie: &str) -> Response {
    // A cookie Bottleship builds is always plain text. If it somehow weren't, no
    // cookie is better than a broken one.
    if let Ok(value) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

/// The answer with a status other than the usual 200 (too many tries, say).
pub fn with_status(status: StatusCode, response: Response) -> Response {
    (status, response).into_response()
}

/// Logs the browser in: the cookie for the new session, and the old session
/// (if the browser had one) ended so it can't be picked up later.
///
/// Returns the cookie to set.
pub async fn start_session(
    context: &crate::web::Context,
    done: &LoggedIn,
    previous: Option<&SessionToken>,
    way: crate::privacy::places::Way,
) -> Result<String, AuthError> {
    let state = &context.state;
    if let Some(previous) = previous {
        state.auth.log_out(previous.as_str()).await?;
    }
    // The city, for the Map, if it is keeping places (#517).
    crate::streams::events::note(
        crate::streams::events::Kind::SignIn,
        context.from,
        Some(done.session.account_id().get()),
        way.word(),
    );
    // Where this sign-in came from, for the person's own page (privacy
    // decision 9). A failed note never stops the sign-in.
    let seen = crate::privacy::places::Seen {
        device: crate::visits::device_name(&context.agent),
        app: way.word(),
        country: state.visits.country_of(context.from),
    };
    let (account, from, at) = (
        done.session.account_id().get(),
        context.from,
        crate::web::now(),
    );
    if let Err(error) = state
        .db
        .call(move |db| {
            // Asked first: the row written next would make it known.
            let new = crate::privacy::places::is_new(db, account, from, seen.country.as_deref())?;
            crate::privacy::places::note(db, account, from, &seen, at)?;
            if new {
                crate::alerts::member_signed_in_from_new(db, account, at)?;
            }
            Ok(())
        })
        .await
    {
        crate::web::log_problem(&AuthError::Db(error));
    }
    let exposure = state.auth.exposure().await?;
    Ok(session_cookie(exposure, &done.token))
}

/// The cookie that clears a browser's login, in the current mode.
pub async fn end_session_cookie(state: &AppState) -> Result<String, AuthError> {
    let exposure: Exposure = state.auth.exposure().await?;
    Ok(clear_session_cookie(exposure))
}

/// The page for "Bottleship itself hit a problem" (the database failed, say). The
/// detail goes to the server's log, never to the browser.
pub fn server_error(error: AuthError) -> Response {
    crate::web::log_problem(&error);
    error_page()
}

/// The "something went wrong" page, for a problem the caller has already
/// logged in its own words.
pub fn error_page() -> Response {
    let ui = Ui::current();
    let admin = ui.shell.who == crate::web::shell::Who::Admin;
    let main = html! {
        h1 { (ui.t(Text::ServerErrorTitle)) }
        p { (ui.t(Text::ServerErrorBody)) }
        // The server's log is only for admins; everyone signed in can tell
        // them (#467, #468).
        @if admin {
            p { (ui.t(Text::ServerErrorAdminLog)) }
        }
        @if ui.shell.signed_in() {
            p { a href=(report_from(&ui.here)) { (ui.t(Text::ServerErrorReport)) } }
        }
        p { a href=(HOME) { (ui.t(Text::BackToStart)) } }
    };
    with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        page(&ui, Text::ServerErrorTitle, false, main),
    )
}

/// The Report page, with the page the person was on filled in (#468).
pub fn report_from(here: &str) -> String {
    let page = crate::reports::tidy_page(here);
    if page.is_empty() || page.starts_with(REPORT) {
        REPORT.to_string()
    } else {
        [REPORT, "?page=", &crate::web::form::percent_encode(&page)].concat()
    }
}

/// Where the old "settings" address leads: the Settings overview.
pub const SETTINGS: &str = "/settings";
/// A tab of Appearance since 2026-12-14; the address stays.
pub const ADMIN_BRANDING: &str = "/admin/branding";
/// The Theme Template tab of Appearance (0.0.5).
pub const ADMIN_LOOK_TEMPLATE: &str = "/admin/look/template";
pub const ADMIN_LOOK_TEMPLATE_NEW: &str = "/admin/look/template/new";
pub const ADMIN_LOOK_TEMPLATE_EDIT: &str = "/admin/look/template/edit";
pub const ADMIN_LOOK_TEMPLATE_SAVE: &str = "/admin/look/template/save";
pub const ADMIN_LOOK_TEMPLATE_ALL: &str = "/admin/look/template/all";
pub const ADMIN_LOOK_TEMPLATE_SAMPLE: &str = "/admin/look/template/sample.css";
pub const ADMIN_LOOK_TEMPLATE_COLOURS: &str = "/admin/look/template/colours";
pub const ADMIN_LOOK_TEMPLATE_PICTURE: &str = "/admin/look/template/picture";
pub const ADMIN_LOOK_TEMPLATE_PICTURE_REMOVE: &str = "/admin/look/template/picture/remove";
pub const ADMIN_LOOK_TEMPLATE_PICTURE_SHOWN: &str = "/admin/look/template/shown";
pub const ADMIN_LOOK_TEMPLATE_APPLY: &str = "/admin/look/template/apply";
pub const ADMIN_LOOK_TEMPLATE_COPY: &str = "/admin/look/template/copy";
pub const ADMIN_LOOK_TEMPLATE_DELETE: &str = "/admin/look/template/delete";
pub const ADMIN_LOOK_TEMPLATE_EXPORT: &str = "/admin/look/template/export";
pub const ADMIN_LOOK_TEMPLATE_IMPORT: &str = "/admin/look/template/import";
pub const ADMIN_BRANDING_ICON: &str = "/admin/branding/icon";
pub const ADMIN_BRANDING_ICON_REMOVE: &str = "/admin/branding/icon/remove";
pub const ADMIN_SETTINGS_ICONS: &str = "/admin/settings/icons";
/// Settings → General: the "What's new" window on or off for everyone (#491).
pub const ADMIN_SETTINGS_WHATS_NEW: &str = "/admin/settings/whats-new";
/// Every version's "What's new" notes (#491).
pub const WHATS_NEW: &str = "/whats-new";
/// The welcome guide a new member sees after joining.
pub const WELCOME: &str = "/welcome";
/// Where an admin writes it.
pub const ADMIN_WELCOME: &str = "/admin/welcome";
/// Invites → Join pages (the steps people read), its preview and its file.
pub const ADMIN_JOIN_PAGES: &str = "/admin/invites/join-pages";
pub const ADMIN_JOIN_PAGES_PREVIEW: &str = "/admin/invites/join-pages/preview";
pub const ADMIN_JOIN_PAGES_EXPORT: &str = "/admin/invites/join-pages/export";
/// **Got it** in the "What's new" window.
pub const WHATS_NEW_SEEN: &str = "/account/whats-new/seen";
/// A person's own "What's new" switch.
pub const ACCOUNT_WHATS_NEW: &str = "/account/whats-new";
/// Pages' Menu tab: what is in the sidebar, and in what order.
pub const ADMIN_SIDEBAR: &str = "/admin/pages/menu";
pub const ADMIN_SIDEBAR_SAVE: &str = "/admin/pages/menu/save";
pub const ADMIN_SIDEBAR_MOVE: &str = "/admin/pages/menu/move";
pub const ADMIN_SIDEBAR_LINK: &str = "/admin/pages/menu/link";
pub const ADMIN_SIDEBAR_LINK_DELETE: &str = "/admin/pages/menu/link/delete";
pub const ADMIN_SIDEBAR_ICON: &str = "/admin/pages/menu/icon";
pub const ADMIN_SIDEBAR_ICON_PICK: &str = "/admin/pages/menu/icon/pick";
pub const ADMIN_SIDEBAR_ICON_UPLOAD: &str = "/admin/pages/menu/icon/upload";
pub const ADMIN_SIDEBAR_ICON_ADDRESS: &str = "/admin/pages/menu/icon/address";
pub const ADMIN_SIDEBAR_ICON_WEBSITE: &str = "/admin/pages/menu/icon/website";
/// A library icon's picture to look at while choosing, then `<name>`. Admins only.
pub const ADMIN_ICON_PREVIEW: &str = "/admin/icon-preview/";
/// A kept icon's address is this, then `selfhst/<name>` or `upload/<number>`.
pub const ICON_PREFIX: &str = "/icon/";

/// The settings pages, in named groups, each with its icon. The settings
/// menu and the Settings overview both read this list, so a new admin page is
/// added in one place.
/// One settings page: its address, its short name, and its icon.
pub type AdminLink = (&'static str, Text, &'static str);

/// The settings pages of one site, in the menu's group for that site. Each
/// takes `?site=<number>` (see [`crate::web::site_scope`]).
pub const SITE_NAV: &[AdminLink] = &[
    (ADMIN_HUB_SITE, Text::AdminSiteDetailsLink, "info"),
    (ADMIN_LANDING, Text::AdminLandingLink, "house"),
    (
        ADMIN_DASHBOARDS,
        Text::AdminDashboardsLink,
        "layout-dashboard",
    ),
    (ADMIN_PAGES, Text::AdminPagesLink, "file-text"),
    (ADMIN_LOOK, Text::AdminLookLink, "palette"),
    (
        ADMIN_ANNOUNCEMENTS,
        Text::AdminAnnouncementsLink,
        "megaphone",
    ),
    (
        ADMIN_REDIRECTS,
        Text::AdminRedirectsLink,
        "arrow-right-left",
    ),
];

/// The shared groups of the settings menu, below the site groups.
pub const ADMIN_NAV: &[(Text, &[AdminLink])] = &[
    // What belongs to every site at once.
    (
        Text::AdminGroupAllSites,
        &[
            // The menu adds the unread count to this one (see
            // `shell::settings_menu`).
            (ADMIN_MESSAGES, Text::AdminMessagesLink, "inbox"),
            (
                ADMIN_COLLECTIONS,
                Text::AdminCollectionsLink,
                "list-ordered",
            ),
            (ADMIN_SEARCH, Text::AdminSearchLink, "search"),
        ],
    ),
    (
        Text::AdminGroupPeople,
        &[
            // Users has tabs: Users, Groups and Page access.
            (ADMIN_USERS, Text::AdminUsersLink, "users"),
            // Invites has its own tabs: Invites, Join pages, Apps and
            // Members (2026-12-18: everything Wizarr does, admin only).
            (ADMIN_INVITES, Text::AdminInvitesLink, "user-plus"),
            (ADMIN_REPORTS, Text::AdminReportsLink, "ticket"),
            (ADMIN_APP_ACCESS, Text::AdminAppAccessLink, "lock"),
            // Sign-in options holds Jellyfin and Plex too.
            (ADMIN_LOGINS, Text::AdminLoginsLink, "key-round"),
        ],
    ),
    (
        Text::AdminGroupConnections,
        &[
            (ADMIN_CADDY, Text::AdminCaddyLink, "server"),
            (ADMIN_CLOUDFLARE, Text::AdminCloudflareLink, "globe"),
            (ADMIN_NETWORK, Text::AdminNetworkLink, "network"),
            (ADMIN_CONNECTIONS, Text::AdminConnectionsLink, "layout-grid"),
            (ADMIN_UPTIME, Text::AdminUptimeLink, "activity"),
            (ADMIN_MACHINES, Text::AdminMachinesLink, "cpu"),
            (ADMIN_CONTAINERS, Text::AdminContainersLink, "box"),
            (ADMIN_SECURITY, Text::AdminSecurityLink, "shield-check"),
            (ADMIN_MAIL, Text::AdminMailLink, "mail"),
            // Moving from Organizr and the like (#481, 2026-12-06: Organizr
            // has no dashboard, so this isn't under Dashboards).
            (ADMIN_IMPORT, Text::AdminImportLink, "download"),
        ],
    ),
    (
        Text::AdminGroupSystem,
        &[
            (ADMIN_SETTINGS, Text::AdminSettingsLink, "settings"),
            // Each admin's own menu (#324): what it holds lives in Settings,
            // not in the menu itself (2026-11-26).
            (ADMIN_MENU, Text::AdminMenuLink, "list-ordered"),
            (ADMIN_PLUGINS, Text::AdminPluginsLink, "plug"),
            (ADMIN_TOKENS, Text::AdminTokensLink, "ticket"),
            (ADMIN_BACKUPS, Text::AdminBackupsLink, "database-backup"),
            (ADMIN_ALERTS_PAGE, Text::AdminNotificationsLink, "bell"),
            // Activity and Visitors are not here: they are tabs of Activity,
            // a menu item (2026-12-18: key features don't hide in Settings).
            (ADMIN_MAINTENANCE, Text::AdminMaintenanceLink, "wrench"),
        ],
    ),
];

/// Pages that moved out of Settings into the menu but are still found by the
/// search: Activity's tabs (2026-12-18).
pub const MENU_PAGES: &[AdminLink] = &[
    (ADMIN_ACTIVITY, Text::AdminActivityLink, "history"),
    (ADMIN_VISITS, Text::AdminVisitsLink, "chart-column"),
];

/// One line saying what a settings page holds, for the Settings start page
/// and its search (design critique 2026-11-28).
pub fn setting_hint(link: Text) -> Option<Text> {
    Some(match link {
        Text::AdminSiteDetailsLink => Text::SettingsHintDetails,
        Text::AdminLandingLink => Text::SettingsHintLanding,
        Text::AdminDashboardsLink => Text::SettingsHintDashboards,
        Text::AdminPagesLink => Text::SettingsHintPages,
        Text::AdminLookLink => Text::SettingsHintLook,
        Text::AdminAnnouncementsLink => Text::SettingsHintNotices,
        Text::AdminRedirectsLink => Text::SettingsHintRedirects,
        Text::AdminMessagesLink => Text::SettingsHintInbox,
        Text::AdminCollectionsLink => Text::SettingsHintTables,
        Text::AdminSearchLink => Text::SettingsHintSearch,
        Text::AdminUsersLink => Text::SettingsHintUsers,
        Text::AdminInvitesLink => Text::SettingsHintInvites,
        Text::AdminReportsLink => Text::SettingsHintReports,
        Text::AdminAppAccessLink => Text::SettingsHintAppAccess,
        Text::AdminLoginsLink => Text::SettingsHintLogins,
        Text::AdminCaddyLink => Text::SettingsHintProxy,
        Text::AdminCloudflareLink => Text::SettingsHintCloudflare,
        Text::AdminNetworkLink => Text::SettingsHintNetwork,
        Text::AdminConnectionsLink => Text::SettingsHintConnections,
        Text::AdminUptimeLink => Text::SettingsHintUptime,
        Text::AdminMachinesLink => Text::SettingsHintMachines,
        Text::AdminContainersLink => Text::SettingsHintContainers,
        Text::AdminSecurityLink => Text::SettingsHintSecurity,
        Text::AdminMailLink => Text::SettingsHintMail,
        Text::AdminImportLink => Text::SettingsHintImport,
        Text::AdminSettingsLink => Text::SettingsHintGeneral,
        Text::AdminMenuLink => Text::SettingsHintMenu,
        Text::AdminPluginsLink => Text::SettingsHintPlugins,
        Text::AdminTokensLink => Text::SettingsHintTokens,
        Text::AdminBackupsLink => Text::SettingsHintBackups,
        Text::AdminNotificationsLink => Text::SettingsHintNotifications,
        Text::AdminActivityLink => Text::SettingsHintActivity,
        Text::AdminVisitsLink => Text::SettingsHintVisits,
        Text::AdminMaintenanceLink => Text::SettingsHintMaintenance,
        Text::AdminFeaturesLink => Text::SettingsHintFeatures,
        _ => return None,
    })
}

/// Whether the settings link to `path` is shown: the pages of an optional
/// feature that is switched off are hidden (#301), and so are pages only a
/// paired machine's Ghostship fills until one allows them (stage 3).
/// Settings → Host settings always shows: it is where pairing happens.
pub fn shown(
    features: &crate::features::Features,
    ghostship: &crate::machines::reach::GhostshipReach,
    path: &str,
) -> bool {
    match path {
        ADMIN_SECURITY => features.security,
        ADMIN_CONTAINERS => ghostship.allows("containers"),
        ADMIN_MESSAGES => features.contact,
        _ => true,
    }
}

/// `Some("page")` when `path` is the page being shown (or a page inside it).
pub fn current(ui: &Ui, path: &str) -> Option<&'static str> {
    let here = ui.here.split('?').next().unwrap_or("");
    let inside =
        path != ADMIN_HOME && here.starts_with(path) && here[path.len()..].starts_with('/');
    (here == path || inside).then_some("page")
}

/// A form button that carries one value along, such as which session to end.
pub fn button_with_value(
    ui: &Ui,
    action: &str,
    name: &'static str,
    value: &str,
    text: Text,
    context: Option<(Text, &str)>,
) -> Markup {
    html! {
        form method="post" action=(action) {
            (hidden_field(name, value))
            (secondary_button(ui, text, context))
        }
    }
}

/// The page's problem for `field`, if it has one.
pub fn problem_for(problems: &[Problem], field: &str) -> Option<Text> {
    problems
        .iter()
        .find(|problem| problem.field == field)
        .map(|problem| problem.text)
}

/// What a form sent for `name`, or nothing.
pub fn answer<'a>(answers: &'a FormAnswers, name: &str) -> &'a str {
    answers.get(name).unwrap_or("")
}

/// The sign-in page, set to come back to `here` afterwards.
pub fn sign_in_then(here: &str) -> String {
    format!(
        "{}?next={}",
        SIGN_IN,
        crate::web::form::percent_encode(here)
    )
}

/// Whether this browser's sign-in used two-factor, as a page's forms need.
pub fn two_step(context: &Context) -> bool {
    matches!(context.session, Some(crate::auth::Session::TwoStepAdmin(_)))
}

/// The account page's two-factor part, set to lead back to `page` once it is
/// set up (#631).
pub fn set_up_two_factor(page: &str) -> String {
    match next_page(page) {
        Some(page) => [
            ACCOUNT,
            "?then=",
            &crate::web::form::percent_encode(&page),
            "#two-factor-heading",
        ]
        .concat(),
        None => [ACCOUNT, "#two-factor-heading"].concat(),
    }
}

/// Where to go after signing in: a page on Bottleship itself, never another
/// address (`//elsewhere` would send the browser away). `None` for nothing
/// or something doubtful, which means the usual start page.
pub fn next_page(asked: &str) -> Option<String> {
    let safe = crate::sites::visitors::safe_return_path(asked);
    (!asked.is_empty() && safe == asked).then_some(safe)
}

/// What a visitor sees when a page is not for them. The status code is the
/// honest one (401 signed out, 403 not allowed), and the page always offers a
/// way on, so nobody is left at a dead end.
pub fn denied_page(denied: AccessDenied) -> Response {
    let ui = Ui::current();
    let (status, title, body, link) = match denied {
        AccessDenied::SignInRequired => (
            StatusCode::UNAUTHORIZED,
            Text::SignInRequiredTitle,
            Text::SignInRequiredBody,
            (sign_in_then(&ui.here), Text::GoToSignIn),
        ),
        AccessDenied::NotAllowed => (
            StatusCode::FORBIDDEN,
            Text::NotAllowedTitle,
            Text::NotAllowedBody,
            (ACCOUNT.to_string(), Text::NavAccount),
        ),
        AccessDenied::SecondStepRequired => (
            StatusCode::FORBIDDEN,
            Text::SecondStepRequiredTitle,
            Text::SecondStepRequiredBody,
            (set_up_two_factor(&ui.came_from), Text::SetUpTwoFactorLink),
        ),
    };
    if denied == AccessDenied::SecondStepRequired
        && let Some((title, reason, lead)) = two_factor_page(&ui, &ui.here)
    {
        // The page's own name and its own reason, with the way out inside
        // the box: the same pattern as the pages that show their forms
        // switched off (design review 2026-11-23, #201).
        // Its page head too, so a locked page still says what it is for (#234).
        let main = html! {
            (crate::web::ui::page_head(&ui, &ui.t(title), crate::web::ui::PageHead::lead(lead)))
            (crate::web::ui::two_factor_gate(&ui, reason))
        };
        return with_status(status, page(&ui, title, false, main));
    }
    let main = html! {
        h1 { (ui.t(title)) }
        p { (ui.t(body)) }
        p { a href=(link.0) { (ui.t(link.1)) } }
    };
    with_status(status, page(&ui, title, false, main))
}

/// The name, the reason and the lead for a settings page that only an admin
/// signed in with two-factor may open, from its address (`here` may carry a
/// query). `None` for any other address, which gets the general "Two-factor
/// needed".
fn two_factor_page(ui: &Ui, here: &str) -> Option<(Text, Text, String)> {
    let path = here.split(['?', '#']).next().unwrap_or(here);
    let under = |base: &str| {
        path == base
            || path
                .strip_prefix(base)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    if under(ADMIN_PLUGINS) {
        Some((
            Text::PluginsTitle,
            Text::PluginsNeedTwoStep,
            ui.t(Text::PluginsIntro).into_owned(),
        ))
    } else if under(ADMIN_MACHINES) || under(ADMIN_MACHINE) {
        Some((
            Text::AdminMachinesLink,
            Text::MachinesNeedTwoStep,
            crate::machines::words::INTRO.to_string(),
        ))
    } else if under(ADMIN_CONTAINERS) {
        Some((
            Text::AdminContainersLink,
            Text::ContainersNeedTwoStep,
            crate::machines::words::MAP_INTRO.to_string(),
        ))
    } else {
        None
    }
}

/// Whether this admin is the Admin (the owner). Read the narrow way: a
/// problem reading it counts as a Co-Admin, so an owner-only change is
/// refused rather than allowed.
pub async fn is_owner(context: &Context, account: crate::auth::AccountId) -> bool {
    matches!(
        context
            .state
            .db
            .read(move |db| crate::auth::is_owner(db, account))
            .await,
        Ok(true)
    )
}

/// Tells the Admin about a change a Co-Admin made through a service that
/// keeps its own transaction (#212). Nothing happens for the Admin's own
/// changes. A failure to record is logged, not shown: the change is made.
pub async fn tell_admin_after(
    context: &Context,
    account: crate::auth::AccountId,
    words: impl FnOnce(&str) -> String + Send + 'static,
) {
    let at = crate::web::now();
    let told = context
        .state
        .db
        .call(move |db| crate::auth::tell_admin(db, account, at, words).map(|_| ()))
        .await;
    if let Err(error) = told {
        crate::web::log_problem(&error);
    }
}

/// The answer to a Co-Admin who tried something only the Admin may do: back
/// to `page` with the owner-only notice.
pub fn owner_only(page: &str) -> Response {
    redirect(&[page, "?notice=owner_only"].concat())
}

/// Where a visitor opens the site. On the home network that is plain HTTP
/// on the same port Bottleship is using right now; online it is HTTPS through the
/// proxy, on the usual port.
pub async fn site_url(context: &Context, address: &str) -> String {
    let online = matches!(context.state.auth.exposure().await, Ok(Exposure::Online));
    if online {
        return format!("https://{address}/");
    }
    let port = context
        .host
        .as_deref()
        .and_then(|host| host.rsplit_once(':'))
        .map(|(_, port)| port)
        .filter(|port| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()))
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    format!("http://{address}{port}/")
}
