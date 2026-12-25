//! Mediarr HTTP server: JSON API under `/api/v1`, the realtime channel and the embedded web
//! interface.

pub mod api;
pub mod assets;
pub mod auth;
pub mod cli;
pub mod guard;
pub mod tls;
pub mod tokens;
#[cfg(feature = "tray")]
pub mod tray;
pub mod update;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::config::{Config, Overrides};
use mediarr_core::logs::{Console, ConsoleFilter, ProcessLog};
use mediarr_core::media::MediaModule;
use mediarr_core::{Background, Core};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

pub use cli::Cli;

pub use mediarr_fs::SAFE_MODE_MARKER;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the data directory {0} is a filesystem root; choose a directory of its own")]
    DataDirIsRoot(String),
    #[error(transparent)]
    Http(#[from] mediarr_http::Error),
    #[error(transparent)]
    Core(#[from] mediarr_core::Error),
    #[error("the hosts of the metadata providers could not be registered: {0}")]
    MetadataHosts(#[from] mediarr_http::GuardError),
    #[error("the data directory could not be created: {0}")]
    DataDir(#[from] mediarr_fs::FsError),
    #[error(
        "the data directory {0} cannot be made: the directory that is to hold it does not exist, and in safe mode nothing outside the data directory is created"
    )]
    DataDirParentMissing(std::path::PathBuf),
    #[error("safe mode could not be made the rule for the process: {0}")]
    SafeMode(mediarr_fs::FsError),
    #[error("could not listen on {address}: {source}")]
    Listen { address: SocketAddr, source: std::io::Error },
    #[error("the server stopped: {0}")]
    Serve(std::io::Error),
    #[error("another Mediarr process has taken over the database")]
    TakenOver,
}

/// How long open connections have to finish after stopping begins, before they are dropped so
/// the process can go on stopping. A stalled upload or a half-sent request must not hold a
/// stop, a restart or an in-place update open for ever.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// How long stopping may take in all: open connections, changes that outlived their request and
/// running commands together. Docker and systemd are told to wait 45 seconds before they end the
/// process by force; the rest is for writing out the log and closing the database.
const STOP_WITHIN: Duration = Duration::from_secs(35);

/// The media types this application serves.
pub fn media_modules() -> Vec<Arc<dyn MediaModule>> {
    vec![Arc::new(mediarr_movies::Movies), Arc::new(mediarr_tv::Tv), Arc::new(mediarr_music::Music)]
}

/// Reads the configuration and builds the two gates: the filesystem gate and the outbound
/// HTTP client. They are created here, once, from the same safe mode setting; everything that
/// touches the disk or the network receives them from the core. Safe mode is on when it was
/// asked for or when the data directory is marked as holding imported data (see
/// [`SAFE_MODE_MARKER`]).
pub(crate) async fn gates(overrides: &Overrides) -> Result<(Config, Fs, HttpClient), StartError> {
    // Reading needs no permission, so a gate that allows no change at all is enough to find
    // out what the real one must be.
    let reader = Fs::read_only();
    let mut config = Config::load(overrides, &reader).await?;

    // With a root as data directory every path would count as the application's own.
    let located = mediarr_fs::resolve(&config.data_dir).unwrap_or_else(|_| config.data_dir.clone());
    if located.parent().is_none() {
        return Err(StartError::DataDirIsRoot(config.data_dir.display().to_string()));
    }
    // The gate itself reads the mark: a marked data directory is in safe mode whatever was
    // asked for here.
    #[allow(clippy::disallowed_methods)] // The one place the filesystem gate is built.
    let fs = Fs::new(mediarr_fs::FsConfig { safe_mode: config.safe_mode, app_data: config.data_dir.clone() });
    if fs.safe_mode() && !config.safe_mode {
        tracing::warn!(data_dir = %located.display(), "the data directory is marked as holding imported data: safe mode is on");
        config.safe_mode = true;
    }
    // The hosts of the metadata providers, which are web content: read, and in safe mode
    // read only from these.
    let mut hosts = mediarr_metadata::hosts()?;
    hosts.merge(&mediarr_importlists::hosts()?);
    hosts.merge(&mediarr_trash::hosts()?);
    // The default time server of the clock check: a question about the time, nothing more.
    let mut time = mediarr_http::policy::Policy::new();
    time.allow_web_content(
        "time server",
        mediarr_http::policy::WebContent::host(mediarr_http::ntp::DEFAULT_SERVER).and_subdomains(),
    )?;
    hosts.merge(&time);
    #[allow(clippy::disallowed_methods)] // The one place the HTTP client is built.
    let http = HttpClient::builder().policy(hosts).safe_mode(config.safe_mode).build()?;
    Ok((config, fs, http))
}

/// Reads the configuration and builds the application core with the given media types.
/// Nothing runs in the background until the caller starts the core.
///
/// This does not hold the process to safe mode: a process can only ever be held to one data
/// directory, and that is a decision for the program, which makes it in [`serve`].
pub async fn open(overrides: &Overrides, modules: Vec<Arc<dyn MediaModule>>) -> Result<Core, StartError> {
    let (config, fs, http) = gates(overrides).await?;
    // The data directory is the application's own, so this is allowed in safe mode too.
    fs.create_dir_all(fs.app_data()).await.map_err(|e| {
        if e.is_safe_mode() {
            StartError::DataDirParentMissing(fs.app_data().to_path_buf())
        } else {
            StartError::DataDir(e)
        }
    })?;
    let core = Core::open_with(config, fs, http, modules, extensions()).await?;
    connect_services(&core);
    use_config_file(&core, overrides);
    Ok(core)
}

/// Opens the application as a start would (the data directory, the database and its
/// migrations, every extension) and closes it again, serving nothing. A new program proves
/// this way that it can take over before an update hands over to it.
pub async fn check_start(
    overrides: &Overrides,
    modules: Vec<Arc<dyn MediaModule>>,
) -> Result<(), StartError> {
    let core = open(overrides, modules).await?;
    core.close().await;
    Ok(())
}

/// Runs `mediarr migrate` on a stopped application: opens the data directory and the database
/// as a starting application does, without serving anything, and imports the installs given
/// (or, with `--dry-run`, only reports). The report is stored like that of an import started
/// from the web interface.
pub async fn migrate(
    overrides: &Overrides,
    args: &cli::Migrate,
) -> Result<mediarr_migrate::model::RunDetail, StartError> {
    if args.from.is_empty() && args.sqlite.is_empty() {
        return Err(StartError::Core(mediarr_core::Error::invalid(
            "give at least one install: --from NAME=URL,KEY, --from ENTRY of .env.live, or --sqlite PATH",
        )));
    }
    // Opening the core takes the data directory and the database for this process, so a
    // running Mediarr makes this stop before anything is read.
    let core = open(overrides, media_modules()).await?;
    let outcome = async {
        let migrator = core
            .service::<mediarr_migrate::Migrator>()
            .ok_or_else(|| mediarr_core::Error::Internal("the importer is not attached".into()))?;
        let sources = mediarr_migrate::service::cli_sources(&args.from, &args.sqlite).await?;
        let mut folder_mappings = Vec::new();
        for given in &args.map_folder {
            let Some((from, to)) = given.split_once('=') else {
                return Err(StartError::Core(mediarr_core::Error::invalid(format!(
                    "--map-folder {given}: give it as THEIRS=HERE"
                ))));
            };
            folder_mappings
                .push(mediarr_migrate::model::FolderMapping { from: from.to_string(), to: to.to_string() });
        }
        let plan =
            migrator.create_plan(mediarr_migrate::model::PlanInput { sources, folder_mappings }).await?;
        let request = mediarr_migrate::model::RunRequest {
            plan_id: plan.id,
            dry_run: args.dry_run,
            overwrite: args.overwrite,
        };
        let detail = migrator.execute(&request, None).await;
        // The subtitles of the files it brought are looked at in the background, which ends with
        // this command. The next start goes through the whole library for them at once.
        if !args.dry_run {
            let (index, body) = (mediarr_subtitles::tasks::INDEX, serde_json::Value::Null);
            if let Err(error) = core.commands().push(index, body, Priority::Normal, Trigger::System).await {
                tracing::warn!(%error, "subtitle index not queued");
            }
        }
        Ok::<_, StartError>(detail?)
    }
    .await;
    core.close().await;
    outcome
}

/// What `lift-safe-mode` found and took away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifted {
    /// The data directory carried the mark.
    pub data_dir: bool,
    /// A SQLite database outside the data directory had a mark beside it.
    pub beside_database: bool,
    /// The database carried the mark.
    pub database: bool,
}

