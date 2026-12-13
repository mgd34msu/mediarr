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

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    const LIMITS: Limits = Limits { max_entries: 100, max_directory_bytes: 64 * 1024, max_name_bytes: 255 };

    // Two archives written by Python's zipfile module: one the classic way (sizes in front
    // of the data, a deflated and a stored entry, an archive comment), one to an output that
    // cannot seek (sizes after the data).
    const FOREIGN_CLASSIC: &[u8] = &[
        0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x50, 0x8d, 0x5d, 0x68, 0x42, 0xaa,
        0xb7, 0x10, 0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x6e, 0x6f, 0x74, 0x65,
        0x73, 0x2f, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x2e, 0x74, 0x78, 0x74, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57,
        0xc8, 0xc0, 0x4e, 0x72, 0xe1, 0x10, 0xa7, 0x82, 0x2c, 0x00, 0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x50, 0x8d, 0x5d, 0x3c, 0x2e, 0xa6, 0x0d, 0x28, 0x00, 0x00, 0x00, 0x28, 0x00,
        0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x72, 0x61, 0x77, 0x2e, 0x62, 0x69, 0x6e, 0x00, 0x01, 0x02, 0x03,
        0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14,
        0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25,
        0x26, 0x27, 0x50, 0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x50, 0x8d,
        0x5d, 0x68, 0x42, 0xaa, 0xb7, 0x10, 0x00, 0x00, 0x00, 0x78, 0x00, 0x00, 0x00, 0x0f, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x6e, 0x6f, 0x74,
        0x65, 0x73, 0x2f, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x2e, 0x74, 0x78, 0x74, 0x50, 0x4b, 0x01, 0x02, 0x14,
        0x03, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x50, 0x8d, 0x5d, 0x3c, 0x2e, 0xa6, 0x0d, 0x28, 0x00,
        0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x80, 0x01, 0x3d, 0x00, 0x00, 0x00, 0x72, 0x61, 0x77, 0x2e, 0x62, 0x69, 0x6e, 0x50, 0x4b, 0x05,
        0x06, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x72, 0x00, 0x00, 0x00, 0x8a, 0x00, 0x00, 0x00,
        0x0e, 0x00, 0x6d, 0x61, 0x64, 0x65, 0x20, 0x65, 0x6c, 0x73, 0x65, 0x77, 0x68, 0x65, 0x72, 0x65,
    ];
    const FOREIGN_STREAMED: &[u8] = &[
        0x50, 0x4b, 0x03, 0x04, 0x14, 0x00, 0x08, 0x00, 0x08, 0x00, 0x00, 0x50, 0x8d, 0x5d, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x73, 0x74, 0x72, 0x65,
        0x61, 0x6d, 0x2e, 0x74, 0x78, 0x74, 0x2b, 0x2e, 0x29, 0x4a, 0x4d, 0xcc, 0x4d, 0x4d, 0x51, 0x28, 0x1e,
        0x3a, 0x0c, 0x00, 0x50, 0x4b, 0x07, 0x08, 0x51, 0x07, 0x17, 0xa1, 0x0e, 0x00, 0x00, 0x00, 0xb4, 0x00,
        0x00, 0x00, 0x50, 0x4b, 0x01, 0x02, 0x14, 0x03, 0x14, 0x00, 0x08, 0x00, 0x08, 0x00, 0x00, 0x50, 0x8d,
        0x5d, 0x51, 0x07, 0x17, 0xa1, 0x0e, 0x00, 0x00, 0x00, 0xb4, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0x00, 0x00, 0x00, 0x73, 0x74, 0x72,
        0x65, 0x61, 0x6d, 0x2e, 0x74, 0x78, 0x74, 0x50, 0x4b, 0x05, 0x06, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x01, 0x00, 0x38, 0x00, 0x00, 0x00, 0x46, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    fn stamp() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-13T10:20:31Z").unwrap().with_timezone(&Utc)
    }

    /// Bytes that do not compress to nothing, so that data really spans many blocks.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        (0..len)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                if i % 3 == 0 { b'a' } else { (state >> 24) as u8 }
            })
            .collect()
    }

    async fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()), stamp());
        for (name, data) in entries {
            zip.start(name).await.unwrap();
            // In uneven pieces, as a caller streaming rows would.
            for piece in data.chunks(70_001) {
                zip.write(piece).await.unwrap();
            }
            zip.end().await.unwrap();
        }
        zip.finish().await.unwrap().into_inner()
    }

    async fn open(bytes: &[u8]) -> Result<ZipReader<Cursor<Vec<u8>>>, ZipError> {
        ZipReader::open(Cursor::new(bytes.to_vec()), LIMITS).await
    }

    /// Reads every entry of an archive, or says why it cannot be read.
    async fn unpack(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ZipError> {
        let mut zip = open(bytes).await?;
        let mut out = Vec::new();
        for index in 0..zip.entries().len() {
            let name = zip.entries()[index].name.clone();
            let data = zip.read(index).await?.read_all(64 * 1024 * 1024).await?;
            out.push((name, data));
        }
        Ok(out)
    }

    fn reason(result: Result<impl Sized, ZipError>) -> String {
        match result {
            Ok(_) => panic!("the archive should have been refused"),
            Err(ZipError::Invalid(reason)) => reason,
            Err(ZipError::Io(e)) => panic!("refused, but as an I/O failure: {e}"),
        }
    }

    /// Position of the last occurrence of `needle`.
    fn last(bytes: &[u8], needle: &[u8]) -> usize {
        bytes.windows(needle.len()).rposition(|w| w == needle).expect("pattern present")
    }

    #[tokio::test]
    async fn entries_come_back_as_they_were_written() {
        let big = noise(3 * 1024 * 1024 + 17);
        let entries: Vec<(&str, &[u8])> = vec![
            ("backup.json", b"{\"format\":1}"),
            ("empty", b""),
            ("tables/title.jsonl", &big),
            ("ünïcode name.txt", b"text"),
        ];
        let bytes = archive(&entries).await;
        assert!(bytes.len() < big.len(), "data is compressed");
        let mut zip = open(&bytes).await.unwrap();
        let listed: Vec<(&str, u64)> = zip.entries().iter().map(|e| (e.name.as_str(), e.size)).collect();
        assert_eq!(
            listed,
            [
                ("backup.json", 12),
                ("empty", 0),
                ("tables/title.jsonl", big.len() as u64),
                ("ünïcode name.txt", 4)
            ]
        );
        assert_eq!(zip.find("empty"), Some(1));
        assert_eq!(zip.find("Empty"), None);
        // In any order, and more than once.
        for index in [2, 0, 3, 1, 2] {
            let data = zip.read(index).await.unwrap().read_all(big.len()).await.unwrap();
            assert_eq!(data, entries[index].1, "entry {index}");
        }
        assert_eq!(zip.read(2).await.unwrap().verify().await.unwrap(), big.len() as u64);
        assert!(zip.read(4).await.is_err());
    }

    #[tokio::test]
    async fn an_entry_can_be_read_in_pieces_of_any_size() {
        let data = noise(200_000);
        let bytes = archive(&[("data", &data)]).await;
        for piece in [1usize, 7, 4096, 65_536, 1_000_000] {
            let mut zip = open(&bytes).await.unwrap();
            let mut entry = zip.read(0).await.unwrap();
            let mut out = Vec::new();
            let mut buf = vec![0; piece];
            loop {
                let n = entry.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n]);
            }
            assert_eq!(out, data, "in pieces of {piece}");
            assert_eq!(entry.read(&mut buf).await.unwrap(), 0, "the end stays the end");
        }
    }

    #[tokio::test]
    async fn every_archive_has_the_large_file_records_whatever_its_size() {
        let bytes = archive(&[("small", b"x")]).await;
        // Closing records: large record, its locator, then the short record that defers to it.
        let end = bytes.len() - 22;
        assert_eq!(bytes[end..end + 4], END_OF_DIRECTORY.to_le_bytes());
        assert_eq!(bytes[end + 8..end + 20], [0xff; 12], "counts, size and offset are deferred");
        assert_eq!(bytes[end - 20..end - 16], LOCATOR_64.to_le_bytes());
        assert_eq!(bytes[end - 76..end - 72], END_OF_DIRECTORY_64.to_le_bytes());
        // The entry's own header defers its sizes too, and they follow the data as 8 bytes each.
        assert_eq!(bytes[0..4], LOCAL_HEADER.to_le_bytes());
        assert_eq!(bytes[18..26], [0xff; 8]);
        let descriptor = last(&bytes, &DATA_DESCRIPTOR.to_le_bytes());
        assert_eq!(bytes[descriptor + 16..descriptor + 24], 1u64.to_le_bytes(), "unpacked size");
        assert_eq!(bytes[descriptor + 24..descriptor + 28], DIRECTORY_HEADER.to_le_bytes());
    }

    #[tokio::test]
    async fn archives_written_by_an_ordinary_zip_tool_are_read() {
        let classic = unpack(FOREIGN_CLASSIC).await.unwrap();
        assert_eq!(classic.len(), 2);
        assert_eq!(classic[0].0, "notes/hello.txt");
        assert_eq!(classic[0].1, b"hello hello hello hello hello\n".repeat(4));
        assert_eq!(classic[1].0, "raw.bin");
        assert_eq!(classic[1].1, (0..40).collect::<Vec<u8>>());

        let streamed = unpack(FOREIGN_STREAMED).await.unwrap();
        assert_eq!(streamed, [("stream.txt".to_string(), b"streamed ".repeat(20))]);
    }

    #[tokio::test]
    async fn an_archive_cut_short_anywhere_is_refused() {
        let data = noise(5000);
        let bytes = archive(&[("a", &data), ("b", b"second")]).await;
        for len in 0..bytes.len() {
            assert!(unpack(&bytes[..len]).await.is_err(), "cut to {len} of {} bytes", bytes.len());
        }
        for len in 0..FOREIGN_CLASSIC.len() {
            assert!(unpack(&FOREIGN_CLASSIC[..len]).await.is_err(), "cut to {len} bytes");
        }
        // Cut in the middle and closed again with the original ending: the closing records
        // no longer point at the list of entries.
        let mut spliced = bytes[..bytes.len() / 2].to_vec();
        spliced.extend_from_slice(&bytes[bytes.len() - 98..]);
        assert!(unpack(&spliced).await.is_err());
    }

    #[tokio::test]
    async fn a_changed_byte_never_yields_changed_data() {
        let original: Vec<(String, Vec<u8>)> = vec![
            ("first.txt".into(), b"some text, some text, some text".to_vec()),
            ("second".into(), noise(300)),
        ];
        let entries: Vec<(&str, &[u8])> = original.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        for bytes in [archive(&entries).await, FOREIGN_CLASSIC.to_vec(), FOREIGN_STREAMED.to_vec()] {
            let sound = unpack(&bytes).await.unwrap();
            let mut refused = 0;
            for at in 0..bytes.len() {
                for change in [0x01u8, 0x80, 0xff] {
                    let mut damaged = bytes.clone();
                    damaged[at] ^= change;
                    match unpack(&damaged).await {
                        // Some bytes carry nothing that is used (times, attributes, the
                        // sizes repeated in front of the data): changing them changes nothing.
                        Ok(read) => {
                            let same_data = read.iter().map(|(_, d)| d).eq(sound.iter().map(|(_, d)| d));
                            assert!(same_data, "byte {at} changed by {change:#x} altered the data read");
                        }
                        Err(_) => refused += 1,
                    }
                }
            }
            assert!(refused > bytes.len(), "most damage is noticed ({refused} of {})", bytes.len() * 3);
        }
    }

    #[tokio::test]
    async fn a_changed_name_is_noticed_even_though_names_have_no_checksum() {
        let bytes = archive(&[("config.toml", b"x = 1")]).await;
        // In the entry's own header only: the two descriptions of the entry disagree.
        let mut own = bytes.clone();
        own[30] = b'k';
        assert!(reason(unpack(&own).await).contains("two different ways"));
        // In the directory only: likewise.
        let mut listed = bytes.clone();
        let at = last(&bytes, b"config.toml");
        listed[at] = b'k';
        assert!(reason(unpack(&listed).await).contains("two different ways"));
        // In both, the archive is simply an archive with another name in it, which is for
        // the caller to judge.
        listed[30] = b'k';
        assert_eq!(unpack(&listed).await.unwrap()[0].0, "konfig.toml");
    }

    #[tokio::test]
    async fn an_entry_count_that_cannot_be_true_is_refused_before_anything_is_allocated() {
        let bytes = archive(&[("a", b"x")]).await;
        let record = last(&bytes, &END_OF_DIRECTORY_64.to_le_bytes());
        for claimed in [101u64, 1 << 40, u64::MAX] {
            let mut lying = bytes.clone();
            lying[record + 24..record + 32].copy_from_slice(&claimed.to_le_bytes());
            lying[record + 32..record + 40].copy_from_slice(&claimed.to_le_bytes());
            assert!(reason(open(&lying).await).contains("at most 100 are accepted"), "{claimed} entries");
        }
        // A list of entries larger than the limit, likewise.
        let mut lying = bytes.clone();
        lying[record + 40..record + 48].copy_from_slice(&(1u64 << 50).to_le_bytes());
        assert!(reason(open(&lying).await).contains("list of entries takes"));
        // More entries than the list can hold.
        let mut lying = bytes.clone();
        lying[record + 24..record + 32].copy_from_slice(&50u64.to_le_bytes());
        lying[record + 32..record + 40].copy_from_slice(&50u64.to_le_bytes());
        assert!(open(&lying).await.is_err());
    }

    #[tokio::test]
    async fn the_limits_on_entries_and_names_are_enforced() {
        let names: Vec<String> = (0..101).map(|i| format!("entry-{i}")).collect();
        let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"x".as_slice())).collect();
        assert!(open(&archive(&entries[..100]).await).await.is_ok());
        assert!(reason(open(&archive(&entries).await).await).contains("at most 100"));

        let long = "n".repeat(256);
        assert!(open(&archive(&[(&long[..255], b"x")]).await).await.is_ok());
        assert!(reason(open(&archive(&[(&long, b"x")]).await).await).contains("1 to 255"));

        let many: Vec<String> = (0..100).map(|i| format!("{i:0>255}")).collect();
        let entries: Vec<(&str, &[u8])> = many.iter().map(|n| (n.as_str(), b"".as_slice())).collect();
        let small = Limits { max_directory_bytes: 1024, ..LIMITS };
        let refused = ZipReader::open(Cursor::new(archive(&entries).await), small).await;
        assert!(reason(refused).contains("at most 1024"));
    }

    #[tokio::test]
    async fn two_entries_with_one_name_are_refused() {
        let bytes = archive(&[("backup.json", b"one"), ("other", b"x"), ("backup.json", b"two")]).await;
        assert!(reason(open(&bytes).await).contains("two entries named \"backup.json\""));
    }

    #[tokio::test]
    async fn an_entry_that_unpacks_to_more_than_it_declares_is_stopped() {
        let data = vec![0u8; 4 * 1024 * 1024];
        let bytes = archive(&[("zeros", &data)]).await;
        assert!(bytes.len() < 16 * 1024, "four megabytes of zeros compress to almost nothing");
        // The directory now claims the entry is 1000 bytes long.
        let listed = last(&bytes, b"zeros");
        let mut lying = bytes.clone();
        lying[listed + 9..listed + 17].copy_from_slice(&1000u64.to_le_bytes());
        let mut zip = open(&lying).await.unwrap();
        assert_eq!(zip.entries()[0].size, 1000);
        let mut entry = zip.read(0).await.unwrap();
        let mut buf = vec![0; 600];
        let mut delivered = 0;
        let refusal = loop {
            match entry.read(&mut buf).await {
                Ok(n) => {
                    assert!(n > 0, "the entry must not end well");
                    delivered += n;
                }
                Err(e) => break e,
            }
        };
        assert!(delivered <= 1000, "never more than declared is handed out ({delivered})");
        assert!(reason(Err::<(), _>(refusal)).contains("more data than it declares"));
        assert!(reason(zip.read(0).await.unwrap().read_all(999).await).contains("at most 999"));

        // And one that claims more than it holds ends in an error, not in a short read.
        let mut lying = bytes.clone();
        lying[listed + 9..listed + 17].copy_from_slice(&(5u64 * 1024 * 1024).to_le_bytes());
        assert!(reason(unpack(&lying).await).contains("less data than it declares"));
    }

    #[tokio::test]
    async fn entries_that_share_bytes_are_refused() {
        let bytes = archive(&[("a", &noise(2000)), ("b", &noise(2000))]).await;
        let first = last(&bytes, b"a\x01\x00\x18\x00");
        let second = last(&bytes, b"b\x01\x00\x18\x00");
        // Point the second entry at the first one's bytes.
        let mut lying = bytes.clone();
        lying.copy_within(first + 21..first + 29, second + 21);
        assert!(reason(open(&lying).await).contains("overlap"));
        // Or beyond the data altogether.
        let mut lying = bytes.clone();
        lying[second + 21..second + 29].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        assert!(reason(open(&lying).await).contains("outside the archive's data"));
    }

    #[tokio::test]
    async fn things_that_are_not_zip_archives_are_refused() {
        for bytes in [&b""[..], b"PK", b"just some text that is long enough to hold a record", &[0u8; 4096]] {
            assert!(open(bytes).await.is_err());
        }
        // Trailing bytes after the closing record, or a closing record that lies about its comment.
        let mut padded = archive(&[("a", b"x")]).await;
        padded.extend_from_slice(b"extra");
        assert!(reason(open(&padded).await).contains("does not end like a zip archive"));
        // Encrypted entries and other compression methods are named as such.
        let bytes = archive(&[("a", b"x")]).await;
        let listed = last(&bytes, &DIRECTORY_HEADER.to_le_bytes());
        let mut encrypted = bytes.clone();
        encrypted[listed + 8] |= 1;
        assert!(reason(open(&encrypted).await).contains("encrypted"));
        let mut other = bytes.clone();
        other[listed + 10] = 14;
        assert!(reason(open(&other).await).contains("compression method 14"));
    }

    #[tokio::test]
    async fn the_writer_refuses_to_be_used_out_of_order() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()), stamp());
        assert!(zip.write(b"x").await.is_err(), "no entry started");
        assert!(zip.end().await.is_err());
        assert!(zip.start("").await.is_err());
        zip.start("a").await.unwrap();
        assert!(zip.start("b").await.is_err(), "the first entry is still open");
        zip.write(b"x").await.unwrap();
        zip.end().await.unwrap();
        zip.start("b").await.unwrap();
        assert!(zip.finish().await.is_err(), "an entry is still open");
    }
}
