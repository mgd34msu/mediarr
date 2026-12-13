//! Mediarr with the test media type added, for tests of the interface. Not shipped.

use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use mediarr_server::{Cli, init_logging, media_modules, serve, stop_signal};

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(&cli);
    let mut modules = media_modules();
    modules.push(Arc::new(mediarr_testtype::Audiobooks));
    match serve(&cli, modules, stop_signal()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!(error = %e, "mediarr stopped with an error");
            ExitCode::FAILURE
        }
    }
}