/// Takes the safe-mode mark off the data directory and the database `overrides` name: the
/// `lift-safe-mode` command, which the user runs on a stopped application. Only the program's
/// `main` calls this; nothing in the running application can reach it, and there is no way to
/// it through the API: only the person running the machine lifts safe mode.
///
/// It takes the data directory and the database for itself first, exactly as a starting
/// application does, so it refuses while another process works on either. Nothing is
/// migrated or restored, and a SQLite database that does not exist is not created.
pub async fn lift_safe_mode(overrides: &Overrides) -> Result<Lifted, StartError> {
    let (config, fs, _http) = gates(overrides).await?;
    let database = config.database.to_db_config();
    let lock = fs.app_data().join(mediarr_fs::INSTANCE_LOCK);
    let held = match fs.lock_exclusive(&lock).await {
        Ok(held) => held,
        Err(e) if e.io_kind() == Some(std::io::ErrorKind::WouldBlock) => {
            return Err(StartError::Core(mediarr_core::Error::AlreadyRunning(format!(
                "the data directory {} is in use by a running Mediarr (its lock file {} is held); stop it first",
                fs.app_data().display(),
                lock.display()
            ))));
        }
        Err(e) => return Err(e.into()),
    };
    // Take the mark off the data directory now, while its lock is held. Safe mode refuses to
    // open a database that lives outside the data directory, so the database must be reached by
    // a gate that is no longer in safe mode; lifting the data directory's own mark first is what
    // lets such a gate be built. The data directory is the application's own, so this needs no
    // gate of its own.
    let data_dir = match mediarr_fs::lift_safe_mode_mark(fs.app_data()) {
        Ok(lifted) => lifted,
        Err(e) => {
            drop(held);
            return Err(StartError::DataDir(e));
        }
    };
    // A second gate, not in safe mode, for the database and the mark beside it: the data
    // directory no longer forces safe mode now its mark is gone, but the database file itself
    // may live outside the data directory, where the first gate would still refuse it.
    #[allow(clippy::disallowed_methods)] // A gate held by nothing, only to reach the database while lifting.
    let open_fs = Fs::new(mediarr_fs::FsConfig { safe_mode: false, app_data: fs.app_data().to_path_buf() });
    let db_lock = match mediarr_db::lock_instance(&database, &open_fs).await {
        Ok(held) => held,
        Err(mediarr_db::Error::InUse(who)) => {
            drop(held);
            return Err(StartError::Core(mediarr_core::Error::AlreadyRunning(format!(
                "{who}; stop it first"
            ))));
        }
        Err(e) => {
            drop(held);
            return Err(StartError::Core(e.into()));
        }
    };
    let lifted = async {
        // A database that is not there carries no mark, and is not made just to look.
        let exists = match &database {
            mediarr_db::DbConfig::Sqlite { path } => open_fs.exists(&open_fs.database_file(path)?).await,
            mediarr_db::DbConfig::Postgres { .. } => true,
        };
        // If this fails the database keeps its mark, so the command can simply be run again.
        let in_database = match exists {
            true => {
                let db =
                    mediarr_db::Db::connect(&database, &open_fs).await.map_err(mediarr_core::Error::from)?;
                let lifted = db.lift_safe_mode_mark().await.map_err(mediarr_core::Error::from);
                if let Err(e) = db.close().await {
                    tracing::warn!(error = %e, "the database did not close cleanly");
                }
                lifted?
            }
            false => false,
        };
        // The mark beside a SQLite database that lives in a directory of its own.
        let beside_database = match &database {
            mediarr_db::DbConfig::Sqlite { path } => match open_fs.database_file(path)?.parent() {
                Some(folder)
                    if mediarr_fs::resolve(folder).ok() != mediarr_fs::resolve(open_fs.app_data()).ok() =>
                {
                    mediarr_fs::lift_safe_mode_mark(folder)?
                }
                _ => false,
            },
            mediarr_db::DbConfig::Postgres { .. } => false,
        };
        Ok::<_, StartError>(Lifted { data_dir, beside_database, database: in_database })
    }
    .await;
    db_lock.release().await;
    drop(held);
    lifted
}

