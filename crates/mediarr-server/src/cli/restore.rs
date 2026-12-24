//! `mediarr restore`: puts a backup back while the application is stopped, also into a database
//! this version does not start on because a newer one has upgraded it.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;

use mediarr_core::backups::{BackupInfo, BackupSettings, Backups, RestoreOutcome};
use mediarr_core::commands::{CommandQueue, Status};
use mediarr_core::config::Overrides;
use mediarr_core::entity::command;
use mediarr_core::extension::Extension;
use mediarr_core::media::MediaModule;
use mediarr_core::settings::SettingsStore;
use mediarr_core::{Error, EventBus, Result};
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use mediarr_db::{Backend, Db, DbConfig, MigrationSet, WriteError as _};
use mediarr_fs::Fs;

use crate::StartError;

/// What the command did.
#[derive(Debug)]
pub enum Restored {
    /// No backup was named: these are there, the newest first. Nothing was changed.
    Choices(Vec<BackupInfo>),
    Done(RestoreOutcome),
}

/// Restores the backup named, or lists the backups there are.
///
/// It takes the data directory and the database for itself first, as a starting application
/// does, so it refuses while another process works on either. The database is not brought up to
/// this version: only that way can the one a newer version left behind be replaced, and an
/// older version start on what was restored.
pub async fn restore(overrides: &Overrides, name: Option<&str>) -> std::result::Result<Restored, StartError> {
    let (config, fs, _http) = crate::gates(overrides).await?;
    if fs.safe_mode() {
        fs.hold_process_to_safe_mode().map_err(StartError::SafeMode)?;
    }
    let database = config.database.to_db_config();
    match name {
        // A backup can be brought to a machine Mediarr never ran on.
        Some(_) => fs.create_dir_all(fs.app_data()).await.map_err(StartError::DataDir)?,
        // Looking for backups makes nothing, so that a mistyped folder is not made either.
        None => check_there(&fs, &database).await?,
    }
    let data_dir_lock = hold_data_dir(&fs).await?;
    let database_lock = match mediarr_db::lock_instance(&database, &fs).await {
        Ok(held) => held,
        Err(mediarr_db::Error::InUse(who)) => {
            return Err(Error::AlreadyRunning(format!("{who}; stop it first")).into());
        }
        Err(error) => return Err(Error::from(error).into()),
    };
    let outcome = async {
        check_safe_mode(&fs, &database).await?;
        let db = Db::connect(&database, &fs).await?;
        let outcome = restore_in(&db, &fs, name).await;
        if let Err(error) = db.close().await {
            tracing::warn!(%error, "the database did not close cleanly");
        }
        outcome
    }
    .await;
    database_lock.release().await;
    drop(data_dir_lock);
    Ok(outcome.map_err(|error| explain_unreadable(error, &fs, &database))?)
}

/// Says what helps when SQLite cannot read the file that is to be replaced. The settings, with
/// the backup folder, are in that file, so the command cannot go past it; and only a person can
/// say that nothing in it is wanted any more. A backup that is damaged fails with an error of
/// its own.
fn explain_unreadable(error: Error, fs: &Fs, database: &DbConfig) -> Error {
    let DbConfig::Sqlite { path } = database else { return error };
    let code = error.database_error().and_then(mediarr_db::engine_code).and_then(|code| code.parse().ok());
    // SQLITE_CORRUPT and SQLITE_NOTADB with their extended forms: the low byte is the code.
    let what = match code.map(|code: u32| code & 0xff) {
        Some(11) => "is damaged",
        Some(26) => "is not a SQLite database",
        _ => return error,
    };
    let file = path.display();
    Error::conflict(format!(
        "the database file {file} {what} and cannot be read. Move it to another folder, with {file}-wal and \
         {file}-shm if they are there, and give the command again with the name of a backup or the path of a \
         backup file. Backups are in {} unless another folder was set",
        fs.app_data().join(BackupSettings::default().folder).display()
    ))
}

async fn check_there(fs: &Fs, database: &DbConfig) -> Result<()> {
    if !fs.exists(fs.app_data()).await {
        return Err(Error::not_found(format!("the data directory {}", fs.app_data().display())));
    }
    match database {
        DbConfig::Sqlite { path } if !fs.exists(&fs.database_file(path)?).await => {
            Err(Error::not_found(format!("the database {}", database.describe())))
        }
        _ => Ok(()),
    }
}

async fn hold_data_dir(fs: &Fs) -> Result<mediarr_fs::FileLock> {
    let lock = fs.app_data().join(mediarr_fs::INSTANCE_LOCK);
    fs.lock_exclusive(&lock).await.map_err(|error| match error.io_kind() {
        Some(std::io::ErrorKind::WouldBlock) => Error::AlreadyRunning(format!(
            "the data directory {} is in use by a running Mediarr (its lock file {} is held); stop it first",
            fs.app_data().display(),
            lock.display()
        )),
        _ => error.into(),
    })
}

