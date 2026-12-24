//! Unpacking an update archive: zip, tar, and tar compressed with gzip, xz or zstd.
//!
//! The kind is told by the first bytes of the file, never by its name. Every file is written
//! through the filesystem gate into the folder given, and nothing in an archive is trusted:
//! names are cleaned of absolute parts and refused when they climb out with `..`, links are
//! skipped, and there are limits on the number of entries and on the size of what comes out.

use std::path::{Path, PathBuf};

use async_compression::tokio::bufread::{GzipDecoder, XzDecoder, ZstdDecoder};
use mediarr_core::backups::zip::{Limits, ZipReader};
use mediarr_fs::Fs;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};

/// Most entries an archive may hold.
const MAX_ENTRIES: u64 = 250_000;
/// Most bytes an archive may unpack to.
const MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Zip,
    Gzip,
    Xz,
    Zstd,
    Tar,
}

/// What was unpacked.
#[derive(Debug, Default)]
pub struct Unpacked {
    pub files: u64,
    pub bytes: u64,
    /// Entries left out: links and special files.
    pub skipped: u64,
}

fn kind_of(head: &[u8]) -> Option<Kind> {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        Some(Kind::Zip)
    } else if head.starts_with(&[0x1f, 0x8b]) {
        Some(Kind::Gzip)
    } else if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
        Some(Kind::Xz)
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Some(Kind::Zstd)
    } else if head.len() >= 263 && &head[257..262] == b"ustar" {
        Some(Kind::Tar)
    } else {
        None
    }
}

/// The path inside `into` that an entry name leads to, or `None` when the name is empty or
/// climbs out of the folder.
fn place(into: &Path, name: &str) -> Option<PathBuf> {
    let mut out = into.to_path_buf();
    let mut any = false;
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            part if part.contains(':') || part.contains('\0') => return None,
            part => {
                out.push(part);
                any = true;
            }
        }
    }
    any.then_some(out)
}

/// Unpacks `archive` into the folder `into`, which must be empty or absent.
pub async fn unpack(fs: &Fs, archive: &Path, into: &Path) -> Result<Unpacked, String> {
    let mut head = vec![0u8; 512];
    let mut file = fs.open(archive).await.map_err(|e| e.to_string())?;
    let mut read = 0;
    while read < head.len() {
        let n = file.read(&mut head[read..]).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        read += n;
    }
    head.truncate(read);
    let kind = kind_of(&head).ok_or_else(|| {
        "the file is not an archive this can read: zip, tar, tar.gz, tar.xz or tar.zst".to_string()
    })?;
    fs.create_dir_all(into).await.map_err(|e| e.to_string())?;
    let file = fs.open(archive).await.map_err(|e| e.to_string())?;
    match kind {
        Kind::Zip => unzip(fs, file, into).await,
        Kind::Tar => untar(fs, Box::new(BufReader::new(file)), into).await,
        Kind::Gzip => {
            let mut decoder = GzipDecoder::new(BufReader::new(file));
            decoder.multiple_members(true);
            untar(fs, Box::new(decoder), into).await
        }
        Kind::Xz => untar(fs, Box::new(XzDecoder::new(BufReader::new(file))), into).await,
        Kind::Zstd => untar(fs, Box::new(ZstdDecoder::new(BufReader::new(file))), into).await,
    }
}

async fn unzip(fs: &Fs, file: mediarr_fs::ReadFile, into: &Path) -> Result<Unpacked, String> {
    let limits =
        Limits { max_entries: MAX_ENTRIES, max_directory_bytes: 128 * 1024 * 1024, max_name_bytes: 4096 };
    let mut zip = ZipReader::open(BufReader::new(file), limits).await.map_err(|e| e.to_string())?;
    let entries: Vec<(String, u64)> = zip.entries().iter().map(|e| (e.name.clone(), e.size)).collect();
    let mut done = Unpacked::default();
    let mut buffer = vec![0u8; 256 * 1024];
    for (index, (name, size)) in entries.into_iter().enumerate() {
        let Some(dest) = place(into, &name) else {
            if name.trim_matches(['/', '.']).is_empty() {
                continue;
            }
            return Err(format!("the archive holds {name:?}, which would be written outside its folder"));
        };
        if name.ends_with('/') || name.ends_with('\\') {
            fs.create_dir_all(&dest).await.map_err(|e| e.to_string())?;
            continue;
        }
        done.bytes += size;
        if done.bytes > MAX_BYTES {
            return Err("the archive unpacks to more than 16 GiB".into());
        }
        if let Some(parent) = dest.parent() {
            fs.create_dir_all(parent).await.map_err(|e| e.to_string())?;
        }
        let mut out = fs.create(&dest).await.map_err(|e| e.to_string())?;
        let mut entry = zip.read(index).await.map_err(|e| e.to_string())?;
        loop {
            let n = entry.read(&mut buffer).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n]).await.map_err(|e| e.to_string())?;
        }
        out.flush().await.map_err(|e| e.to_string())?;
        done.files += 1;
    }
    Ok(done)
}

fn octal(field: &[u8]) -> Result<u64, String> {
    // Large numbers are written in base 256, marked by the top bit of the first byte.
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        let mut value: u64 = u64::from(field[0] & 0x7f);
        for byte in &field[1..] {
            value = value.checked_mul(256).ok_or("a size in the archive is too large")? + u64::from(*byte);
        }
        return Ok(value);
    }
    let text: String = field.iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| format!("{text:?} is not a number in the archive"))
}