/// The parts of the application attached to the core besides the media types.
pub fn extensions() -> Vec<Arc<dyn mediarr_core::extension::Extension>> {
    vec![
        mediarr_metadata::extension(),
        Arc::new(mediarr_indexers::extension::IndexersExtension),
        mediarr_downloads::extension(),
        mediarr_releases::extension::extension(),
        mediarr_mediaservers::extension(),
        mediarr_users::extension(),
        mediarr_import::extension(),
        mediarr_metafiles::extension(),
        mediarr_notifications::extension(),
        mediarr_subtitles::extension(),
        mediarr_importlists::extension(),
        mediarr_movies::extension(),
        mediarr_tv::extension(),
        mediarr_music::extension(),
        mediarr_trash::extension(),
        mediarr_maintenance::extension(),
        mediarr_migrate::extension(),
    ]
}

/// Lets the extensions use one another where one needs what another offers: the download
/// clients fetch releases' files through the indexers they were found on.
fn connect_services(core: &Core) {
    // The JSON columns outside the core that may name tags; a tag named in one is in use. The
    // settings of import lists, notifications, indexers and download clients are not among them:
    // a tag there is one of the other program, whose number says nothing about the tags here.
    for (table, column) in [
        ("movie_collection", "tags"),
        ("notification", "tags"),
        ("media_request", "tags"),
        ("request_rule", "tags"),
        ("app_user", "settings"),
        ("custom_format", "specifications"),
        ("maintenance_rule", "definition"),
    ] {
        core.tags().held_in(table, column);
    }
    if let (Some(downloads), Some(indexers)) = (
        core.service::<mediarr_downloads::Downloads>(),
        core.service::<mediarr_indexers::service::Indexers>(),
    ) {
        downloads.set_indexer_fetch(Arc::new(api::downloads::IndexerFiles(indexers)));
    }
}

