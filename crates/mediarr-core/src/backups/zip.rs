//! The zip container backups are stored in: a writer and a reader for the part of the format
//! they use.
//!
//! Both work on the file handles the filesystem gate hands out and never see a path. Data is
//! compressed and decompressed in pieces, so an entry of many gigabytes needs no more memory
//! than a small one.
//!
//! The writer always produces the large-file ("zip64") form of every record, whatever the size
//! of the data: an archive of a few kilobytes and one of a hundred gigabytes are laid out the
//! same way, so there is no code that only runs for big databases. Entries are compressed with
//! deflate and their sizes follow the data, because they are not known when an entry starts.
//!
//! The reader accepts what the writer produces and what ordinary zip tools produce (stored or
//! deflated entries, with or without the large-file records) and is strict about everything
//! else, because archives can be uploaded: the directory at the end of the file is the only
//! source of truth, it must sit exactly where the closing records say, entries must not
//! overlap or repeat a name, each entry's own header must agree with the directory, and an
//! entry that decompresses to more than it declared, or to something with another checksum,
//! is an error. Entry names are handed to the caller as text and never used as paths.

use std::io::SeekFrom;

use chrono::{DateTime, Datelike, Timelike, Utc};
use flate2::{Compress, Compression, Crc, Decompress, FlushCompress, FlushDecompress, Status};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

const LOCAL_HEADER: u32 = 0x0403_4b50;
const DATA_DESCRIPTOR: u32 = 0x0807_4b50;
const DIRECTORY_HEADER: u32 = 0x0201_4b50;
const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const END_OF_DIRECTORY_64: u32 = 0x0606_4b50;
const LOCATOR_64: u32 = 0x0706_4b50;

const LOCAL_HEADER_LEN: u64 = 30;
const DIRECTORY_HEADER_LEN: usize = 46;
const END_OF_DIRECTORY_LEN: u64 = 22;
const END_OF_DIRECTORY_64_LEN: u64 = 56;
const LOCATOR_64_LEN: u64 = 20;

/// The version of the format that introduced the large-file records.
const VERSION_ZIP64: u16 = 45;
/// Written by: Unix (3) in the high byte, format version in the low byte.
const MADE_BY: u16 = (3 << 8) | VERSION_ZIP64;
/// Sizes follow the data (bit 3); names are UTF-8 (bit 11).
const FLAGS: u16 = (1 << 3) | (1 << 11);
const FLAG_ENCRYPTED: u16 = 1 | (1 << 6) | (1 << 13);
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATED: u16 = 8;
const EXTRA_ZIP64: u16 = 0x0001;

/// Size of the pieces data is compressed, decompressed and read in.
const BLOCK: usize = 64 * 1024;

/// Why an archive could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum ZipError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The file is not an archive this reader accepts; the text says what is wrong with it.
    #[error("{0}")]
    Invalid(String),
}

fn invalid(message: impl Into<String>) -> ZipError {
    ZipError::Invalid(message.into())
}

/// What a reader is willing to take in before looking at any entry's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Most entries an archive may list.
    pub max_entries: u64,
    /// Largest directory (the list of entries at the end of the file) that is read into memory.
    pub max_directory_bytes: u64,
    /// Longest entry name.
    pub max_name_bytes: usize,
}

#[derive(Debug)]
struct Open {
    name: String,
    header_offset: u64,
    deflate: Compress,
    crc: Crc,
    size: u64,
    data_offset: u64,
}

#[derive(Debug)]
struct Written {
    name: String,
    header_offset: u64,
    crc: u32,
    compressed_size: u64,
    size: u64,
}

/// Writes an archive to `W` from start to end, without seeking back.
#[derive(Debug)]
pub struct ZipWriter<W> {
    out: W,
    offset: u64,
    dos_time: u16,
    dos_date: u16,
    entries: Vec<Written>,
    open: Option<Open>,
    block: Vec<u8>,
}

