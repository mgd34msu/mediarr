use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use mediarr_server::cli::Command;
use mediarr_server::cli::restore::{Restored, restore};
use mediarr_server::{
    Cli, Exit, finish_logging, init_logging, lift_safe_mode, media_modules, migrate, serve, stop_signal,
    write_openapi,
};

/// How long the threads that work on files may take to end once everything is closed. One that
/// asks a share whose server is away gets no answer, and would keep the process from ending.
const LAST_THREADS: Duration = Duration::from_secs(3);

fn main() -> ExitCode {
    let cli = Cli::parse();
    // What only says or checks something is done before it could need much memory.
    if !cli.openapi && !cli.check_start {
        mediarr_fs::limit_memory_arenas();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        // Building the API description and some deeply nested handlers need more than the
        // 2 MiB a worker thread gets by default, most of all in a debug build.
        .thread_stack_size(16 * 1024 * 1024)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "mediarr: could not start the async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    if cli.tray && cli.command.is_none() && !cli.openapi && !cli.check_start {
        // The icon's event loop takes this thread, the main one, as macOS requires; the
        // application runs on the runtime's threads.
        #[cfg(feature = "tray")]
        {
            let code = mediarr_server::tray::run(&runtime, cli);
            runtime.shutdown_timeout(LAST_THREADS);
            return code;
        }
        #[cfg(not(feature = "tray"))]
        {
            let _ = writeln!(
                std::io::stderr(),
                "mediarr: this build has no tray icon; it is built with the cargo feature tray (see docs/install.md)"
            );
            return ExitCode::FAILURE;
        }
    }
    let code = runtime.block_on(run(cli));
    runtime.shutdown_timeout(LAST_THREADS);
    code
}

async fn run(cli: Cli) -> ExitCode {
    if cli.openapi {
        // Describing the API needs no configuration, data directory, database or socket, so
        // none of them is touched. If nobody reads the output there is nobody to tell.
        return match write_openapi(std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    if cli.check_start {
        // Only the first line of the result is read by the updater.
        return match mediarr_server::check_start(&cli.overrides(), media_modules()).await {
            Ok(()) => {
                let _ = writeln!(std::io::stdout(), "mediarr: the start check passed");
                ExitCode::SUCCESS
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "mediarr: the start check failed: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(Command::LiftSafeMode(_)) = &cli.command {
        // The flag that confirms it is required by the command line itself. This runs on a
        // stopped application and says what it did on the console only.
        return match lift_safe_mode(&cli.overrides()).await {
            Ok(lifted) => {
                let said = match (lifted.data_dir || lifted.beside_database, lifted.database) {
                    (false, false) => "there was no safe-mode mark to take away; nothing was changed",
                    (true, false) => "the safe-mode mark was taken off the data directory",
                    (false, true) => "the safe-mode mark was taken off the database",
                    (true, true) => "the safe-mode mark was taken off the data directory and the database",
                };
                let _ = writeln!(std::io::stdout(), "mediarr: {said}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "mediarr: safe mode was not lifted: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(Command::Restore(args)) = &cli.command {
        // Like the one above, this says what it did on the console only.
        return match restore(&cli.overrides(), args.backup.as_deref()).await {
            Ok(done) => {
                let _ = say_restored(std::io::stdout().lock(), &done);
                ExitCode::SUCCESS
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "mediarr: no backup was restored: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Err(e) = init_logging(&cli).await {
        // Logging is what could not be set up, so this is said without it.
        let _ = writeln!(std::io::stderr(), "mediarr: {e}");
        return ExitCode::FAILURE;
    }
    if let Some(Command::Migrate(args)) = &cli.command {
        return match migrate(&cli.overrides(), args).await {
            Ok(detail) => {
                let mut out = std::io::stdout().lock();
                if args.markdown {
                    let _ = write!(out, "{}", mediarr_migrate::report::markdown(&detail.report));
                } else {
                    let _ = writeln!(
                        out,
                        "mediarr: import {} (run {}): {}",
                        detail.summary.status, detail.summary.id, detail.report.message
                    );
                    for count in &detail.report.counts {
                        let _ = writeln!(
                            out,
                            "  {:<20} {:<22} found {:>6}  imported {:>6}  merged {:>6}  unchanged {:>6}  left removed {:>6}  skipped {:>6}  failed {:>6}",
                            count.source,
                            count.label,
                            count.found,
                            count.imported,
                            count.merged,
                            count.unchanged,
                            count.left_removed,
                            count.skipped,
                            count.failed
                        );
                    }
                    if !detail.report.unmapped.is_empty() || !detail.report.masked.is_empty() {
                        let _ = writeln!(
                            out,
                            "  {} settings had no place here and {} credentials were not given out; see the report (--markdown, or Settings, Migration)",
                            detail.report.unmapped.len(),
                            detail.report.masked.len()
                        );
                    }
                }
                finish_logging().await;
                if detail.summary.status == "completed" { ExitCode::SUCCESS } else { ExitCode::FAILURE }
            }
            Err(e) => {
                let _ = writeln!(std::io::stderr(), "mediarr: the import did not run: {e}");
                finish_logging().await;
                ExitCode::FAILURE
            }
        };
    }
    match serve(&cli, media_modules(), stop_signal()).await {
        Ok(Exit::Stopped) => ExitCode::SUCCESS,
        Ok(Exit::Restart) => {
            // Everything was closed in order; the program starts again in this one's place.
            let error = mediarr_fs::restart_current_process();
            let _ = writeln!(std::io::stderr(), "mediarr: could not start again: {error}");
            ExitCode::FAILURE
        }
        Err(e) => {
            tracing::error!(error = %e, "mediarr stopped with an error");
            // If the application got as far as having a stored log, the reason is in it too.
            finish_logging().await;
            ExitCode::FAILURE
        }
    }
}

fn say_restored(mut out: impl Write, done: &Restored) -> std::io::Result<()> {
    match done {
        Restored::Done(outcome) if outcome.pending => writeln!(
            out,
            "mediarr: the backup {} was checked and is ready; the next start replaces the database with it",
            outcome.backup.name
        ),
        Restored::Done(outcome) => writeln!(
            out,
            "mediarr: the database now holds the data of the backup {}; Mediarr can be started again",
            outcome.backup.name
        ),
        Restored::Choices(backups) if backups.is_empty() => {
            writeln!(
                out,
                "mediarr: there are no backups in the backup folder; give the path of a backup file"
            )
        }
        Restored::Choices(backups) => {
            for backup in backups {
                writeln!(
                    out,
                    "{}  {:<9}  {}",
                    backup.time.format("%Y-%m-%d %H:%M:%S UTC"),
                    backup.kind.as_str(),
                    backup.name
                )?;
            }
            Ok(())
        }
    }
}