/// The OpenAPI description of the HTTP API: what `GET /api/v1/openapi.json` serves.
pub fn openapi() -> utoipa::openapi::OpenApi {
    api::openapi().clone()
}

/// Writes the description of the HTTP API as indented JSON, ending with a line break.
pub fn write_openapi(mut out: impl std::io::Write) -> std::io::Result<()> {
    serde_json::to_writer_pretty(&mut out, api::openapi())?;
    out.write_all(b"\n")?;
    out.flush()
}

/// Builds the complete application router, under the configured URL base.
/// Tells the backups which configuration file the application was started with: a copy of
/// that file, with its secrets removed, is what a backup holds. Without a file named on the
/// command line or in the environment, `config.toml` in the data directory is the one.
fn use_config_file(core: &Core, overrides: &Overrides) {
    if let Some(path) = &overrides.config_file {
        core.backups().use_config_file(Some(path.clone()));
    }
}

pub fn router(core: Core) -> Router {
    let base = core.config().url_base.clone();
    // While changes are not accepted (a backup being loaded, and after that until the
    // restart), every request that would change something is refused, whichever it is.
    let api = api::router()
        // Closest to the handler, and inside the task `finish_changes` runs it in: a request
        // somebody is waiting for gives up after a short while when it needs a title whose files
        // are being moved, renamed, scanned, deleted or imported, answering with a conflict that
        // names the title instead of holding the request until that long work is over. It must
        // sit inside `finish_changes`: the task that one spawns would not otherwise carry the
        // mark that tells the title's turn that a person is waiting.
        .layer(axum::middleware::from_fn(|request: axum::extract::Request, next: axum::middleware::Next| {
            mediarr_import::answering_a_person(next.run(request))
        }))
        // Once a change is allowed and who asks is known, run it to the end even if the caller's
        // connection drops, so a long move or import is never left half done.
        .layer(axum::middleware::from_fn(api::finish_changes))
        .layer(axum::middleware::from_fn_with_state(
            core.clone(),
            api::system::refuse_changes_when_none_are_accepted,
        ))
        // Outside the refusal, so that who asks is known before anything else is answered.
        .layer(axum::middleware::from_fn_with_state(core.clone(), auth::authenticate));
    let feeds = Router::new()
        .route("/{id}/api", axum::routing::get(api::indexers::newznab))
        .route("/{id}/download", axum::routing::get(api::indexers::download))
        .layer(axum::middleware::from_fn_with_state(core.clone(), auth::authenticate_feed));
    let app = Router::new()
        .nest("/api/v1", api)
        // Where Prowlarr serves each indexer's Newznab or Torznab API and its downloads, so
        // that programs set up for Prowlarr's addresses find them at the same place.
        .merge(feeds)
        .fallback(assets::serve)
        .with_state(core.clone());
    let app = if base.is_empty() {
        app
    } else {
        Router::new().fallback(below_base).with_state((Arc::<str>::from(base), app))
    };
    guarded(core, app)
}

