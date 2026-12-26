use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;

use bottleship::auth::{Auth, ResetOutcome, SecretKey, ServerReset};
use bottleship::config::Config;
use bottleship::web::{AppState, router};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

const HELP: &str = "\
Bottleship (the website in a bottle)

Usage:
  bottleship                              Start the server.
  bottleship reset-two-factor <username>  Remove a locked-out person's two-factor and
                                    log them out everywhere. Their password is
                                    kept. Run this on the server itself, for
                                    example: podman exec bottleship bottleship reset-two-factor sam
  bottleship reset-password <username>    Give someone a new password that Bottleship makes,
                                    for when nobody can sign in as an admin.
                                    It is printed once and must be changed at
                                    the next sign-in. Two-factor is kept. For
                                    example: podman exec bottleship bottleship reset-password sam
  bottleship unblock <address|all>        Let an address sign in, and join with an
                                    invite, again after too many wrong tries
                                    stopped it (everyone sharing it, admins
                                    included). For example:
                                    podman exec bottleship bottleship unblock all
  bottleship unblock <username>           Let one account sign in again after many
                                    wrong tries at it from several addresses.
  bottleship theme reset                  Go back to the Default theme and remove the
                                    admin's own CSS, for a theme that hides the
                                    way to fix it. For example:
                                    podman exec bottleship bottleship theme reset
  bottleship theme-check <file.zip>       Check a full theme package before it is
                                    published: says what is wrong with it.
                                    Changes nothing. --json for other programs
  bottleship plugin off <key>             Switch one plugin off (or every one, with
                                    the word all), for a plugin whose CSS hides the
                                    way to fix it. For example:
                                    podman exec bottleship bottleship plugin off all
  bottleship restore <file>               Restore a backup (stop Bottleship first). Asks
                                    for the backup's passphrase. What was in
                                    the data folder is kept aside. See
                                    docs/BACKUPS.md for Podman. With Docker,
                                    in the folder with compose.yaml:
                                    docker compose stop bottleship
                                    docker compose run --rm -v ./backups:/backups
                                      bottleship restore /backups/bottleship-backup-….bottleship-backup
  bottleship offline                      Take Bottleship off the internet: back to
                                    home-network mode, where it answers only
                                    devices at home. The way back if Caddy,
                                    the domain or a certificate is broken.
                                    For example: podman exec bottleship bottleship offline
  bottleship setup-code                   Make a new setup code for a Bottleship that has no
                                    Admin yet and print it, for when the one in the
                                    log is lost. For example:
                                    podman exec bottleship bottleship setup-code
  bottleship caddy-connect <domain> [--front-proxy]
                                    Choose Bottleship's web address and send it to
                                    Caddy, as the Proxy page does. --front-proxy
                                    says a proxy stands before Caddy on purpose.
                                    Going online is left to the Proxy page.
  bottleship traefik-connect <domain> <address of its API> [--name <name>]
                                    Choose Bottleship's web address and use the
                                    Traefik you have, as the Proxy page does. With
                                    --name it reads the password from standard
                                    input. Going online is left to the Proxy page.
  bottleship traefik-disconnect [--look | --even-open]
                                    Take Bottleship's file out of Traefik, and go
                                    back to home-network mode. Not while that would
                                    open an app to anyone, unless you add
                                    --even-open. --look only lists those apps.
  bottleship traefik-look files|how|on|api-file
                                    For the setup script: read how a Traefik
                                    container was started (on standard input), say
                                    whether Bottleship uses Traefik, or make a
                                    password for Traefik's API and the file with its
                                    hash. Asks nobody and saves nothing.
  bottleship machine-add <name>           Add a machine and print the code that pairs
                                    its Ghostship.
  bottleship has-admin                    Say whether an Admin with two-factor exists.
  bottleship caddy-edit connect --folder <folder> [--cloudflare \"<ranges>\"]
  bottleship caddy-edit remove-site <address>
  bottleship caddy-edit who-has <address>
  bottleship caddy-edit in-ranges \"<ranges>\" <address>
                                    For the setup script: read a Caddyfile (on
                                    standard input) and print it changed, or say
                                    where it sends an address, or whether an
                                    address is in some ranges. Saves nothing.
  bottleship setup-script                 Print the script that sets up Bottleship,
                                    Caddy and Ghostship on this machine.
  bottleship healthcheck                  Ask the Bottleship running beside it whether it is
                                    well (for Docker's health check). Prints ok.
  bottleship version                      Show which version of Bottleship this is.
  bottleship help                         Show this text.

With Docker, use docker exec in place of podman exec in the examples above.

Settings (environment variables):
  BOTTLESHIP_DATA_DIR       Folder for the database and key file. Default: /data
  BOTTLESHIP_SETUP_CODE     Use this setup code (at least 12 characters) instead of a
                      random one, for scripts and tests. Only while there is no Admin.
  BOTTLESHIP_PORT           Port to listen on. Default: 8585
  BOTTLESHIP_BACKUP_DIR     Folder for scheduled backups. Default: backups in the
                      data folder. Another disk is better: a backup on the
                      same disk doesn't survive that disk dying.
  BOTTLESHIP_BACKUP_PASSPHRASE  The passphrase for bottleship restore, instead of typing it.
  BOTTLESHIP_HOME_NETWORKS  Extra address ranges that count as the home network,
                      separated by commas (for example 2001:db8:1::/48).
  BOTTLESHIP_LIBRARY_URL    Not used yet. Plugins come with Bottleship (Settings, Plugins,
                      Library); Bottleship never contacts another server for them.
  BOTTLESHIP_THEMES_URL     The https:// address of a theme list of your own, shown under
                      Settings, Appearance, Get more themes. Set the key too.
  BOTTLESHIP_THEMES_KEY     The public key that list is signed with. See docs/THEMES.md.
  BOTTLESHIP_SECOND_STEP    required (the default): pages that hold keys or act on other
                      machines need an admin signed in with two-factor. not-at-home:
                      an admin signed in with a password alone may open them too,
                      from the home network, while Bottleship is not online
                      (ignored once online). Anyone at home who learns an admin's
                      password can then use those pages. See docs/HARDENING.md.

  Connecting to Caddy (see the Proxy page inside Bottleship):
  BOTTLESHIP_CADDY_DIR      Folder Bottleship writes its Caddy file into. Mount it at the
                      same path for Caddy. Default: /etc/caddy/bottleship
  BOTTLESHIP_CADDYFILE      Your Caddyfile. Default: /etc/caddy/Caddyfile
  BOTTLESHIP_CADDYFILE_EDIT Whether Bottleship may change your Caddyfile when its Admin asks,
                      if the file lets it. Set to off to only read it. Default: on
  BOTTLESHIP_CADDY_ADMIN    Caddy's admin address. Default: http://localhost:2019
                      For a socket file: unix:/run/caddy/admin.sock
  BOTTLESHIP_CADDY_UPSTREAM Where Caddy reaches Bottleship. Default: localhost:<port>
  BOTTLESHIP_CADDY_ACCESS_LOG Where Caddy writes the access log for GeoMetrikks when it is on.
                              Default: /var/log/caddy/bottleship-access.log

  Using the Traefik 3 you already have (see the Proxy page inside Bottleship):
  BOTTLESHIP_TRAEFIK_DIR    Folder Traefik's file provider reads. Bottleship writes one file
                      there, bottleship.yml. Not set: Bottleship leaves Traefik alone
";

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();

    let result = match arguments.as_slice() {
        [] => serve().await,
        ["reset-two-factor", username] => reset_two_factor(username).await,
        ["reset-password", username] => reset_password(username).await,
        ["unblock", which] => unblock(which).await,
        ["theme", "reset"] => theme_reset().await,
        ["plugin", "off", which] => plugin_off(which).await,
        ["theme-check", file] => return theme_check(file, false),
        ["theme-check", file, "--json"] => return theme_check(file, true),
        ["offline"] => offline().await,
        ["setup-code"] => setup_code().await,
        ["restore", file] => restore(file).await,
        ["caddy-edit", what @ ..] => return caddy_edit(what),
        ["caddy-connect", domain] => caddy_connect(domain, false).await,
        ["caddy-connect", domain, "--front-proxy"] => caddy_connect(domain, true).await,
        ["traefik-look", "on"] => return traefik_look_on().await,
        ["traefik-look", "api-file"] => traefik_api_file(),
        ["traefik-look", rest @ ..] => return traefik_look(rest),
        ["traefik-connect", domain, api] => traefik_connect(domain, api, None).await,
        ["traefik-connect", domain, api, "--name", name] => {
            traefik_connect(domain, api, Some(name)).await
        }
        ["traefik-disconnect", rest @ ..] => return traefik_disconnect(rest).await,
        ["machine-add", name] => machine_add(name).await,
        ["setup-script"] => {
            print!("{}", include_str!("../scripts/bottleship-setup.sh"));
            Ok(())
        }
        ["has-admin"] => has_admin().await,
        ["healthcheck"] => healthcheck().await,
        ["version" | "--version" | "-V"] => {
            println!("bottleship {}", bottleship::VERSION);
            Ok(())
        }
        ["help" | "--help" | "-h"] => {
            print!("{HELP}");
            Ok(())
        }
        _ => {
            eprint!("Bottleship did not understand that command.\n\n{HELP}");
            return ExitCode::FAILURE;
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Bottleship could not do that: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Opens the database and key file the same way for every command.
async fn open(config: &Config) -> Result<(bottleship::db::Db, Auth), Box<dyn std::error::Error>> {
    let db = bottleship::db::open(config).await?;
    let key = SecretKey::load_or_create(&config.data_dir)?;
    let auth = Auth::new(db.clone(), key);
    Ok((db, auth))
}

/// `bottleship setup-code`: a new setup code, for an install with no Admin.
async fn setup_code() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    let preset = bottleship::auth::setup_code::preset_from_env()?;
    let made = auth.issue_setup_code(bottleship::web::now(), preset).await;
    db.close().await;
    match made? {
        Some(code) => {
            println!(
                "{}",
                bottleship::web::pages::setup::setup_code_banner(&code)
            );
            Ok(())
        }
        None => {
            println!(
                "{}",
                bottleship::web::text::Text::SetupCodeNotNeeded
                    .say(bottleship::web::text::Language::English)
            );
            std::process::exit(1)
        }
    }
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    bottleship::db::prepare_data_dir(&config.data_dir)?;
    // Held while Bottleship runs, so `bottleship restore` can't run beside it.
    let _in_use = bottleship::backup::restore::InUse::take(&config.data_dir).map_err(|_| {
        "another Bottleship is already running on this data folder. Stop it first, or set BOTTLESHIP_DATA_DIR to another folder."
    })?;

    // Each time round is one start of Bottleship. It goes round again (without
    // the process stopping) after a backup was staged on the first-run
    // screen: the restore is put in place before the database opens.
    loop {
        if put_restore_in_place(&config.data_dir)? == Some(false) {
            println!(
                "Restored a backup without subdomain files. Upload any subdomains' HTML again."
            );
        }
        let (db, auth) = open(&config).await?;
        // #497: a fresh install gets a one-time setup code in the log.
        // A too-short preset only stops a start that needs a code: with an
        // Admin already there it is never used, so it is not looked at.
        let preset = if auth.needs_first_admin().await? {
            bottleship::auth::setup_code::preset_from_env()?
        } else {
            None
        };
        if let Some(code) = auth
            .issue_setup_code(bottleship::web::now(), preset)
            .await?
        {
            println!(
                "{}",
                bottleship::web::pages::setup::setup_code_banner(&code)
            );
        }
        if let Err(error) = bottleship::backup::restore::log_restore(
            &config.data_dir,
            &auth,
            bottleship::web::now(),
        )
        .await
        {
            eprintln!("Bottleship could not write the restore to the activity log: {error}");
        }
        let restart = run(&config, db.clone(), auth).await?;
        // Finish pending writes before the container stops (or Bottleship starts again).
        db.close().await;
        if !restart {
            println!("Bottleship stopped.");
            return Ok(());
        }
        println!("Bottleship is starting again to put a restored backup in place.");
    }
}

/// Puts a backup staged by the first-run screen in place. `Some(website
/// files included)` if one was.
fn put_restore_in_place(
    data_dir: &std::path::Path,
) -> Result<Option<bool>, Box<dyn std::error::Error>> {
    let applied = bottleship::backup::restore::apply_staged(data_dir).map_err(|error| {
        format!(
            "a restored backup could not be put in place: {error}. Start Bottleship again to retry."
        )
    })?;
    if applied.is_some() {
        println!("A restored backup is in place.");
    }
    Ok(applied.map(|(website_files, _)| website_files))
}

fn protect_own_ports(config: &Config) {
    // Widgets and checks may never ask Bottleship's own port or Caddy's admin port
    // on this machine (any of its addresses), nor Caddy's admin where it
    // answers as another container (#130).
    let mut protected = vec![config.port];
    if let bottleship::caddy::admin::AdminAddress::Tcp { host, port } = &config.caddy.admin {
        protected.push(*port);
        bottleship::fetch::protect_caddy_admin(host, *port);
    }
    bottleship::fetch::protect_ports(&protected);
}

/// Runs Bottleship until it is told to stop (`false`) or to start again for a
/// restore (`true`).
async fn run(
    config: &Config,
    db: bottleship::db::Db,
    auth: Auth,
) -> Result<bool, Box<dyn std::error::Error>> {
    protect_own_ports(config);
    bottleship::fetch::know_home_networks(&config.home_networks);
    // #412: never silent. A line at every start, and the activity log when
    // it changed since the last start.
    let auth = auth.with_second_step_rule(config.second_step);
    bottleship::uptime::databases::use_sealer(auth.check_sealer());
    if config.second_step == bottleship::auth::SecondStepRule::NotAtHome {
        println!(
            "BOTTLESHIP_SECOND_STEP=not-at-home: an admin signed in with a password alone may open the pages that need two-factor, from the home network, while Bottleship is not online."
        );
    }
    auth.note_second_step_rule(bottleship::web::now()).await?;
    let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port));
    let listener = TcpListener::bind(address).await.map_err(|error| {
        format!(
            "port {} can't be used ({error}). If another app already uses it, set BOTTLESHIP_PORT to a different number.",
            config.port
        )
    })?;

    println!(
        "Bottleship is running on port {}. Data folder: {}",
        config.port,
        config.data_dir.display()
    );

    // Website files: anything a crash left half-written, and files no
    // version uses, go before the first visitor arrives. Likewise a
    // backup's work folder.
    if let Err(error) = bottleship::sites::Sites::new(db.clone()).tidy_files().await {
        eprintln!("Bottleship could not tidy its subdomain files: {error}");
    }
    // #464: every page can be HTML, so each site's own Home moves over as
    // a page (nothing left to move after the first time).
    match bottleship::sites::Sites::new(db.clone())
        .move_own_homes_to_pages(bottleship::web::now())
        .await
    {
        Ok(moved) if moved.is_empty() => {}
        Ok(moved) => println!(
            "Your own Home is a page now: {} moved, see Pages.",
            moved.len()
        ),
        Err(error) => eprintln!("Bottleship could not move the own Home to a page: {error}"),
    }
    // #464: outside files are blocked unless allowed. Once, subdomains and
    // pages are allowed the sites their live uploads already use (tried
    // again at every start until it has run).
    match bottleship::sites::Sites::new(db.clone())
        .allow_what_uploads_use(bottleship::web::now())
        .await
    {
        Ok(0) => {}
        Ok(places) => println!(
            "Outside files are now blocked unless allowed: {places} subdomains or pages keep the sites they already used."
        ),
        Err(error) => {
            eprintln!("Bottleship could not check its uploads for outside files: {error}")
        }
    }
    if let Err(error) = bottleship::backup::make::clear_work(&config.data_dir) {
        eprintln!("Bottleship could not tidy its backup work folder: {error}");
    }
    bottleship::imports::from_host::clear_all(&config.data_dir);
    // Step 29: widget tiles from before app connections move onto them (their
    // keys sealed again for the connection). Tried again at every start.
    match bottleship::connections::Connections::new(db.clone(), auth.widget_sealer())
        .move_old_tiles(bottleship::web::now())
        .await
    {
        Ok(0) => {}
        Ok(moved) => println!("Moved {moved} app widget tiles onto app connections."),
        Err(error) => {
            eprintln!("Bottleship could not move widget tiles onto app connections: {error}")
        }
    }

    // Integrations that moved into the library stay for installs using them.
    match auth.keep_moved_integrations(bottleship::web::now()).await {
        Ok(kept) if kept.is_empty() => {}
        Ok(kept) => println!(
            "Moved to the plugin library and kept installed for you: {}.",
            kept.join(", ")
        ),
        Err(error) => eprintln!("Bottleship could not keep moved integrations: {error}"),
    }

    // App tiles' up/down lights: a simple check once a minute. App widgets:
    // each app asked every 30 seconds, from the server. Scheduled backups:
    // checked once a minute.
    let dashboards = bottleship::dashboards::Dashboards::new(db.clone(), auth.widget_sealer());
    let backups = bottleship::backup::Backups::new(
        db.clone(),
        auth.backup_sealer(),
        config.backup_dir.clone(),
    )
    .sharing_hashing_limit(auth.hashing_gate());
    // The country list ships in the image (#460); elsewhere, countries are
    // unknown unless BOTTLESHIP_COUNTRIES names a copy.
    let countries = std::env::var_os("BOTTLESHIP_COUNTRIES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| bottleship::visits::country::DEFAULT_PATH.into());
    let visits = bottleship::visits::Visits::new().with_countries(&countries);
    // Visit counts follow their switch (off on a new install).
    visits.set_on(bottleship::features::Features::load(&db).await?.visits);
    // Members who said Yes to being counted (the others are not counted).
    visits.load_counted(
        db.read(|db| bottleship::privacy::said_yes(db, bottleship::privacy::Feature::Visits))
            .await?,
    );
    let caddy = bottleship::caddy::Caddy::new(db.clone(), config.caddy.clone());
    let traefik = bottleship::traefik::Traefik::new(
        db.clone(),
        caddy.clone(),
        config.traefik_dir.clone(),
        auth.traefik_sealer(),
    );
    // One events hub: delivered from here, listened to through the state.
    let events = bottleship::events::Events::new(db.clone());
    let updates = bottleship::updates::Updates::new(db.clone())
        .with_home_networks(config.home_networks.clone().into());
    let tasks = [
        tokio::spawn(bottleship::auth::keep_tidy(auth.clone())),
        tokio::spawn(bottleship::visits::keep_counting(
            visits.clone(),
            db.clone(),
            auth.clone(),
        )),
        tokio::spawn(bottleship::updates::keep_checking(updates.clone())),
        tokio::spawn(bottleship::icons::Icons::new(db.clone()).look_at_all()),
        tokio::spawn(bottleship::icons::Icons::new(db.clone()).keep_giving()),
        // Job 8: each person who has something new to read is told once.
        tokio::spawn(bottleship::privacy::keep_telling(db.clone())),
        tokio::spawn(bottleship::announcements::keep_tidy(db.clone())),
        // #461: the Home backdrops, fetched once a day.
        tokio::spawn(bottleship::home::backdrops::keep_fresh(
            db.clone(),
            auth.widget_sealer(),
        )),
        // Step 40: real checks with history feed the tile lights too.
        tokio::spawn(bottleship::uptime::keep_checking(db.clone(), caddy.clone())),
        tokio::spawn(bottleship::widgets::keep_fetching(dashboards)),
        // #517: what is playing and from which city, while switched on.
        tokio::spawn(bottleship::streams::keep_watching(
            db.clone(),
            auth.widget_sealer(),
            config.home_networks.clone().into(),
        )),
        // Step 44: the devices on the home network, from routers and controllers.
        tokio::spawn(bottleship::network::keep_looking(
            db.clone(),
            auth.widget_sealer(),
        )),
        tokio::spawn(bottleship::backup::keep_backing_up(backups.clone())),
        tokio::spawn(bottleship::caddy::edge::keep_writing(caddy.clone())),
        tokio::spawn(bottleship::caddy::self_test::keep_testing(
            caddy.clone(),
            traefik.clone(),
        )),
        tokio::spawn(bottleship::traefik::watch::keep_watching(traefik.clone())),
        tokio::spawn(bottleship::caddy::found::keep_adding(caddy.clone())),
        tokio::spawn(bottleship::events::keep_delivering(events.clone())),
        tokio::spawn(bottleship::alerts::checks::keep_checking(
            db.clone(),
            caddy.clone(),
            backups.clone(),
        )),
        tokio::spawn(bottleship::codeplugins::keep_telling(
            bottleship::codeplugins::CodePlugins::new(db.clone()),
            events.clone(),
        )),
        // Step 44a: machines' daily summaries and tidying.
        tokio::spawn(bottleship::machines::keep_tidy(db.clone())),
        // Step 49b: widgets' numbers' daily summaries and tidying.
        tokio::spawn(bottleship::history::keep_tidy(db.clone())),
        tokio::spawn(bottleship::machines::watch_offline(db.clone())),
        tokio::spawn(bottleship::machines::own_update_run::keep_looking(
            db.clone(),
        )),
        // Containers C2: queued updates run in each machine's window.
        tokio::spawn(bottleship::machines::update_window::keep_running(
            db.clone(),
        )),
        // Containers C4: the two scheduled jobs, in each update window.
        tokio::spawn(bottleship::stacks::jobs::keep_running(db.clone())),
        tokio::spawn(bottleship::api::keep_sending(
            events.clone(),
            db.clone(),
            auth.git_sealer(),
        )),
    ];

    // Both settings or neither: with one, no site is asked and there is no tab.
    if config.themes_url.is_some() != config.themes_key.is_some() {
        eprintln!(
            "Get more themes is off: BOTTLESHIP_THEMES_URL and BOTTLESHIP_THEMES_KEY are both \
             needed for a list of your own, and only one is set."
        );
    }

    // What was counted since the last minute is saved on the way out.
    let counted = (visits.clone(), db.clone());
    let state = AppState {
        mail: bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            std::sync::Arc::new(bottleship::mail::SmtpSender),
        ),
        jellyfin: bottleship::jellyfin::Jellyfin::new(db.clone(), auth.jellyfin_sealer()),
        plex: bottleship::plex::Plex::new(db.clone(), auth.plex_sealer()),
        oidc: bottleship::oidc::Oidc::new(db.clone(), auth.provider_sealer()),
        visits,
        updates,
        icons: bottleship::icons::Icons::new(db.clone()),
        caddy: caddy.clone(),
        traefik: traefik.clone(),
        events,
        library: config
            .library_url
            .as_deref()
            .map(bottleship::library::Library::new),
        themes: bottleship::theme::downloads::Downloads::configured(
            config.themes_url.as_deref(),
            config.themes_key.as_deref(),
        ),
        pictures: Default::default(),
        db,
        auth,
        home_networks: config.home_networks.clone().into(),
        backups: backups.clone(),
    };
    // Alerts go out through the same mail service the pages use (step 38).
    let alerting = tokio::spawn(bottleship::alerts::keep_alerting(
        state.events.clone(),
        state.db.clone(),
        state.auth.git_sealer(),
        state.mail.clone(),
    ));
    // One message when quiet hours end.
    let morning = tokio::spawn(bottleship::alerts::morning::keep_telling(
        state.db.clone(),
        state.auth.git_sealer(),
        state.mail.clone(),
    ));
    // 0.0.6: the zones picked on a Frigate connection.
    let camera_zones = tokio::spawn(bottleship::integrations::cameras::keep_watching(
        state.db.clone(),
        state.connections(),
    ));
    // 0.0.6: alerts looked for only while a place takes them.
    let media_requests = tokio::spawn(bottleship::integrations::requests::keep_watching(
        state.db.clone(),
        state.connections(),
    ));
    let internet = tokio::spawn(bottleship::alerts::internet::keep_watching(
        state.db.clone(),
    ));
    let weekly = tokio::spawn(bottleship::alerts::weekly::keep_telling(state.db.clone()));
    // 0.0.6: "your account signed in from a new place", to that person.
    let sign_in_mail = tokio::spawn(bottleship::auth::new_place::keep_sending(
        state.db.clone(),
        state.mail.clone(),
    ));
    // #518: reports and answers by email, queued with the report itself.
    let report_mail = tokio::spawn(bottleship::web::pages::reports::keep_sending(state.clone()));
    let report_forge = tokio::spawn(bottleship::web::pages::reports::keep_forge(state.clone()));
    // Containers C4: stacks deployed from Git, checked on their schedule.
    let stack_git = tokio::spawn(bottleship::web::pages::admin_stack_git::keep_checking(
        state.clone(),
    ));
    // #315: accounts whose time is up are locked, and warned beforehand.
    let watching = tokio::spawn(bottleship::auth::keep_watching(
        state.auth.clone(),
        state.mail.clone(),
    ));
    // Step 43: Cloudflare records kept right (does nothing until set up).
    let cloudflare = tokio::spawn(bottleship::cloudflare::keep_synced(
        state.db.clone(),
        state.auth.cloudflare_sealer(),
    ));
    let restart = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let asked = std::sync::Arc::clone(&restart);
    let stop = async move {
        tokio::select! {
            () = shutdown_signal() => {}
            () = backups.restart_asked() => asked.store(true, std::sync::atomic::Ordering::SeqCst),
        }
    };
    // Bottleship's own loop records each connection's real address (which the
    // home-network check and the guessing limits rely on) and sets time
    // limits.
    let served = bottleship::web::serve(listener, router(state), stop).await;
    for task in tasks {
        task.abort();
    }
    alerting.abort();
    morning.abort();
    camera_zones.abort();
    media_requests.abort();
    internet.abort();
    weekly.abort();
    sign_in_mail.abort();
    report_mail.abort();
    report_forge.abort();
    stack_git.abort();
    watching.abort();
    cloudflare.abort();
    // The counts so far, and today's unique visitor number marked partial.
    if let Err(error) = counted
        .0
        .close_day_early(&counted.1, bottleship::web::now())
        .await
    {
        eprintln!("Bottleship could not save its visitor counts: {error}");
    }
    if let Err(error) = caddy.write_edge_notes().await {
        eprintln!("Bottleship could not save what it noticed at its edge: {error}");
    }
    served?;
    Ok(restart.load(std::sync::atomic::Ordering::SeqCst))
}

/// The lockout escape. It asks for no password, because anyone who can run
/// commands on the server already controls Bottleship. That is exactly why it is a
/// command here and not a web page.
#[expect(
    clippy::disallowed_methods,
    reason = "the command line is the one place allowed to reset two-factor without proof"
)]
async fn reset_two_factor(username: &str) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    let outcome = auth
        .reset_second_step_from_server_shell(username, bottleship::web::now())
        .await;
    // The owner is told by email, if the account has a confirmed address and
    // mail is set up (#498): someone with server access just removed their
    // two-factor.
    if let Ok(ResetOutcome::Reset { tell: Some(to) }) = &outcome {
        let ui = bottleship::web::ui::Ui::current();
        let mail = bottleship::mail::Mail::new(
            db.clone(),
            auth.mail_sealer(),
            std::sync::Arc::new(bottleship::mail::SmtpSender),
        );
        if let Ok(message) = bottleship::mail::Message::new(
            to,
            &ui.t(bottleship::web::text::Text::TwoFactorResetMailSubject),
            &ui.t(bottleship::web::text::Text::TwoFactorResetMailBody),
        ) && let Err(error) = mail.send(message, bottleship::web::now()).await
        {
            eprintln!("Could not email them about it: {error:?}");
        }
    }
    db.close().await;

    match outcome? {
        ResetOutcome::Reset { .. } => {
            println!(
                "Two-factor is now off for \"{username}\" and they are logged out everywhere. Their password still works. If Bottleship is online and they are an admin, they will be asked to set two-factor up again when they next log in."
            );
            Ok(())
        }
        ResetOutcome::NotSetUp => {
            println!("\"{username}\" has no two-factor set up. Nothing was changed.");
            Ok(())
        }
        ResetOutcome::NoSuchAccount => {
            Err(format!("there is no account called \"{username}\". Nothing was changed.").into())
        }
    }
}