impl<W: AsyncWrite + Unpin> ZipWriter<W> {
    /// `modified` is the time recorded for every entry.
    pub fn new(out: W, modified: DateTime<Utc>) -> Self {
        // The format counts years from 1980 in seven bits and seconds in twos.
        let year = modified.year().clamp(1980, 2107) as u16;
        let dos_date = ((year - 1980) << 9) | ((modified.month() as u16) << 5) | modified.day() as u16;
        let dos_time = ((modified.hour() as u16) << 11)
            | ((modified.minute() as u16) << 5)
            | (modified.second().min(59) as u16 / 2);
        Self { out, offset: 0, dos_time, dos_date, entries: Vec::new(), open: None, block: vec![0; BLOCK] }
    }

    async fn put(&mut self, bytes: &[u8]) -> Result<(), ZipError> {
        self.out.write_all(bytes).await?;
        self.offset += bytes.len() as u64;
        Ok(())
    }

    /// Starts a new entry. The entry before it must have been ended.
    pub async fn start(&mut self, name: &str) -> Result<(), ZipError> {
        if self.open.is_some() {
            return Err(invalid("an entry is still being written"));
        }
        if name.is_empty() || name.len() > usize::from(u16::MAX) {
            return Err(invalid("an entry name must be 1 to 65535 bytes"));
        }
        let header_offset = self.offset;
        let mut header = Vec::with_capacity(LOCAL_HEADER_LEN as usize + name.len() + 20);
        header.extend_from_slice(&LOCAL_HEADER.to_le_bytes());
        header.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
        header.extend_from_slice(&FLAGS.to_le_bytes());
        header.extend_from_slice(&METHOD_DEFLATED.to_le_bytes());
        header.extend_from_slice(&self.dos_time.to_le_bytes());
        header.extend_from_slice(&self.dos_date.to_le_bytes());
        // Checksum and sizes are not known yet: they follow the data. The two size fields say
        // "see the large-file field", which is present so that the sizes after the data are
        // read as eight bytes each.
        header.extend_from_slice(&0u32.to_le_bytes());
        header.extend_from_slice(&u32::MAX.to_le_bytes());
        header.extend_from_slice(&u32::MAX.to_le_bytes());
        header.extend_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(&20u16.to_le_bytes());
        header.extend_from_slice(name.as_bytes());
        header.extend_from_slice(&EXTRA_ZIP64.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(&0u64.to_le_bytes());
        header.extend_from_slice(&0u64.to_le_bytes());
        self.put(&header).await?;
        self.open = Some(Open {
            name: name.to_string(),
            header_offset,
            deflate: Compress::new(Compression::default(), false),
            crc: Crc::new(),
            size: 0,
            data_offset: self.offset,
        });
        Ok(())
    }

    /// Runs the compressor over `input` (or, with `finish`, until it has given out everything
    /// it holds) and writes what it produces.
    async fn deflate(&mut self, mut input: &[u8], finish: bool) -> Result<(), ZipError> {
        loop {
            let Some(open) = self.open.as_mut() else {
                return Err(invalid("no entry is being written"));
            };
            let (before_in, before_out) = (open.deflate.total_in(), open.deflate.total_out());
            let flush = if finish { FlushCompress::Finish } else { FlushCompress::None };
            let status = open
                .deflate
                .compress(input, &mut self.block, flush)
                .map_err(|e| ZipError::Io(std::io::Error::other(e)))?;
            let consumed = (open.deflate.total_in() - before_in) as usize;
            let produced = (open.deflate.total_out() - before_out) as usize;
            input = &input[consumed..];
            if produced > 0 {
                self.out.write_all(&self.block[..produced]).await?;
                self.offset += produced as u64;
            }
            let done = if finish { status == Status::StreamEnd } else { input.is_empty() };
            if done {
                return Ok(());
            }
            if consumed == 0 && produced == 0 {
                return Err(ZipError::Io(std::io::Error::other("the compressor made no progress")));
            }
        }
    }

    /// Adds data to the entry being written.
    pub async fn write(&mut self, data: &[u8]) -> Result<(), ZipError> {
        let Some(open) = self.open.as_mut() else {
            return Err(invalid("no entry is being written"));
        };
        open.crc.update(data);
        open.size += data.len() as u64;
        // In blocks, so that one call never compresses more than a block before the task
        // can be interrupted.
        for piece in data.chunks(BLOCK) {
            self.deflate(piece, false).await?;
        }
        Ok(())
    }

    /// Completes the entry being written.
    pub async fn end(&mut self) -> Result<(), ZipError> {
        self.deflate(&[], true).await?;
        let Some(open) = self.open.take() else {
            return Err(invalid("no entry is being written"));
        };
        let written = Written {
            name: open.name,
            header_offset: open.header_offset,
            crc: open.crc.sum(),
            compressed_size: self.offset - open.data_offset,
            size: open.size,
        };
        let mut descriptor = Vec::with_capacity(24);
        descriptor.extend_from_slice(&DATA_DESCRIPTOR.to_le_bytes());
        descriptor.extend_from_slice(&written.crc.to_le_bytes());
        descriptor.extend_from_slice(&written.compressed_size.to_le_bytes());
        descriptor.extend_from_slice(&written.size.to_le_bytes());
        self.put(&descriptor).await?;
        self.entries.push(written);
        Ok(())
    }

    /// Writes the directory and the closing records, flushes, and gives the output back.
    pub async fn finish(mut self) -> Result<W, ZipError> {
        if self.open.is_some() {
            return Err(invalid("an entry is still being written"));
        }
        let directory_offset = self.offset;
        let mut directory = Vec::new();
        for entry in &self.entries {
            directory.extend_from_slice(&DIRECTORY_HEADER.to_le_bytes());
            directory.extend_from_slice(&MADE_BY.to_le_bytes());
            directory.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
            directory.extend_from_slice(&FLAGS.to_le_bytes());
            directory.extend_from_slice(&METHOD_DEFLATED.to_le_bytes());
            directory.extend_from_slice(&self.dos_time.to_le_bytes());
            directory.extend_from_slice(&self.dos_date.to_le_bytes());
            directory.extend_from_slice(&entry.crc.to_le_bytes());
            directory.extend_from_slice(&u32::MAX.to_le_bytes());
            directory.extend_from_slice(&u32::MAX.to_le_bytes());
            directory.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            directory.extend_from_slice(&28u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes()); // comment length
            directory.extend_from_slice(&0u16.to_le_bytes()); // disk
            directory.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
            // A regular file readable and writable by its owner, readable by the rest.
            directory.extend_from_slice(&((0o100_644u32) << 16).to_le_bytes());
            directory.extend_from_slice(&u32::MAX.to_le_bytes());
            directory.extend_from_slice(entry.name.as_bytes());
            directory.extend_from_slice(&EXTRA_ZIP64.to_le_bytes());
            directory.extend_from_slice(&24u16.to_le_bytes());
            directory.extend_from_slice(&entry.size.to_le_bytes());
            directory.extend_from_slice(&entry.compressed_size.to_le_bytes());
            directory.extend_from_slice(&entry.header_offset.to_le_bytes());
        }
        let count = self.entries.len() as u64;
        let end_64_offset = directory_offset + directory.len() as u64;
        let mut tail = Vec::with_capacity(98);
        tail.extend_from_slice(&END_OF_DIRECTORY_64.to_le_bytes());
        tail.extend_from_slice(&(END_OF_DIRECTORY_64_LEN - 12).to_le_bytes());
        tail.extend_from_slice(&MADE_BY.to_le_bytes());
        tail.extend_from_slice(&VERSION_ZIP64.to_le_bytes());
        tail.extend_from_slice(&0u32.to_le_bytes());
        tail.extend_from_slice(&0u32.to_le_bytes());
        tail.extend_from_slice(&count.to_le_bytes());
        tail.extend_from_slice(&count.to_le_bytes());
        tail.extend_from_slice(&(directory.len() as u64).to_le_bytes());
        tail.extend_from_slice(&directory_offset.to_le_bytes());
        tail.extend_from_slice(&LOCATOR_64.to_le_bytes());
        tail.extend_from_slice(&0u32.to_le_bytes());
        tail.extend_from_slice(&end_64_offset.to_le_bytes());
        tail.extend_from_slice(&1u32.to_le_bytes());
        // The short closing record only points at the large one.
        tail.extend_from_slice(&END_OF_DIRECTORY.to_le_bytes());
        tail.extend_from_slice(&0u16.to_le_bytes());
        tail.extend_from_slice(&0u16.to_le_bytes());
        tail.extend_from_slice(&u16::MAX.to_le_bytes());
        tail.extend_from_slice(&u16::MAX.to_le_bytes());
        tail.extend_from_slice(&u32::MAX.to_le_bytes());
        tail.extend_from_slice(&u32::MAX.to_le_bytes());
        tail.extend_from_slice(&0u16.to_le_bytes());
        self.put(&directory).await?;
        self.put(&tail).await?;
        self.out.flush().await?;
        Ok(self.out)
    }
}

/// One entry as the archive's directory lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name as written in the archive. It is a label, never a path to use.
    pub name: String,
    /// Bytes of data once decompressed, as declared; reading enforces it.
    pub size: u64,
    pub compressed_size: u64,
    crc: u32,
    method: u16,
    header_offset: u64,
}