/// Puts what every request passes through around `app`: the check of where a request comes
/// from, and outside it the answer for handling that panics, so that nothing a handler does
/// can leave a caller without an answer or stop the server answering.
pub fn guarded(core: Core, app: Router) -> Router {
    app.layer(axum::middleware::from_fn_with_state(core, guard::check))
        .layer(axum::middleware::from_fn(api::answer_panics))
}

/// Serves the application below the URL base: the base is taken off the address and the rest
/// is handled as if there were none. Outside the base there is nothing, except that the bare
/// address points to where the application lives.
async fn below_base(
    axum::extract::State((base, app)): axum::extract::State<(Arc<str>, Router)>,
    mut request: axum::extract::Request,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use tower::ServiceExt;

    let path = request.uri().path();
    let rest = match path.strip_prefix(&*base) {
        Some("") => "/",
        Some(rest) if rest.starts_with('/') => rest,
        _ if path == "/" => return axum::response::Redirect::temporary(&format!("{base}/")).into_response(),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let inside = match request.uri().query() {
        Some(query) => format!("{rest}?{query}"),
        None => rest.to_string(),
    };
    match inside.parse() {
        Ok(uri) => *request.uri_mut() = uri,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    }
    match app.oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    }
}

/// How a run of the server ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// It was told to stop.
    Stopped,
    /// A restart was asked for: the program is to start itself again.
    Restart,
}

/// Set once the process shows a tray icon.
static TRAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Says that the process shows a tray icon, for its runtime mode.
pub fn set_tray_mode() {
    TRAY.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// How the process is run (upstream's `RuntimeMode`): `tray` with a tray icon, `docker` in a
/// container, `service` under a service manager, `console` otherwise.
pub fn runtime_mode() -> &'static str {
    if TRAY.load(std::sync::atomic::Ordering::Relaxed) {
        "tray"
    } else if mediarr_core::host::in_container() {
        "docker"
    } else if std::env::var_os("INVOCATION_ID").is_some() || std::env::var_os("NOTIFY_SOCKET").is_some() {
        // systemd sets these for the services it starts.
        "service"
    } else {
        "console"
    }
}