/// The way back in when nobody can sign in as an admin. Like the two-factor
/// reset, it asks for no proof: whoever runs commands on the server already
/// controls Bottleship.
#[expect(
    clippy::disallowed_methods,
    reason = "the command line is the one place allowed to give a new password without proof"
)]
async fn reset_password(username: &str) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    let outcome = auth
        .reset_password_from_server_shell(username, bottleship::web::now())
        .await;
    db.close().await;

    match outcome? {
        ServerReset::Reset { temporary } => {
            println!(
                "\"{username}\" has a new password and is signed out everywhere:\n\n    {temporary}\n\nIt is shown only this once. They must choose their own when they sign in with it. Their two-factor is kept."
            );
            Ok(())
        }
        ServerReset::NoSuchAccount => {
            Err(format!("there is no account called \"{username}\". Nothing was changed.").into())
        }
        ServerReset::External(service) => Err(format!(
            "\"{username}\" signs in with {name}, so their password is changed in {name}, not Bottleship. Nothing was changed.",
            name = service.name()
        )
        .into()),
    }
}

async fn unblock(which: &str) -> Result<(), Box<dyn std::error::Error>> {
    let address = match which {
        "all" => None,
        text => match bottleship::auth::read_counted_address(text) {
            Some(address) => Some(address),
            // Not an address: a username whose account is blocked.
            None => return unblock_name(text).await,
        },
    };
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let lifted = auth
        .unblock_from_server_shell(address, bottleship::web::now())
        .await;
    db.close().await;
    match lifted? {
        0 => println!("Nothing was blocked. Nothing was changed."),
        1 => println!("1 address can sign in again."),
        many => println!("{many} addresses can sign in again."),
    }
    Ok(())
}