/// A little-endian reader over bytes already in memory.
struct Fields<'a> {
    bytes: &'a [u8],
}

impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ZipError> {
        if self.bytes.len() < n {
            return Err(invalid("a record is cut short"));
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    fn u16(&mut self) -> Result<u16, ZipError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, ZipError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, ZipError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
}

/// Reads an archive from a seekable input.
#[derive(Debug)]
pub struct ZipReader<R> {
    input: R,
    entries: Vec<Entry>,
    directory_offset: u64,
}

async fn read_at<R: AsyncRead + AsyncSeek + Unpin>(
    input: &mut R,
    offset: u64,
    len: usize,
) -> Result<Vec<u8>, ZipError> {
    input.seek(SeekFrom::Start(offset)).await?;
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => invalid("the archive is cut short"),
        _ => ZipError::Io(e),
    })?;
    Ok(bytes)
}

impl<R: AsyncRead + AsyncSeek + Unpin> ZipReader<R> {
    /// Reads and checks the archive's directory. No entry data is read yet.
    pub async fn open(mut input: R, limits: Limits) -> Result<Self, ZipError> {
        let len = input.seek(SeekFrom::End(0)).await?;
        if len < END_OF_DIRECTORY_LEN {
            return Err(invalid("the file is too short to be a zip archive"));
        }
        // The closing record is the last thing in the file, followed only by its own comment.
        let tail_len = len.min(END_OF_DIRECTORY_LEN + u64::from(u16::MAX));
        let tail_start = len - tail_len;
        let tail = read_at(&mut input, tail_start, tail_len as usize).await?;
        let signature = END_OF_DIRECTORY.to_le_bytes();
        let mut found = None;
        for at in (0..=tail.len() - END_OF_DIRECTORY_LEN as usize).rev() {
            if tail[at..at + 4] != signature {
                continue;
            }
            let comment = u64::from(u16::from_le_bytes([tail[at + 20], tail[at + 21]]));
            if at as u64 + END_OF_DIRECTORY_LEN + comment == tail_len {
                found = Some(at);
                break;
            }
        }
        let Some(at) = found else {
            return Err(invalid("the file does not end like a zip archive (it may be cut short)"));
        };
        let end_offset = tail_start + at as u64;
        let mut end = Fields { bytes: &tail[at + 4..at + END_OF_DIRECTORY_LEN as usize] };
        let (disk, directory_disk) = (end.u16()?, end.u16()?);
        let (count_here, count) = (end.u16()?, end.u16()?);
        let (size, offset) = (end.u32()?, end.u32()?);

        let mut directory_end = end_offset;
        let mut large = None;
        if end_offset >= LOCATOR_64_LEN {
            let locator = read_at(&mut input, end_offset - LOCATOR_64_LEN, LOCATOR_64_LEN as usize).await?;
            let mut locator = Fields { bytes: &locator };
            if locator.u32()? == LOCATOR_64 {
                let (record_disk, record_offset, disks) = (locator.u32()?, locator.u64()?, locator.u32()?);
                if record_disk != 0 || disks > 1 {
                    return Err(invalid("archives split over several files are not supported"));
                }
                let record_end = end_offset - LOCATOR_64_LEN;
                if record_offset.checked_add(END_OF_DIRECTORY_64_LEN) != Some(record_end) {
                    return Err(invalid("the archive's closing records are not where they should be"));
                }
                let record = read_at(&mut input, record_offset, END_OF_DIRECTORY_64_LEN as usize).await?;
                let mut record = Fields { bytes: &record };
                if record.u32()? != END_OF_DIRECTORY_64 || record.u64()? != END_OF_DIRECTORY_64_LEN - 12 {
                    return Err(invalid("the archive's closing records are damaged"));
                }
                record.take(4)?; // versions
                if record.u32()? != 0 || record.u32()? != 0 {
                    return Err(invalid("archives split over several files are not supported"));
                }
                let (count_here, count) = (record.u64()?, record.u64()?);
                if count_here != count {
                    return Err(invalid("archives split over several files are not supported"));
                }
                large = Some((count, record.u64()?, record.u64()?));
                directory_end = record_offset;
            }
        }
        if disk != 0 || directory_disk != 0 || count_here != count {
            return Err(invalid("archives split over several files are not supported"));
        }
        let (count, size, offset) = match large {
            Some((large_count, large_size, large_offset)) => {
                // Where the short record gives a real value it must be the same one: two
                // answers to one question is how an archive shows two faces.
                let agree = (count == u16::MAX || u64::from(count) == large_count)
                    && (size == u32::MAX || u64::from(size) == large_size)
                    && (offset == u32::MAX || u64::from(offset) == large_offset);
                if !agree {
                    return Err(invalid("the archive's closing records contradict each other"));
                }
                (large_count, large_size, large_offset)
            }
            None => {
                if size == u32::MAX || offset == u32::MAX {
                    return Err(invalid("the archive's closing records are incomplete"));
                }
                (u64::from(count), u64::from(size), u64::from(offset))
            }
        };
        if count > limits.max_entries {
            return Err(invalid(format!(
                "the archive lists {count} entries; at most {} are accepted",
                limits.max_entries
            )));
        }
        if size > limits.max_directory_bytes {
            return Err(invalid(format!(
                "the archive's list of entries takes {size} bytes; at most {} are accepted",
                limits.max_directory_bytes
            )));
        }
        if offset.checked_add(size) != Some(directory_end) {
            return Err(invalid("the archive's list of entries is not where the closing records say"));
        }

        let directory = read_at(&mut input, offset, size as usize).await?;
        let mut fields = Fields { bytes: &directory };
        let mut entries: Vec<Entry> = Vec::with_capacity(count as usize);
        // (start of the entry in the file, bytes it takes at the least)
        let mut extents: Vec<(u64, u64)> = Vec::with_capacity(count as usize);
        for _ in 0..count {
            if fields.bytes.len() < DIRECTORY_HEADER_LEN || fields.u32()? != DIRECTORY_HEADER {
                return Err(invalid("the archive's list of entries is damaged"));
            }
            fields.take(4)?; // versions
            let flags = fields.u16()?;
            let method = fields.u16()?;
            fields.take(4)?; // time and date
            let crc = fields.u32()?;
            let (compressed_32, size_32) = (fields.u32()?, fields.u32()?);
            let (name_len, extra_len, comment_len) = (fields.u16()?, fields.u16()?, fields.u16()?);
            let entry_disk = fields.u16()?;
            fields.take(6)?; // attributes
            let offset_32 = fields.u32()?;
            let name = fields.take(usize::from(name_len))?;
            let mut extra = Fields { bytes: fields.take(usize::from(extra_len))? };
            fields.take(usize::from(comment_len))?;

            if name.is_empty() || name.len() > limits.max_name_bytes {
                return Err(invalid(format!(
                    "an entry name is {} bytes long; 1 to {} are accepted",
                    name.len(),
                    limits.max_name_bytes
                )));
            }
            let Ok(name) = std::str::from_utf8(name) else {
                return Err(invalid("an entry name is not valid UTF-8"));
            };
            if flags & FLAG_ENCRYPTED != 0 {
                return Err(invalid(format!("the entry {name:?} is encrypted")));
            }
            if method != METHOD_STORED && method != METHOD_DEFLATED {
                return Err(invalid(format!(
                    "the entry {name:?} uses compression method {method}, which is not supported"
                )));
            }
            let (mut entry_size, mut compressed_size, mut header_offset) =
                (u64::from(size_32), u64::from(compressed_32), u64::from(offset_32));
            let mut seen_large = false;
            while !extra.bytes.is_empty() {
                let (id, field_len) = (extra.u16()?, extra.u16()?);
                let mut field = Fields { bytes: extra.take(usize::from(field_len))? };
                if id != EXTRA_ZIP64 {
                    continue;
                }
                if seen_large {
                    return Err(invalid(format!("the entry {name:?} gives its sizes twice")));
                }
                seen_large = true;
                // The field holds, in this order, only the values the short fields defer to it.
                if size_32 == u32::MAX {
                    entry_size = field.u64()?;
                }
                if compressed_32 == u32::MAX {
                    compressed_size = field.u64()?;
                }
                if offset_32 == u32::MAX {
                    header_offset = field.u64()?;
                }
            }
            let deferred = size_32 == u32::MAX || compressed_32 == u32::MAX || offset_32 == u32::MAX;
            if deferred && !seen_large {
                return Err(invalid(format!("the entry {name:?} does not give its sizes")));
            }
            if entry_disk != 0 {
                return Err(invalid("archives split over several files are not supported"));
            }
            if method == METHOD_STORED && compressed_size != entry_size {
                return Err(invalid(format!("the entry {name:?} is stored but gives two different sizes")));
            }
            let least = LOCAL_HEADER_LEN
                .checked_add(u64::from(name_len))
                .and_then(|n| n.checked_add(compressed_size))
                .ok_or_else(|| invalid(format!("the entry {name:?} gives an impossible size")))?;
            if header_offset.checked_add(least).is_none_or(|end| end > offset) {
                return Err(invalid(format!("the entry {name:?} lies outside the archive's data")));
            }
            if entries.iter().any(|e| e.name == name) {
                return Err(invalid(format!("the archive has two entries named {name:?}")));
            }
            extents.push((header_offset, least));
            entries.push(Entry {
                name: name.to_string(),
                size: entry_size,
                compressed_size,
                crc,
                method,
                header_offset,
            });
        }
        if !fields.bytes.is_empty() {
            return Err(invalid("the archive's list of entries is longer than its entries"));
        }
        // Entries that share bytes are how a small file is made to unpack into an enormous one.
        extents.sort_unstable();
        if extents.windows(2).any(|pair| pair[0].0 + pair[0].1 > pair[1].0) {
            return Err(invalid("entries of the archive overlap"));
        }
        Ok(Self { input, entries, directory_offset: offset })
    }

