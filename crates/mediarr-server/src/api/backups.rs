//! Backups: listing, making, downloading, uploading, deleting and restoring them.

use std::pin::Pin;
use std::task::{Context, Poll};

use axum::Json;
use axum::body::{Body as HttpBody, BodyDataStream, Bytes};
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::Stream;
use mediarr_core::Core;
use mediarr_core::backups::{BackupInfo, Manifest, PendingRestore, RestoreOutcome};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

use super::{ApiError, ApiResult, Path, Query};

/// Backups of every kind, newest first.
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<BackupInfo>> {
    Ok(Json(core.backups().list().await?))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupDetail {
    #[serde(flatten)]
    pub info: BackupInfo,
    /// What the archive says about itself.
    pub manifest: Manifest,
}

/// One backup with what its archive says it holds.
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<BackupDetail> {
    let info = core.backups().get(id).await?;
    let manifest = core.backups().manifest(id).await?;
    Ok(Json(BackupDetail { info, manifest }))
}

pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.backups().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// How much of a file is read at a time while it is sent.
const BLOCK: usize = 64 * 1024;

/// The archive itself, as a file to save.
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

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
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

/// Takes a backup archive, sent as the request's body, and keeps it as a manual backup once
/// it has been checked to be one. Nothing is restored by this.
pub async fn upload(
    State(core): State<Core>,
    Query(query): Query<UploadQuery>,
    body: HttpBody,
) -> Result<(StatusCode, Json<BackupInfo>), ApiError> {
    let upload = Upload { body: body.into_data_stream(), block: Bytes::new() };
    Ok((StatusCode::CREATED, Json(core.backups().import(&query.name, upload).await?)))
}

/// Replaces the application's data with the backup's. The application has to be restarted
/// afterwards; with SQLite the data is only replaced at that restart.
pub async fn restore(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RestoreOutcome> {
    Ok(Json(core.backups().restore(id).await?))
}

/// The restore waiting for the next start, or null.
pub async fn pending_restore(State(core): State<Core>) -> ApiResult<Option<PendingRestore>> {
    Ok(Json(core.backups().pending_restore().await?))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cancelled {
    /// Whether a restore was waiting.
    pub cancelled: bool,
}

/// Gives up the restore waiting for the next start.
pub async fn cancel_restore(State(core): State<Core>) -> ApiResult<Cancelled> {
    Ok(Json(Cancelled { cancelled: core.backups().cancel_pending_restore().await? }))
}