/// `bottleship unblock <username>`: lifts the guessing block on one account.
async fn unblock_name(username: &str) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let lifted = auth
        .unblock_name_from_server_shell(username, bottleship::web::now())
        .await;
    db.close().await;
    if lifted? {
        println!("\"{username}\" can sign in again (wrong tries at that account are forgotten).");
        Ok(())
    } else {
        Err(format!(
            "\"{username}\" is neither an address (like 192.168.1.20) nor a username here, nor the word all."
        )
        .into())
    }
}

/// The most a file given to `theme-check` is read of: one byte more than a
/// package may hold, so a bigger one is seen to be too big.
const THEME_CHECK_READS: u64 = bottleship::theme::scene_package::MAX_BYTES as u64 + 1;

/// `bottleship theme-check <file.zip> [--json]`: whether a full theme package
/// passes the checks it gets before it is installed. Reads that one file and
/// changes nothing. Ends with 0 for a good one and 1 for one refused.
fn theme_check(file: &str, as_json: bool) -> ExitCode {
    use std::io::Read;
    let mut bytes = Vec::new();
    let read = std::fs::File::open(file)
        .and_then(|opened| opened.take(THEME_CHECK_READS).read_to_end(&mut bytes));
    let checked = match read {
        Ok(_) => bottleship::theme::scene_package::read(&bytes).map_err(|problems| problems.0),
        Err(error) => Err(vec![format!("The file can't be read: {error}.")]),
    };
    if as_json {
        let told = match &checked {
            Ok(theme) => serde_json::json!({
                "ok": true,
                "key": theme.manifest.key,
                "name": theme.manifest.name,
                "description": theme.manifest.description,
                "about": theme.about,
            }),
            Err(problems) => serde_json::json!({ "ok": false, "problems": problems }),
        };
        println!("{told}");
    } else {
        match &checked {
            Ok(theme) => println!(
                "{} {} by {} is a good theme package. Licence: {}. Needs Bottleship {} or newer.",
                theme.manifest.name,
                theme.about.version,
                theme.about.artist,
                theme.about.licence,
                theme.about.needs
            ),
            Err(problems) => {
                println!("Bottleship can't use this theme package:");
                for problem in problems {
                    println!("  - {problem}");
                }
            }
        }
    }
    if checked.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `bottleship plugin off <key>` or `bottleship plugin off all`: switches
/// plugins off from the server, for when one's CSS hides the buttons.
async fn plugin_off(which: &str) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    let key = (which != "all").then(|| which.to_string());
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let switched = auth
        .plugins_off_from_server(key, bottleship::web::now())
        .await;
    db.close().await;
    match (switched?, which) {
        (0, "all") => println!("No plugin was switched on. Nothing was changed."),
        (0, key) => {
            return Err(format!(
                "No plugin \"{key}\" is switched on. See Settings → Plugins for their keys."
            )
            .into());
        }
        (1, _) => println!("1 plugin is switched off. Switch it on again on Settings → Plugins."),
        (many, _) => {
            println!("{many} plugins are switched off. Switch them on again on Settings → Plugins.")
        }
    }
    Ok(())
}

