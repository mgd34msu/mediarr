use std::process::ExitCode;

use clap::Parser;
use mediarr_server::{Cli, init_logging, media_modules, serve, stop_signal};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(&cli);
    match serve(&cli, media_modules(), stop_signal()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "mediarr stopped with an error");
            ExitCode::FAILURE
        }
    }
}
