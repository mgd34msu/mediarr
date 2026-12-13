//! File handles handed out by the gate.
//!
//! Callers never hold a raw `tokio::fs::File`: a raw handle can be reopened, truncated or have
//! its permissions changed without passing the gate again. [`ReadFile`] can only be read;
//! [`WriteFile`] can only change the one file it was opened for after the gate allowed it.

use std::io::SeekFrom;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncSeek, AsyncWrite, ReadBuf};

/// A file opened for reading.
#[derive(Debug)]
pub struct ReadFile(tokio::fs::File);

impl ReadFile {
    pub(crate) fn new(file: tokio::fs::File) -> Self {
        Self(file)
    }

    pub async fn metadata(&self) -> std::io::Result<std::fs::Metadata> {
        self.0.metadata().await
    }
}

impl AsyncRead for ReadFile {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncSeek for ReadFile {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
        Pin::new(&mut self.0).start_seek(position)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<u64>> {
        Pin::new(&mut self.0).poll_complete(cx)
    }
}

/// A file opened for writing after the gate allowed the write.
#[derive(Debug)]
pub struct WriteFile(tokio::fs::File);

impl WriteFile {
    pub(crate) fn new(file: tokio::fs::File) -> Self {
        Self(file)
    }

    pub async fn metadata(&self) -> std::io::Result<std::fs::Metadata> {
        self.0.metadata().await
    }

    /// Flushes file contents and metadata to the disk.
    pub async fn sync_all(&self) -> std::io::Result<()> {
        self.0.sync_all().await
    }

    /// Truncates or extends this file.
    pub async fn set_len(&self, size: u64) -> std::io::Result<()> {
        self.0.set_len(size).await
    }
}

impl AsyncWrite for WriteFile {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl AsyncSeek for WriteFile {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
        Pin::new(&mut self.0).start_seek(position)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<u64>> {
        Pin::new(&mut self.0).poll_complete(cx)
    }
}