/// `bottleship healthcheck`: asks the Bottleship running beside it (same
/// container, `BOTTLESHIP_PORT`) for `/healthz`, and fails unless it answers
/// "ok" within five seconds. For Docker's HEALTHCHECK: the image has no shell
/// or curl (2026-11-12 build review: a comment said the container used
/// `/healthz`; nothing did).
async fn healthcheck() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let ask = async {
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", config.port)).await?;
        let request = hyper::Request::get("/healthz")
            .header(hyper::header::HOST, "localhost")
            .body(http_body_util::Full::new(hyper::body::Bytes::new()))?;
        let (status, body) = bottleship::fetch::exchange(stream, request, 64)
            .await
            .map_err(|_| "Bottleship didn't answer like a web server")?;
        Ok::<_, Box<dyn std::error::Error>>((status, body))
    };
    match tokio::time::timeout(std::time::Duration::from_secs(5), ask).await {
        Err(_) => Err("Bottleship didn't answer within 5 seconds.".into()),
        Ok(Err(error)) => Err(format!("Bottleship isn't answering: {error}").into()),
        Ok(Ok((200, _))) => {
            println!("ok");
            Ok(())
        }
        Ok(Ok((status, _))) => Err(format!("Bottleship answered {status}, not ok.").into()),
    }
}

