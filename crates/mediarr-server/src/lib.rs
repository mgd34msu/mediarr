//! Mediarr HTTP server: JSON API under `/api/v1`, the realtime channel and the embedded web
//! interface.

pub mod api;
pub mod assets;
pub mod cli;
pub mod guard;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use mediarr_core::config::{Config, Overrides};
use mediarr_core::logs::LogLayer;
use mediarr_core::media::MediaModule;
use mediarr_core::{Background, Core};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

pub use cli::Cli;

/// Name of the file in the data directory that keeps safe mode on, whatever the command line
/// says. It is written when data from real installs is imported; only removing the file by
/// hand turns safe mode off for that data directory.
pub const SAFE_MODE_MARKER: &str = "safe-mode";

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the data directory {0} is a filesystem root; choose a directory of its own")]
    DataDirIsRoot(String),
    #[error(transparent)]
    Http(#[from] mediarr_http::Error),
    #[error(transparent)]
    Core(#[from] mediarr_core::Error),
    #[error("the data directory could not be created: {0}")]
    DataDir(#[from] mediarr_fs::FsError),
    #[error("could not listen on {address}: {source}")]
    Listen { address: SocketAddr, source: std::io::Error },
    #[error("the server stopped: {0}")]
    Serve(std::io::Error),
}

/// The media types this application serves.
pub fn media_modules() -> Vec<Arc<dyn MediaModule>> {
    vec![Arc::new(mediarr_movies::Movies), Arc::new(mediarr_tv::Tv), Arc::new(mediarr_music::Music)]
}

/// Reads the configuration and builds the application core with the given media types.
///
/// The filesystem gate and the outbound HTTP client are created here, once, from the same
/// safe mode setting; everything that touches the disk or the network receives them from the
/// core. Safe mode is on when it was asked for or when the data directory is marked as holding
/// imported data (see [`SAFE_MODE_MARKER`]). Nothing runs in the background until the caller
/// starts the core.
pub async fn open(overrides: &Overrides, modules: Vec<Arc<dyn MediaModule>>) -> Result<Core, StartError> {
    // Reading needs no permission, so a gate that allows no change at all is enough to find
    // out what the real one must be.
    let reader = Fs::new(mediarr_fs::FsConfig {
        safe_mode: true,
        app_data: overrides.data_dir.clone().unwrap_or_else(|| "./data".into()),
    });
    let mut config = Config::load(overrides, &reader).await?;

    // With a root as data directory every path would count as the application's own.
    let located = mediarr_fs::resolve(&config.data_dir).unwrap_or_else(|_| config.data_dir.clone());
    if located.parent().is_none() {
        return Err(StartError::DataDirIsRoot(config.data_dir.display().to_string()));
    }
    if located.join(SAFE_MODE_MARKER).exists() && !config.safe_mode {
        tracing::warn!(data_dir = %located.display(), "the data directory is marked as holding imported data: safe mode is on");
        config.safe_mode = true;
    }

    let fs = Fs::new(mediarr_fs::FsConfig { safe_mode: config.safe_mode, app_data: config.data_dir.clone() });
    // The data directory is the application's own, so this is allowed in safe mode too.
    fs.create_dir_all(fs.app_data()).await?;
    let http = HttpClient::builder().safe_mode(config.safe_mode).build()?;
    Ok(Core::open(config, fs, http, modules).await?)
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
pub fn router(core: Core) -> Router {
    let base = core.config().url_base.clone();
    let app = Router::new().nest("/api/v1", api::router()).fallback(assets::serve).with_state(core.clone());
    let app = if base.is_empty() {
        app
    } else {
        Router::new().fallback(below_base).with_state((Arc::<str>::from(base), app))
    };
    app.layer(axum::middleware::from_fn_with_state(core, guard::check))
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

/// Runs the application with the given media types until it is told to stop.
///
/// `stop` resolves when the process should shut down. Requests in flight are finished,
/// running commands get a moment to end, and the database is closed before this returns.
pub async fn serve(
    cli: &Cli,
    modules: Vec<Arc<dyn MediaModule>>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), StartError> {
    let core = open(&cli.overrides(), modules).await?;
    store_log_of(&core);
    let config = core.config().clone();
    let address = SocketAddr::new(config.bind, config.port);
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|source| StartError::Listen { address, source })?;
    core.start(&Background::default()).await?;
    tracing::info!(
        %address,
        url_base = %config.url_base,
        data_dir = %config.data_dir.display(),
        database = ?config.database,
        safe_mode = config.safe_mode,
        version = env!("CARGO_PKG_VERSION"),
        "mediarr listening"
    );
    let served = axum::serve(listener, router(core.clone())).with_graceful_shutdown(stop).await;
    core.shutdown(Duration::from_secs(20)).await;
    tracing::info!("mediarr stopped");
    served.map_err(StartError::Serve)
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
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

/// Sends log lines to standard error at the level the command line asks for. The
/// `MEDIARR_LOG` environment variable can set levels per component for troubleshooting.
///
/// The stored log (log files and the records shown in the interface) keeps its own levels,
/// set in the settings; it starts receiving once the application is open, see [`serve`].
pub fn init_logging(cli: &Cli) {
    use tracing_subscriber::layer::{Layer, SubscriberExt};
    use tracing_subscriber::util::SubscriberInitExt;

    let level = cli.log_level.unwrap_or_default();
    let filter = tracing_subscriber::EnvFilter::try_from_env("MEDIARR_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(level.as_str()));
    let (stored, slot) = tracing_subscriber::reload::Layer::new(None::<LogLayer>);
    let console = tracing_subscriber::fmt::layer().with_writer(std::io::stderr).with_filter(filter);
    tracing_subscriber::registry().with(stored).with(console).init();
    // A process sets its logging up once; a second call would have failed above.
    let _ = STORED_LOG.set(slot);
}

/// Where the stored log is plugged into the process's logging, once there is one.
static STORED_LOG: std::sync::OnceLock<
    tracing_subscriber::reload::Handle<Option<LogLayer>, tracing_subscriber::Registry>,
> = std::sync::OnceLock::new();

/// Lets the stored log of `core` receive what the process reports from now on. Without
/// [`init_logging`] there is nothing to plug into, and nothing happens.
fn store_log_of(core: &Core) {
    if let Some(slot) = STORED_LOG.get()
        && let Err(error) = slot.reload(Some(core.log_layer()))
    {
        tracing::error!(%error, "the stored log could not be connected: only the console shows log lines");
    }
}
