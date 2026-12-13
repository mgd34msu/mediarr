use std::process::ExitCode;

use clap::Parser;
use mediarr_server::{Cli, init_logging, media_modules, serve, stop_signal, write_openapi};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.openapi {
        // Describing the API needs no configuration, data directory, database or socket, so
        // none of them is touched. If nobody reads the output there is nobody to tell.
        return match write_openapi(std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    init_logging(&cli);
    match serve(&cli, media_modules(), stop_signal()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "mediarr stopped with an error");
            ExitCode::FAILURE
        }
    }
}