/// `bottleship caddy-edit ...` (#513): a Caddyfile on standard input, changed
/// on standard output. Opens nothing and saves nothing.
fn caddy_edit(what: &[&str]) -> ExitCode {
    use bottleship::caddy::layout::connect::{connect, remove_site};
    const REFUSED: u8 = 3;
    // Needs no Caddyfile.
    if let ["in-ranges", ranges, address] = what {
        let inside = address.parse().is_ok_and(|address| {
            ranges
                .split_whitespace()
                .filter_map(|range| bottleship::net::Network::parse(range).ok())
                .any(|range| range.contains(address))
        });
        return ExitCode::from(u8::from(!inside));
    }
    let text = match std::io::read_to_string(std::io::stdin()) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("Could not read the Caddyfile: {error}");
            return ExitCode::FAILURE;
        }
    };
    let changed = match what {
        ["connect", "--folder", folder, rest @ ..] => {
            let ranges = match rest {
                [] => Ok(Vec::new()),
                ["--cloudflare", ranges] => ranges
                    .split_whitespace()
                    .map(bottleship::net::Network::parse)
                    .collect(),
                _ => return not_understood(),
            };
            let ranges = match ranges {
                Ok(ranges) => ranges,
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::from(2);
                }
            };
            // It goes into the file as one word.
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte);
            if !folder.starts_with('/') || !folder.bytes().all(plain) {
                eprintln!("The folder must start with / and have only plain letters in it.");
                return ExitCode::from(2);
            }
            connect(&text, std::path::Path::new(folder), &ranges).map_err(|why| why.to_string())
        }
        ["remove-site", address] => match remove_site(&text, &address.to_ascii_lowercase()) {
            Ok(Some(text)) => Ok(text),
            Ok(None) => Ok(text),
            Err(_) => Err(format!(
                "{address} couldn't be taken out of the Caddyfile safely. Take it out by hand."
            )),
        },
        ["who-has", address] => {
            let read = bottleship::caddy::caddyfile::read(&text);
            return match read.site_at(&address.to_ascii_lowercase()) {
                Some(site) => {
                    println!("{}", site.sends_to.join(" "));
                    ExitCode::SUCCESS
                }
                None => ExitCode::FAILURE,
            };
        }
        _ => return not_understood(),
    };
    match changed {
        Ok(text) => {
            use std::io::Write as _;
            match std::io::stdout().write_all(text.as_bytes()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            }
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(REFUSED)
        }
    }
}