    /// The entries in the order the archive lists them.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Position of the entry with this exact name.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }

    /// Opens the data of entry `index` for reading from its start.
    pub async fn read(&mut self, index: usize) -> Result<EntryReader<'_, R>, ZipError> {
        let Some(entry) = self.entries.get(index) else {
            return Err(invalid("the archive has no such entry"));
        };
        let header = read_at(&mut self.input, entry.header_offset, LOCAL_HEADER_LEN as usize).await?;
        let mut fields = Fields { bytes: &header };
        if fields.u32()? != LOCAL_HEADER {
            return Err(invalid(format!("the entry {:?} does not start where the archive says", entry.name)));
        }
        fields.take(2)?; // version
        let flags = fields.u16()?;
        let method = fields.u16()?;
        fields.take(16)?; // time, date, checksum and sizes: the directory's are the ones used
        let (name_len, extra_len) = (fields.u16()?, fields.u16()?);
        // The entry's own header must describe the same entry as the directory does.
        let mut name = vec![0; usize::from(name_len)];
        self.input.read_exact(&mut name).await.map_err(|_| invalid("the archive is cut short"))?;
        if flags & FLAG_ENCRYPTED != 0 || method != entry.method || name != entry.name.as_bytes() {
            return Err(invalid(format!("the entry {:?} is described in two different ways", entry.name)));
        }
        let data_offset = entry.header_offset + LOCAL_HEADER_LEN + u64::from(name_len) + u64::from(extra_len);
        if data_offset.checked_add(entry.compressed_size).is_none_or(|end| end > self.directory_offset) {
            return Err(invalid(format!("the entry {:?} lies outside the archive's data", entry.name)));
        }
        self.input.seek(SeekFrom::Start(data_offset)).await?;
        Ok(EntryReader {
            input: &mut self.input,
            name: &entry.name,
            remaining: entry.compressed_size,
            block: vec![0; BLOCK],
            start: 0,
            end: 0,
            inflate: (entry.method == METHOD_DEFLATED).then(|| Decompress::new(false)),
            stream_ended: false,
            produced: 0,
            size: entry.size,
            crc: Crc::new(),
            expected_crc: entry.crc,
            finished: false,
        })
    }
}