/// Runs the application with the given media types until it is told to stop.
///
/// `stop` resolves when the process should shut down. Requests in flight are finished,
/// running commands get a moment to end, and the database is closed before this returns.
pub async fn serve(
    cli: &Cli,
    modules: Vec<Arc<dyn MediaModule>>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<Exit, StartError> {
    serve_reporting(cli, modules, stop, |_, _| {}).await
}

/// [`serve`], calling `listening` once the application is started and listening, with the
/// core and the address of the interface on this machine.
pub async fn serve_reporting(
    cli: &Cli,
    modules: Vec<Arc<dyn MediaModule>>,
    stop: impl Future<Output = ()> + Send + 'static,
    listening: impl FnOnce(&Core, &str),
) -> Result<Exit, StartError> {
    let (config, fs, http) = gates(&cli.overrides()).await?;
    // In safe mode, safe mode becomes the rule for the whole process, for as long as it runs:
    // no gate built anywhere in it, by any code, can then do what these gates refuse.
    if fs.safe_mode() {
        fs.hold_process_to_safe_mode().map_err(StartError::SafeMode)?;
    }
    // A new version that has not come up yet is counted here, and put back when it failed.
    update::on_start(&fs, &config).await;
    let (update_fs, update_config) = (fs.clone(), config.clone());
    let served = serve_opened(cli, modules, stop, listening, config, fs, http).await;
    match &served {
        Err(error) => update::on_failed_start(&update_fs, &update_config, &error.to_string()).await,
        // The database is closed: an update chosen for this restart is put in place now.
        Ok(Exit::Restart) => update::on_restart(&update_fs, &update_config).await,
        Ok(Exit::Stopped) => {}
    }
    served
}

async fn serve_opened(
    cli: &Cli,
    modules: Vec<Arc<dyn MediaModule>>,
    stop: impl Future<Output = ()> + Send + 'static,
    listening: impl FnOnce(&Core, &str),
    config: Config,
    fs: Fs,
    http: HttpClient,
) -> Result<Exit, StartError> {
    // The socket comes first: a second process started with the same settings stops here,
    // before it has created, migrated or restored anything.
    let address = SocketAddr::new(config.bind, config.port);
    #[allow(clippy::disallowed_types)] // The one socket the application listens on.
    let bound = tokio::net::TcpListener::bind(address).await;
    let listener = bound.map_err(|source| StartError::Listen { address, source })?;
    // The data directory is the application's own, so this is allowed in safe mode too.
    fs.create_dir_all(fs.app_data()).await.map_err(|e| {
        if e.is_safe_mode() {
            StartError::DataDirParentMissing(fs.app_data().to_path_buf())
        } else {
            StartError::DataDir(e)
        }
    })?;
    // Opening takes the data directory and the database for this process alone, and refuses
    // data that carries the safe-mode mark unless safe mode is on.
    let core = Core::open_with(config, fs, http, modules, extensions()).await?;
    connect_services(&core);
    update::attach(&core)?;
    use_config_file(&core, &cli.overrides());
    store_log_of(&core);
    let config = core.config().clone();
    core.start(&Background::default()).await?;
    tokens::encrypt_at_start(&core);
    if let Some(users) = core.service::<mediarr_users::Users>() {
        let auth = users.auth_settings();
        if auth.method == mediarr_users::settings::AuthMethod::External && auth.trusted_proxies.is_empty() {
            tracing::warn!(
                "sign-in is external but no trusted proxy is named, so nobody can sign in through a proxy; name it with --trusted-proxy"
            );
        }
        if config.auth.method.is_some() {
            tracing::info!(method = ?auth.method, "the sign-in method is fixed by the configuration");
        }
    }
    tracing::info!(
        %address,
        url_base = %config.url_base,
        data_dir = %config.data_dir.display(),
        database = ?config.database,
        safe_mode = config.safe_mode,
        workers = config.workers,
        version = env!("CARGO_PKG_VERSION"),
        "mediarr listening"
    );
    listening(&core, &local_url(&config));
    update::on_serving(&core).await;
    // Stopping is asked for by the signal the caller waits for, or from inside the
    // application: the Shutdown and Restart commands.
    let (ending, ended) = tokio::sync::watch::channel(false);
    let lifecycle = core.lifecycle().clone();
    // Set when another Mediarr process takes this database over: from then on this process's
    // connections are closed and it can serve nothing, so it stops as for a signal and ends
    // with an error code. `taken_over` never resolves for SQLite or when no lock is held.
    let taken_over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let db = core.db().clone();
    let taken_flag = taken_over.clone();
    tokio::spawn(async move {
        tokio::select! {
            () = stop => {}
            _ = lifecycle.wait() => {}
            () = db.taken_over() => {
                taken_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                tracing::error!("another Mediarr process works on this database; stopping");
            }
        }
        let _ = ending.send(true);
    });
    let until_ended = |mut ended: tokio::sync::watch::Receiver<bool>| async move {
        let _ = ended.wait_for(|ended| *ended).await;
    };
    // Once stopping has begun, a second stop signal (another Ctrl-C, or another termination
    // signal) ends the process at once, so an operator is never left waiting on a connection
    // that will not close. The listener for it is set up only after stopping begins, so the
    // first signal does not trip it.
    {
        let begun = until_ended(ended.clone());
        tokio::spawn(async move {
            begun.await;
            stop_signal().await;
            tracing::warn!("a second stop signal arrived; ending now without waiting for open connections");
            finish_logging().await;
            std::process::exit(0);
        });
    }
    // The commands are told first. The waiting ones stay in the queue for the next start, and the
    // running ones have the whole time to end in, not just what the open connections leave.
    let stop_begun = Arc::new(std::sync::OnceLock::new());
    {
        let (begun, core, stop_begun) = (until_ended(ended.clone()), core.clone(), stop_begun.clone());
        tokio::spawn(async move {
            begun.await;
            let _ = stop_begun.set(std::time::Instant::now());
            core.begin_stop().await;
        });
    }
    follow_console_level(&core);
    let host: mediarr_core::host::HostSettings = core.settings().get();
    let https =
        if host.enable_ssl { serve_https(&core, &host, until_ended(ended.clone())).await } else { None };
    if host.launch_browser {
        let (fs, url) = (core.fs().clone(), local_url(&config));
        tokio::spawn(async move {
            if let Err(error) = fs.open_in_browser(&url).await {
                tracing::info!(%error, "the browser could not be opened");
            }
        });
    }
    // Open connections are given a fixed time to finish after stopping begins; without it a
    // stalled upload or a half-sent request (which needs no account) would hold a stop, a
    // restart or an in-place update open with no limit, leaving Mediarr neither answering nor
    // coming back. When the grace runs out the remaining connections are dropped and stopping
    // goes on, so a service manager's own time-out does not have to force the process down.
    let grace = {
        let begun = until_ended(ended.clone());
        async move {
            begun.await;
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        }
    };
    let http =
        axum::serve(listener, router(core.clone()).into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(until_ended(ended));
    let served = tokio::select! {
        result = async {
            let result = http.await;
            if let Some(https) = https {
                let _ = https.await;
            }
            result
        } => result,
        () = grace => {
            tracing::warn!("open connections did not finish within the shutdown grace period; closing them");
            Ok(())
        }
    };
    // Changes that outlived their request (a move or import whose caller left) run against a
    // live core; give them a moment to finish before it is stopped.
    let stop_begun = *stop_begun.get_or_init(std::time::Instant::now);
    let left = || STOP_WITHIN.saturating_sub(stop_begun.elapsed());
    api::wait_for_finishing_changes(left().min(Duration::from_secs(20))).await;
    core.stop(left()).await;
    // The last things this run reports, said while the stored log still takes them: closing
    // the core is what writes them out and ends the stored log.
    if let Err(error) = &served {
        tracing::error!(%error, "the server stopped serving on its own");
    }
    let exit = match core.lifecycle().requested() {
        Some(mediarr_core::host::StopRequest::Restart) => {
            tracing::info!("mediarr stopped and starts again");
            Exit::Restart
        }
        _ => {
            tracing::info!("mediarr stopped");
            Exit::Stopped
        }
    };
    core.close().await;
    if taken_over.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(StartError::TakenOver);
    }
    served.map_err(StartError::Serve).map(|()| exit)
}

/// The address of the interface on this machine, for the browser.
fn local_url(config: &Config) -> String {
    let host = match config.bind {
        std::net::IpAddr::V4(v4) if v4.is_unspecified() => "localhost".to_string(),
        std::net::IpAddr::V6(v6) if v6.is_unspecified() => "localhost".to_string(),
        std::net::IpAddr::V6(v6) => format!("[{v6}]"),
        address => address.to_string(),
    };
    format!("http://{host}:{}{}/", config.port, config.url_base)
}

/// Serves the application over HTTPS as well, on the port the host settings name, until
/// `stop` resolves. A certificate that cannot be used is reported and HTTPS is left off;
/// the application goes on over HTTP.
async fn serve_https(
    core: &Core,
    host: &mediarr_core::host::HostSettings,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Option<tokio::task::JoinHandle<()>> {
    let password = core.settings().get::<mediarr_core::host::HostSecrets>().ssl_key_password;
    let acceptor = match tls::acceptor(core.fs(), host, &password).await {
        Ok(acceptor) => acceptor,
        Err(error) => {
            tracing::error!(%error, "HTTPS is turned on but cannot be served; serving HTTP only");
            return None;
        }
    };
    let address = SocketAddr::new(core.config().bind, host.ssl_port);
    let listener = match tls::TlsListener::bind(address, acceptor).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::error!(%address, %error, "could not listen for HTTPS; serving HTTP only");
            return None;
        }
    };
    tracing::info!(%address, "mediarr listening for HTTPS");
    let app = router(core.clone()).into_make_service_with_connect_info::<tls::TlsPeer>();
    Some(tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).with_graceful_shutdown(stop).await {
            tracing::error!(%error, "the HTTPS server stopped serving on its own");
        }
    }))
}