fn not_understood() -> ExitCode {
    eprint!("Bottleship did not understand that command.\n\n{HELP}");
    ExitCode::from(2)
}

/// `bottleship caddy-connect <domain>` (#513): what the Proxy page's domain
/// box and "Send to Caddy" do.
async fn caddy_connect(domain: &str, front_proxy: bool) -> Result<(), Box<dyn std::error::Error>> {
    use bottleship::caddy::{DomainRefused, SendOutcome};
    let config = Config::from_env()?;
    let (db, _) = open(&config).await?;
    protect_own_ports(&config);
    let caddy = bottleship::caddy::Caddy::new(db.clone(), config.caddy.clone());
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let outcome = caddy
        .connect_from_server_shell(domain, front_proxy, bottleship::web::now())
        .await;
    db.close().await;
    let why = match outcome? {
        Ok(SendOutcome::Sent) => {
            println!("Caddy now sends {domain} to Bottleship.");
            return Ok(());
        }
        Err(DomainRefused::NotAName(_) | DomainRefused::HomeName) => {
            format!("{domain} isn't a web address of your own, like home.example.com.")
        }
        Err(DomainRefused::WebsiteHasIt) => {
            format!("a subdomain in Bottleship already has {domain}.")
        }
        Err(DomainRefused::WhileOnline) => {
            "it is online. Use the Proxy page, or run bottleship offline first.".to_string()
        }
        Ok(SendOutcome::CaddyfileUnreadable(why)) => {
            format!(
                "it couldn't read {}: {why}",
                config.caddy.caddyfile.display()
            )
        }
        Ok(SendOutcome::NoImportLine) => format!(
            "{} doesn't have the line: import {}",
            config.caddy.caddyfile.display(),
            config.caddy.import_pattern()
        ),
        Ok(SendOutcome::AddressTaken(site)) => {
            format!("the Caddyfile already has a site there ({site}). Take it out first.")
        }
        Ok(SendOutcome::CouldNotWrite(why)) => {
            format!(
                "it couldn't write in {}: {why}",
                config.caddy.folder.display()
            )
        }
        Ok(SendOutcome::Caddy(why)) => format!("Caddy didn't take it: {why}"),
        Ok(SendOutcome::CaddyAndPutBack(why, left)) => format!(
            "Caddy didn't take it: {why}. The new file in {} couldn't be taken back either: {left}",
            config.caddy.folder.display()
        ),
        Ok(SendOutcome::UpstreamProtected(app)) => {
            format!("the app {app} points at Caddy's own control address.")
        }
        Ok(SendOutcome::NoDomain | SendOutcome::WrittenRestartNeeded) => {
            "nothing was sent.".to_string()
        }
    };
    Err(why.into())
}