/// The data of one entry, decompressed as it is read.
#[derive(Debug)]
pub struct EntryReader<'a, R> {
    input: &'a mut R,
    name: &'a str,
    /// Compressed bytes of the entry not yet read from the file.
    remaining: u64,
    block: Vec<u8>,
    start: usize,
    end: usize,
    inflate: Option<Decompress>,
    stream_ended: bool,
    produced: u64,
    size: u64,
    crc: Crc,
    expected_crc: u32,
    finished: bool,
}

impl<R: AsyncRead + Unpin> EntryReader<'_, R> {
    fn bad(&self, what: &str) -> ZipError {
        invalid(format!("the entry {:?} {what}", self.name))
    }

    /// Reads the next piece of the entry into `buf` and returns how many bytes that was; 0
    /// means the entry has ended and that its length and checksum were what the archive
    /// declared. Data that goes beyond the declared length is an error as soon as it appears.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, ZipError> {
        if self.finished || buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.start == self.end && self.remaining > 0 {
                let want = (self.block.len() as u64).min(self.remaining) as usize;
                let got = self.input.read(&mut self.block[..want]).await?;
                if got == 0 {
                    return Err(self.bad("is cut short"));
                }
                self.start = 0;
                self.end = got;
                self.remaining -= got as u64;
            }
            let exhausted = self.start == self.end && self.remaining == 0;
            let produced = match self.inflate.as_mut() {
                None => {
                    let n = buf.len().min(self.end - self.start);
                    buf[..n].copy_from_slice(&self.block[self.start..self.start + n]);
                    self.start += n;
                    self.stream_ended = n == 0 && exhausted;
                    n
                }
                Some(_) if self.stream_ended => 0,
                Some(inflate) => {
                    let (before_in, before_out) = (inflate.total_in(), inflate.total_out());
                    let status =
                        inflate.decompress(&self.block[self.start..self.end], buf, FlushDecompress::None);
                    let consumed = (inflate.total_in() - before_in) as usize;
                    let produced = (inflate.total_out() - before_out) as usize;
                    self.start += consumed;
                    match status {
                        Ok(Status::StreamEnd) => self.stream_ended = true,
                        Ok(_) if consumed == 0 && produced == 0 && exhausted => {
                            return Err(self.bad("is cut short"));
                        }
                        Ok(_) if consumed == 0 && produced == 0 => {
                            return Err(self.bad("cannot be decompressed"));
                        }
                        Ok(_) => {}
                        Err(_) => return Err(self.bad("cannot be decompressed")),
                    }
                    produced
                }
            };
            if produced > 0 {
                self.produced += produced as u64;
                if self.produced > self.size {
                    return Err(self.bad("holds more data than it declares"));
                }
                self.crc.update(&buf[..produced]);
                return Ok(produced);
            }
            if self.stream_ended {
                if self.start != self.end || self.remaining != 0 {
                    return Err(self.bad("is followed by data that does not belong to it"));
                }
                if self.produced != self.size {
                    return Err(self.bad("holds less data than it declares"));
                }
                if self.crc.sum() != self.expected_crc {
                    return Err(self.bad("is damaged: its checksum does not match"));
                }
                self.finished = true;
                return Ok(0);
            }
        }
    }

    /// Reads the whole entry into memory. Fails if it is longer than `limit` bytes.
    pub async fn read_all(&mut self, limit: usize) -> Result<Vec<u8>, ZipError> {
        if self.size > limit as u64 {
            return Err(self.bad(&format!("is {} bytes long; at most {limit} are accepted", self.size)));
        }
        let mut out = Vec::with_capacity(self.size as usize);
        let mut piece = vec![0; BLOCK.min(limit.max(1))];
        loop {
            let n = self.read(&mut piece).await?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&piece[..n]);
        }
    }

    /// Reads the entry to its end without keeping the data, which checks its length and
    /// checksum. Returns the number of bytes it held.
    pub async fn verify(&mut self) -> Result<u64, ZipError> {
        let mut piece = vec![0; BLOCK];
        while self.read(&mut piece).await? > 0 {}
        Ok(self.produced)
    }
}
