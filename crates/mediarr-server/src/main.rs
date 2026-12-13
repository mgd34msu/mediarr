use std::net::SocketAddr;
use std::process::ExitCode;

use clap::Parser;
use mediarr_server::{AppState, Settings, router};

#[tokio::main]
async fn main() -> ExitCode {
    let settings = Settings::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("MEDIARR_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    match run(settings).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "mediarr stopped with an error");
            ExitCode::FAILURE
        }
    }
}

async fn run(settings: Settings) -> Result<(), Box<dyn std::error::Error>> {
    let state = AppState::new(settings.clone())?;
    state.hold_process()?;
    // The data directory is inside the application zone, so making it is allowed in safe mode
    // too. The directory that is to hold it is not: in safe mode it must be there already.
    state.fs().create_dir_all(state.fs().app_data()).await.map_err(|e| {
        if e.is_safe_mode() {
            format!(
                "the data directory {} cannot be made: the directory that is to hold it does not exist, and in safe mode nothing outside the data directory is created",
                state.fs().app_data().display()
            )
        } else {
            e.to_string()
        }
    })?;

    let addr = SocketAddr::new(settings.bind, settings.port);
    #[allow(clippy::disallowed_types)] // The one socket the application listens on.
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        data_dir = %state.fs().app_data().display(),
        safe_mode = state.fs().safe_mode(),
        version = env!("CARGO_PKG_VERSION"),
        "mediarr listening"
    );
    axum::serve(listener, router(state)).with_graceful_shutdown(shutdown()).await?;
    tracing::info!("mediarr stopped");
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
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