/// `bottleship traefik-look`: the container as one line of JSON, and after it
/// the settings file, when it has one.
fn traefik_look(what: &[&str]) -> ExitCode {
    use bottleship::traefik::how_run::{ApiDoor, ApiPlace, Folder, Inspected};
    let Ok(text) = std::io::read_to_string(std::io::stdin()) else {
        eprintln!("Could not read how Traefik was started.");
        return ExitCode::FAILURE;
    };
    let (container, file) = text.split_once('\n').unwrap_or((&text, ""));
    let Some(container) = Inspected::read(container) else {
        eprintln!("Could not read how Traefik was started.");
        return ExitCode::FAILURE;
    };
    match what {
        ["files"] => {
            for path in container.settings_files() {
                println!("{path}");
            }
            ExitCode::SUCCESS
        }
        ["how"] => {
            let file = Some(file).filter(|file| !file.trim().is_empty());
            let Some(how) = container.how_run(file) else {
                eprintln!("Bottleship can only read Traefik's settings file when it is YAML.");
                return ExitCode::FAILURE;
            };
            match how.folder {
                Folder::At(path) => println!("folder {path}"),
                Folder::Unset => println!("folder-unset"),
                Folder::NotShared(inside) => println!("folder-inside {inside}"),
                Folder::Unusual(inside) => println!("folder-unusual {inside}"),
            }
            match how.api {
                ApiDoor::Open(port) => println!("api {port}"),
                ApiDoor::Routed => println!("api-routed"),
                ApiDoor::Off => println!("api-off"),
            }
            for network in how.networks {
                println!("network {network}");
            }
            match container.room(file) {
                Ok(None) => println!("room"),
                Ok(Some(ApiPlace { port, unset: true })) => println!("room-api {port} unset"),
                Ok(Some(ApiPlace { port, .. })) => println!("room-api {port}"),
                Err(no) => println!("no-room {}", no.why()),
            }
            ExitCode::SUCCESS
        }
        _ => not_understood(),
    }
}

/// `bottleship traefik-look api-file`: the password, and after it the file.
fn traefik_api_file() -> Result<(), Box<dyn std::error::Error>> {
    let password =
        bottleship::auth::random_password(40).map_err(|_| "this machine gave no random numbers")?;
    println!("{password}");
    print!("{}", bottleship::traefik::own_api::file(&password));
    Ok(())
}

async fn traefik_look_on() -> ExitCode {
    let on = async {
        let config = Config::from_env()?;
        let (db, _, traefik) = open_traefik(&config).await?;
        let on = traefik.is_on().await;
        db.close().await;
        Ok::<_, Box<dyn std::error::Error>>(on?)
    };
    match on.await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(error) => {
            eprintln!("Bottleship could not do that: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn open_traefik(
    config: &Config,
) -> Result<(bottleship::db::Db, Auth, bottleship::traefik::Traefik), Box<dyn std::error::Error>> {
    let (db, auth) = open(config).await?;
    protect_own_ports(config);
    let caddy = bottleship::caddy::Caddy::new(db.clone(), config.caddy.clone());
    let traefik = bottleship::traefik::Traefik::new(
        db.clone(),
        caddy,
        config.traefik_dir.clone(),
        auth.traefik_sealer(),
    );
    Ok((db, auth, traefik))
}

/// `bottleship traefik-connect`, for the setup script. The password comes in
/// on standard input: arguments show in the list of running programs.
async fn traefik_connect(
    domain: &str,
    api: &str,
    name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    use bottleship::caddy::DomainRefused;
    use bottleship::traefik::{Outcome, Reach, words};
    let password = match name {
        Some(_) => read_hidden("Password for Traefik's API: ")?,
        None => String::new(),
    };
    let reach = Reach {
        api: api.to_string(),
        name: name.unwrap_or_default().to_string(),
        password,
        resolver: None,
    };
    let config = Config::from_env()?;
    let (db, _, traefik) = open_traefik(&config).await?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let connected = traefik
        .connect_from_server_shell(domain, reach, bottleship::web::now())
        .await;
    db.close().await;
    let why = match connected? {
        Ok(connected) => match connected.outcome {
            Outcome::Taken(_) => {
                println!("Traefik now sends {domain} to Bottleship.");
                if let Some(resolver) = connected.resolver {
                    println!("Its certificate comes from {resolver}, as your other addresses do.");
                }
                for first in &connected.first {
                    println!("{}", words::runs_first(first));
                }
                return Ok(());
            }
            outcome => words::plain(&outcome),
        },
        Err(DomainRefused::NotAName(_) | DomainRefused::HomeName) => {
            format!("{domain} isn't a web address of your own, like home.example.com.")
        }
        Err(DomainRefused::WebsiteHasIt) => {
            format!("a subdomain in Bottleship already has {domain}.")
        }
        Err(DomainRefused::WhileOnline) => {
            "it is online. Use the Proxy page, or run bottleship offline first.".to_string()
        }
    };
    Err(why.into())
}

/// `bottleship traefik-disconnect`: 3 when apps would become open.
async fn traefik_disconnect(how: &[&str]) -> ExitCode {
    const WOULD_OPEN: u8 = 3;
    let (look, even_open) = match how {
        [] => (false, false),
        ["--look"] => (true, false),
        ["--even-open"] => (false, true),
        _ => return not_understood(),
    };
    match let_go_of_traefik(look, even_open).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(WOULD_OPEN),
        Err(error) => {
            eprintln!("Bottleship could not do that: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn let_go_of_traefik(
    look: bool,
    even_open: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    use bottleship::traefik::{Removal, words};
    let config = Config::from_env()?;
    let (db, auth, traefik) = open_traefik(&config).await?;
    // One that was cut off may still be busy, or have left its file.
    if !look {
        traefik.wait_for_the_other().await?;
    }
    if !traefik.has_something_there().await? {
        if !look {
            println!("Bottleship doesn't use Traefik. Nothing was changed.");
        }
        db.close().await;
        return Ok(true);
    }
    let without = traefik.without().await?;
    let open: Vec<String> = without
        .iter()
        .flat_map(|without| without.opened())
        .map(|(address, name, by)| words::would_open(name, address, &by))
        .collect();
    if look || (!open.is_empty() && !even_open) {
        for one in &open {
            println!("{one}");
        }
        db.close().await;
        return Ok(look);
    }
    // First: online, Bottleship answers only through its proxy.
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let went_home = auth
        .go_home_network_from_server_shell(bottleship::web::now())
        .await?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let removed = traefik
        .take_away_from_server_shell(bottleship::web::now())
        .await;
    db.close().await;
    if went_home {
        println!("Bottleship is back in home-network mode.");
    }
    match removed? {
        Removal::Removed { confirmed: true } => println!("{}", words::STOPPED),
        Removal::Removed { confirmed: false } => println!("{}", words::STOPPED_UNSURE),
        Removal::NoFolder => return Err(words::NO_FOLDER.into()),
        Removal::CouldNotRead(why) | Removal::CouldNotWrite(why) => {
            return Err(words::could_not_write(&why).into());
        }
    }
    Ok(true)
}

/// `bottleship machine-add <name>` (#513): prints only the pairing code.
async fn machine_add(name: &str) -> Result<(), Box<dyn std::error::Error>> {
    use bottleship::machines::AddRefused;
    let config = Config::from_env()?;
    let (db, _) = open(&config).await?;
    let wanted = name.to_string();
    let made = db
        .call(move |db| {
            let transaction = db.transaction()?;
            let made = bottleship::machines::add_from_server_shell(
                &transaction,
                &wanted,
                bottleship::web::now(),
            )?;
            transaction.commit()?;
            Ok(made)
        })
        .await;
    db.close().await;
    match made? {
        Ok(code) => {
            println!("{}", code.shown());
            Ok(())
        }
        Err(AddRefused::NameMissing) => Err("the host needs a name.".into()),
        Err(AddRefused::NameTooLong) => Err("that name is longer than 60 letters.".into()),
        Err(AddRefused::TooMany) => Err("there are too many hosts already.".into()),
    }
}

/// `bottleship has-admin` (#513): fails until an Admin with two-factor exists.
async fn has_admin() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    let has = auth.has_admin_with_two_factor().await;
    db.close().await;
    if has? {
        println!("There is an Admin with two-factor.");
        return Ok(());
    }
    println!("There is no Admin with two-factor yet.");
    std::process::exit(1)
}

/// `bottleship offline`: back to home-network mode, from the server itself.
async fn offline() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let changed = auth
        .go_home_network_from_server_shell(bottleship::web::now())
        .await;
    db.close().await;
    if changed? {
        println!(
            "Bottleship is back in home-network mode. It now answers only devices on the home network, at its local address (for example http://your-server:{}). Caddy is unchanged: visitors who reach Bottleship through it are told Bottleship is not online. To go online again, use the Proxy page.",
            config.port
        );
    } else {
        println!("Bottleship was already in home-network mode. Nothing was changed.");
    }
    Ok(())
}

async fn theme_reset() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let (db, auth) = open(&config).await?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the bottleship command on the server itself"
    )]
    let reset = auth
        .reset_look_from_server_shell(bottleship::web::now())
        .await;
    db.close().await;
    reset?;
    println!("Bottleship is back to the Default theme, with no custom CSS.");
    Ok(())
}