/// Keeps the console at the level the log settings choose, when they choose one.
fn follow_console_level(core: &Core) {
    let Some(log) = PROCESS_LOG.get().cloned() else { return };
    let settings = core.settings().clone();
    log.set_console_level(settings.get::<mediarr_core::logs::LogSettings>().console_level);
    let mut events = core.events().subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                mediarr_core::events::Received::Event(event) if event.resource != "settings/logs" => continue,
                mediarr_core::events::Received::Closed => return,
                _ => {}
            }
            log.set_console_level(settings.get::<mediarr_core::logs::LogSettings>().console_level);
        }
    });
}

/// Resolves when the process is asked to stop: Ctrl-C, or a termination signal where the
/// platform has one.
pub async fn stop_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            // Without a way to hear Ctrl-C, only the other signal can stop the process.
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    // A Windows console being closed, or the machine shutting down; a service wrapper stops
    // the program with Ctrl-C.
    #[cfg(windows)]
    let terminate = async {
        match (tokio::signal::windows::ctrl_close(), tokio::signal::windows::ctrl_shutdown()) {
            (Ok(mut close), Ok(mut shutdown)) => {
                tokio::select! {
                    _ = close.recv() => {}
                    _ = shutdown.recv() => {}
                }
            }
            _ => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(any(unix, windows)))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

/// Why logging could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    #[error(
        "the MEDIARR_LOG environment variable is not understood: {0}. Write levels separated by commas, each for everything (debug) or for one component (mediarr_db=debug)"
    )]
    Filter(String),
    #[error("logging is already set up in this process")]
    AlreadySetUp,
}