fn text(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// The `path` of a pax extended header, if it has one.
fn pax_path(data: &[u8]) -> Option<String> {
    let mut rest = data;
    let mut path = None;
    while !rest.is_empty() {
        let space = rest.iter().position(|b| *b == b' ')?;
        let length: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        // The record is `rest[space + 1..length]`, so the stated length must reach past the
        // space and must not run off the end. A record whose length is not greater than its
        // own digit count (for example `1 \n`, where the length 1 is less than the space at
        // index 1) would otherwise make the slice start after it ends and panic.
        if length <= space || length > rest.len() {
            return path;
        }
        let record = &rest[space + 1..length];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(value) = record.strip_prefix(b"path=") {
            path = Some(String::from_utf8_lossy(value).into_owned());
        }
        rest = &rest[length..];
    }
    path
}

async fn read_exact_or_end(
    reader: &mut (dyn AsyncRead + Unpin + Send),
    block: &mut [u8],
) -> Result<bool, String> {
    let mut read = 0;
    while read < block.len() {
        let n = reader.read(&mut block[read..]).await.map_err(|e| e.to_string())?;
        if n == 0 {
            if read == 0 {
                return Ok(false);
            }
            return Err("the archive ends in the middle of an entry".into());
        }
        read += n;
    }
    Ok(true)
}

async fn skip(reader: &mut (dyn AsyncRead + Unpin + Send), mut bytes: u64) -> Result<(), String> {
    let mut buffer = vec![0u8; 64 * 1024];
    while bytes > 0 {
        let take = bytes.min(buffer.len() as u64) as usize;
        if !read_exact_or_end(reader, &mut buffer[..take]).await? {
            return Err("the archive ends in the middle of an entry".into());
        }
        bytes -= take as u64;
    }
    Ok(())
}

fn padded(size: u64) -> u64 {
    size.div_ceil(512) * 512
}

async fn untar(
    fs: &Fs,
    mut reader: Box<dyn AsyncRead + Unpin + Send>,
    into: &Path,
) -> Result<Unpacked, String> {
    let reader: &mut (dyn AsyncRead + Unpin + Send) = &mut *reader;
    let mut done = Unpacked::default();
    let mut header = [0u8; 512];
    let mut long_name: Option<String> = None;
    let mut entries = 0u64;
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if !read_exact_or_end(reader, &mut header).await? || header.iter().all(|b| *b == 0) {
            break;
        }
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err("the archive holds too many entries".into());
        }
        let size = octal(&header[124..136])?;
        let mode = octal(&header[100..108]).unwrap_or(0o644);
        let kind = header[156];
        match kind {
            // A long name (GNU) or extended header (pax) for the entry after it.
            b'L' | b'x' => {
                if size > 64 * 1024 {
                    return Err("a name in the archive is too long".into());
                }
                let mut data = vec![0u8; padded(size) as usize];
                if !read_exact_or_end(reader, &mut data).await? {
                    return Err("the archive ends in the middle of an entry".into());
                }
                data.truncate(size as usize);
                long_name = if kind == b'L' { Some(text(&data)) } else { pax_path(&data).or(long_name) };
                continue;
            }
            b'g' => {
                skip(reader, padded(size)).await?;
                continue;
            }
            _ => {}
        }
        let name = match long_name.take() {
            Some(name) => name,
            None => {
                let base = text(&header[0..100]);
                let prefix =
                    if &header[257..262] == b"ustar" { text(&header[345..500]) } else { String::new() };
                if prefix.is_empty() { base } else { format!("{prefix}/{base}") }
            }
        };
        let Some(dest) = place(into, &name) else {
            if name.trim_matches(['/', '.']).is_empty() {
                skip(reader, padded(size)).await?;
                continue;
            }
            return Err(format!("the archive holds {name:?}, which would be written outside its folder"));
        };
        match kind {
            b'0' | 0 | b'7' => {
                done.bytes += size;
                if done.bytes > MAX_BYTES {
                    return Err("the archive unpacks to more than 16 GiB".into());
                }
                if let Some(parent) = dest.parent() {
                    fs.create_dir_all(parent).await.map_err(|e| e.to_string())?;
                }
                let mut out = fs.create(&dest).await.map_err(|e| e.to_string())?;
                let mut left = size;
                while left > 0 {
                    let take = left.min(buffer.len() as u64) as usize;
                    if !read_exact_or_end(reader, &mut buffer[..take]).await? {
                        return Err("the archive ends in the middle of an entry".into());
                    }
                    out.write_all(&buffer[..take]).await.map_err(|e| e.to_string())?;
                    left -= take as u64;
                }
                out.flush().await.map_err(|e| e.to_string())?;
                drop(out);
                skip(reader, padded(size) - size).await?;
                #[cfg(unix)]
                if mode & 0o111 != 0 {
                    use std::os::unix::fs::PermissionsExt;
                    fs.set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                        .await
                        .map_err(|e| e.to_string())?;
                }
                #[cfg(not(unix))]
                let _ = mode;
                done.files += 1;
            }
            b'5' => {
                fs.create_dir_all(&dest).await.map_err(|e| e.to_string())?;
                skip(reader, padded(size)).await?;
            }
            _ => {
                // Links, devices and the like are left out.
                done.skipped += 1;
                skip(reader, padded(size)).await?;
            }
        }
    }
    Ok(done)
}