/// Marked data is only ever worked on in safe mode, here as at a start.
async fn check_safe_mode(fs: &Fs, database: &DbConfig) -> Result<()> {
    if fs.safe_mode() || !mediarr_db::safe_mode_marked(database, fs).await? {
        return Ok(());
    }
    Err(Error::SafeModeRequired(format!(
        "the database {} holds data imported from real installs and carries the safe-mode mark; \
         give --safe-mode=true before the command. Nothing was changed",
        database.describe()
    )))
}

async fn restore_in(db: &Db, fs: &Fs, name: Option<&str>) -> Result<Restored> {
    let events = EventBus::default();
    // The tables read before the data is replaced. A start, or this command, that was ended
    // while it made them has left some out.
    let tables = db.tables().await?;
    if !["setting", "command"].iter().all(|needed| tables.iter().any(|table| table == needed)) {
        if name.is_none() {
            return Err(Error::not_found(format!("Mediarr's data in {}", db.config().describe())));
        }
        // An empty database gets its tables as at a first start. One that has them is left as
        // it is.
        db.migrate(migrations()?).await?;
    }
    // The settings say where the backups are.
    let settings = SettingsStore::load(db.clone(), events.clone()).await?;
    settings.register::<BackupSettings>();
    // Nothing runs while the application is stopped: a restore finds no command to wait for.
    let commands = CommandQueue::new(db.clone(), events.clone(), 1);
    let backups = Backups::new(db.clone(), fs.clone(), settings, events, commands, || {
        migrations().unwrap_or_else(|error| {
            // With none known, no backup is fit to be restored.
            tracing::error!(%error, "the list of migrations could not be built");
            MigrationSet::new()
        })
    });
    let all = backups.list().await?;
    let Some(name) = name else {
        return Ok(Restored::Choices(all));
    };
    let backup = match find(&backups, &all, name) {
        Some(backup) => backup,
        None => take_in(&backups, fs, Path::new(name)).await?,
    };
    if db.backend() == Backend::Postgres {
        end_interrupted(db).await?;
    }
    Ok(Restored::Done(backups.restore_as_made(backup.id).await?))
}

/// The backup of that name, or the one the path leads to.
fn find(backups: &Backups, all: &[BackupInfo], name: &str) -> Option<BackupInfo> {
    let named = all.iter().find(|backup| backup.name == name);
    let found = named.or_else(|| {
        let wanted = mediarr_fs::resolve(Path::new(name)).ok()?;
        all.iter().find(|backup| {
            let path = backups.folder().join(backup.kind.as_str()).join(&backup.name);
            mediarr_fs::resolve(&path).is_ok_and(|path| path == wanted)
        })
    });
    found.cloned()
}

/// Copies a backup file from elsewhere into the backup folder, as an upload is.
async fn take_in(backups: &Backups, fs: &Fs, file: &Path) -> Result<BackupInfo> {
    if !fs.metadata(file).await.is_ok_and(|found| found.is_file()) {
        return Err(Error::not_found(format!(
            "the backup {} (neither in the backup folder {} nor as a file)",
            file.display(),
            backups.folder().display()
        )));
    }
    let name = file.file_name().map(OsStr::to_string_lossy).unwrap_or_default();
    backups.import(&name, fs.open(file).await?).await
}

/// Ends the commands that ran when the application went away, as a start does: nothing runs
/// now, and a restore refuses to replace the data while something does.
async fn end_interrupted(db: &Db) -> Result<()> {
    command::Entity::update_many()
        .col_expr(command::Column::Status, Expr::value(Status::Orphaned.as_str()))
        .col_expr(command::Column::EndedAt, Expr::value(Some(mediarr_db::now())))
        .col_expr(
            command::Column::Message,
            Expr::value(Some("The application stopped while this was running".to_string())),
        )
        .filter(command::Column::Status.eq(Status::Started.as_str()))
        .exec(db.conn())
        .await?;
    Ok(())
}

/// The migrations of this program, in the order a start applies them.
fn migrations() -> Result<MigrationSet> {
    let modules: Vec<Arc<dyn MediaModule>> = crate::media_modules();
    let extensions: Vec<Arc<dyn Extension>> = crate::extensions();
    let mut all = MigrationSet::new().extend(mediarr_core::migrations::all())?;
    for module in modules {
        all = all.extend(module.migrations())?;
    }
    for extension in extensions {
        all = all.extend(extension.migrations())?;
    }
    Ok(all)
}