/// Environment variable that sets console levels per component, for troubleshooting.
pub const LOG_FILTER_VARIABLE: &str = "MEDIARR_LOG";

/// Sets up the process's logging: the console on standard error, and the place the stored
/// log is connected to once the application is open (see [`serve`]).
///
/// The console level is the one the command line gives, else the environment, else `[log]
/// level` in the configuration file, else `info`. The `MEDIARR_LOG` environment variable can
/// add levels per component; one that is not understood is an error, not something to ignore.
///
/// Everything reported from here on is kept for the stored log (log files and the records
/// shown in the interface), which has levels of its own, set in the settings: what is
/// reported before the application is open waits and is stored first.
pub async fn init_logging(cli: &Cli) -> Result<(), LoggingError> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let level = match cli.log_level {
        Some(level) => level,
        // The file says it. A file that cannot be used is reported by `serve`, which reads it
        // again; until then the console runs at the built-in level.
        None => Config::load(&cli.overrides(), &Fs::read_only())
            .await
            .map(|config| config.log_level)
            .unwrap_or_default(),
    };
    let mut filter = ConsoleFilter::new(level);
    if let Some(text) = std::env::var_os(LOG_FILTER_VARIABLE) {
        let text = text.to_str().ok_or_else(|| LoggingError::Filter("it is not text".to_string()))?;
        filter = filter.with_directives(text).map_err(LoggingError::Filter)?;
    }
    let log = ProcessLog::new(Some(Console::stderr(filter)));
    tracing_subscriber::registry().with(log.clone()).try_init().map_err(|_| LoggingError::AlreadySetUp)?;
    // A process sets its logging up once; a second call has failed above.
    let _ = PROCESS_LOG.set(log);
    Ok(())
}

/// The log of this process, once [`init_logging`] has set it up.
static PROCESS_LOG: std::sync::OnceLock<ProcessLog> = std::sync::OnceLock::new();

/// Connects the stored log of `core` to the process's logging: what the process reported
/// before now is stored first, then everything it reports from now on. Without
/// [`init_logging`] there is nothing to connect to, and nothing happens.
fn store_log_of(core: &Core) {
    if let Some(log) = PROCESS_LOG.get() {
        let earlier = log.connect(core.log_layer());
        tracing::debug!(earlier, "the stored log is connected; it begins with what was reported before now");
    }
}

/// Writes what the stored log was given and not yet written, for a run that ends without
/// closing its core: a start that failed half way. The stored log takes nothing afterwards.
/// After a run that ended in order, or without [`init_logging`], there is nothing to do.
pub async fn finish_logging() {
    if let Some(log) = PROCESS_LOG.get()
        && let Some(stored) = log.disconnect()
    {
        stored.flush().await;
    }
}
