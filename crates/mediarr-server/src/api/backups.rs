//! Backups: listing, making, downloading, uploading, deleting and restoring them.

use std::pin::Pin;
use std::task::{Context, Poll};

use axum::Json;
use axum::body::{Body as HttpBody, BodyDataStream, Bytes};
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures_util::Stream;
use mediarr_core::Core;
use mediarr_core::backups::{BackupInfo, BackupKind, Manifest, PendingRestore, RestoreOutcome};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

use super::{ApiError, ApiResult, Path, Query, answers};

/// Backups of every kind, newest first.
#[utoipa::path(
    get,
    path = "/backup",
    operation_id = "listBackups",
    tag = "Backups",
    responses((status = 200, description = "The backups", body = [BackupInfo]), answers::Internal)
)]
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<BackupInfo>> {
    Ok(Json(core.backups().list().await?))
}

/// A backup, and what its archive says it holds.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupDetail {
    pub id: i64,
    /// File name of the archive.
    pub name: String,
    pub kind: BackupKind,
    /// Size of the archive in bytes.
    pub size: u64,
    /// When the backup was made.
    pub time: DateTime<Utc>,
    /// What the archive says about itself.
    pub manifest: Manifest,
}

/// One backup with what its archive says it holds.
///
/// The archive is opened to answer this: one that is damaged is reported as such.
#[utoipa::path(
    get,
    path = "/backup/{id}",
    operation_id = "getBackup",
    tag = "Backups",
    params(("id", description = "Id of the backup")),
    responses(
        (status = 200, description = "The backup", body = BackupDetail),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<BackupDetail> {
    let BackupInfo { id, name, kind, size, time } = core.backups().get(id).await?;
    let manifest = core.backups().manifest(id).await?;
    Ok(Json(BackupDetail { id, name, kind, size, time, manifest }))
}

/// Deletes a backup's archive from the backup folder.
#[utoipa::path(
    delete,
    path = "/backup/{id}",
    operation_id = "deleteBackup",
    tag = "Backups",
    params(("id", description = "Id of the backup")),
    responses(
        (status = 204, description = "The backup was deleted"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.backups().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A backup archive: the bytes of a zip file, as they are.
#[derive(Debug, utoipa::ToSchema)]
#[schema(value_type = String, format = Binary)]
pub struct Archive(pub Vec<u8>);

/// How much of a file is read at a time while it is sent.
const BLOCK: usize = 64 * 1024;

/// The archive itself, as a file to save.
#[utoipa::path(
    get,
    path = "/backup/{id}/download",
    operation_id = "downloadBackup",
    tag = "Backups",
    params(("id", description = "Id of the backup")),
    responses(
        (status = 200, description = "The archive, a zip file", body = Archive, content_type = "application/zip"),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn download(State(core): State<Core>, Path(id): Path<i64>) -> Result<Response, ApiError> {
    let (info, file) = core.backups().open(id).await?;
    // Read as it is sent: an archive can be far larger than memory.
    let blocks = futures_util::stream::unfold(Some(file), |file| async move {
        let mut file = file?;
        let mut block = vec![0u8; BLOCK];
        match file.read(&mut block).await {
            Ok(0) => None,
            Ok(read) => {
                block.truncate(read);
                Some((Ok(Bytes::from(block)), Some(file)))
            }
            // The answer has begun; all that is left is to end it short, which the length
            // announced below lets the receiver notice.
            Err(error) => Some((Err(error), None)),
        }
    });
    // Backup names are made of letters, digits, dots and underscores, or were checked to be
    // plain when uploaded, so the name can be quoted as it is.
    let disposition = format!("attachment; filename=\"{}\"", info.name);
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_string()),
            (header::CONTENT_LENGTH, info.size.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        HttpBody::from_stream(blocks),
    )
        .into_response())
}

#[derive(Debug, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct UploadQuery {
    /// The file's name on the sender's side. Kept when it is a plain `.zip` name.
    pub name: String,
}

/// The body of a request, read as a file would be.
struct Upload {
    body: BodyDataStream,
    block: Bytes,
}

impl AsyncRead for Upload {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        while self.block.is_empty() {
            match Pin::new(&mut self.body).poll_next(cx) {
                Poll::Pending => return Poll::Pending,
                // The end of the body: reading nothing says so.
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Ok(block))) => self.block = block,
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(std::io::Error::other(error))),
            }
        }
        let take = self.block.len().min(out.remaining());
        out.put_slice(&self.block.split_to(take));
        Poll::Ready(Ok(()))
    }
}

/// Takes a backup archive and keeps it as a manual backup.
///
/// The archive is the request's body, as it is: not JSON and not a form. It is kept once it
/// has been checked to be a backup; nothing is restored by this.
#[utoipa::path(
    post,
    path = "/backup",
    operation_id = "uploadBackup",
    tag = "Backups",
    params(UploadQuery),
    request_body(content = Archive, content_type = "application/zip", description = "The archive"),
    responses(
        (status = 201, description = "The backup that was kept", body = BackupInfo),
        answers::Invalid,
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn upload(
    State(core): State<Core>,
    Query(query): Query<UploadQuery>,
    body: HttpBody,
) -> Result<(StatusCode, Json<BackupInfo>), ApiError> {
    let upload = Upload { body: body.into_data_stream(), block: Bytes::new() };
    Ok((StatusCode::CREATED, Json(core.backups().import(&query.name, upload).await?)))
}

/// Replaces the application's data with the backup's.
///
/// The application has to be restarted afterwards. With SQLite the data is only replaced at
/// that restart, and until then the restore can be given up; with PostgreSQL it has been
/// replaced when this answers.
#[utoipa::path(
    post,
    path = "/backup/{id}/restore",
    operation_id = "restoreBackup",
    tag = "Backups",
    params(("id", description = "Id of the backup")),
    responses(
        (status = 200, description = "What was done, and what is left to do", body = RestoreOutcome),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn restore(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RestoreOutcome> {
    Ok(Json(core.backups().restore(id).await?))
}

/// The restore waiting for the next start, or null when none is.
#[utoipa::path(
    get,
    path = "/backup/restore",
    operation_id = "getPendingRestore",
    tag = "Backups",
    responses(
        (status = 200, description = "The waiting restore, or null", body = Option<PendingRestore>),
        answers::Internal
    )
)]
pub async fn pending_restore(State(core): State<Core>) -> ApiResult<Option<PendingRestore>> {
    Ok(Json(core.backups().pending_restore().await?))
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Cancelled {
    /// Whether a restore was waiting.
    pub cancelled: bool,
}

/// Gives up the restore waiting for the next start.
#[utoipa::path(
    delete,
    path = "/backup/restore",
    operation_id = "cancelPendingRestore",
    tag = "Backups",
    responses(
        (status = 200, description = "Whether there was one to give up", body = Cancelled),
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn cancel_restore(State(core): State<Core>) -> ApiResult<Cancelled> {
    Ok(Json(Cancelled { cancelled: core.backups().cancel_pending_restore().await? }))
}