/// `bottleship restore <file>`: with Bottleship stopped, checks the backup and puts it
/// in place. What was there is kept aside.
async fn restore(file: &str) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    bottleship::db::prepare_data_dir(&config.data_dir)?;
    let backup =
        std::fs::File::open(file).map_err(|error| format!("can't open {file}: {error}"))?;
    // Find out now whether Bottleship is running, before asking for anything.
    drop(bottleship::backup::restore::InUse::take(&config.data_dir)?);
    // Room for it first (step 46): what is unpacked is never bigger than the
    // locked file, so its size is enough to ask for.
    let size = backup.metadata().map(|found| found.len()).unwrap_or(0);
    bottleship::backup::check_room(&config.data_dir, size)?;
    let passphrase = read_passphrase()?;
    println!("Checking and restoring the backup. A big one takes a while…");
    let data_dir = config.data_dir.clone();
    let restored = tokio::task::spawn_blocking(move || {
        bottleship::backup::restore::restore_now(
            &data_dir,
            std::io::BufReader::new(backup),
            &passphrase,
            bottleship::web::now(),
        )
    })
    .await??;
    let made = bottleship::backup::restore::stamp(restored.note.made_at);
    println!(
        "Restored the backup made {made} (UTC) by Bottleship {}. Start Bottleship again to use it.",
        restored.note.bottleship_version
    );
    if !restored.note.website_files {
        println!(
            "This backup had no subdomain files: the ones already here were kept. A subdomain whose files are missing needs its HTML uploading again."
        );
    }
    if let Some(old) = restored.kept_old {
        println!(
            "What was in the data folder before is in {}. Delete it once Bottleship works as expected.",
            old.display()
        );
    }
    Ok(())
}

/// The backup passphrase: from `BOTTLESHIP_BACKUP_PASSPHRASE`, or typed (hidden
/// as it is typed, when there is a terminal).
fn read_passphrase() -> Result<String, Box<dyn std::error::Error>> {
    if let Ok(passphrase) = std::env::var("BOTTLESHIP_BACKUP_PASSPHRASE")
        && !passphrase.is_empty()
    {
        return Ok(passphrase);
    }
    let passphrase = read_hidden("Backup passphrase: ")?;
    if passphrase.is_empty() {
        return Err(
            "no passphrase was typed. Type it, or set BOTTLESHIP_BACKUP_PASSPHRASE.".into(),
        );
    }
    Ok(passphrase)
}

/// One line of standard input. A person is asked, and doesn't see it.
fn read_hidden(question: &str) -> std::io::Result<String> {
    let hidden = hide_typing();
    if hidden.is_some() {
        eprint!("{question}");
    }
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line);
    if let Some(shown_again) = hidden {
        shown_again();
        eprintln!();
    }
    read?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

/// Stops the terminal showing what is typed. Gives back what turns it on
/// again, or `None` with no terminal.
#[cfg(unix)]
fn hide_typing() -> Option<impl FnOnce()> {
    use rustix::termios::{LocalModes, OptionalActions, isatty, tcgetattr, tcsetattr};
    let stdin = std::io::stdin();
    if !isatty(&stdin) {
        return None;
    }
    let before = tcgetattr(&stdin).ok()?;
    let mut quiet = before.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    tcsetattr(&stdin, OptionalActions::Now, &quiet).ok()?;
    Some(move || {
        let _ = tcsetattr(std::io::stdin(), OptionalActions::Now, &before);
    })
}

#[cfg(not(unix))]
fn hide_typing() -> Option<fn()> {
    None
}

/// Resolves on Ctrl+C or when the container runtime asks Bottleship to stop.
/// Without this, `docker stop` would wait ten seconds and then kill it.
async fn shutdown_signal() {
    let mut terminate = signal(SignalKind::terminate()).ok();
    let terminated = async {
        match terminate.as_mut() {
            Some(stream) => {
                stream.recv().await;
            }
            None => std::future::pending().await,
        }
    };

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminated => {}
    }
}
