//! A zip archive made in memory or in a file (PKWARE's APPNOTE.TXT 6.3.10, sections 4.3 and 4.4,
//! <https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT>): each entry its local header
//! with the CRC-32 and the sizes, then its data; the central directory at the end. An entry is
//! compressed before its header is written, or its bytes are streamed as they are and the header
//! filled in after them. No data descriptor, no extra field, no ZIP64; names ASCII; the DOS
//! time of the moment given, in UTC.

use std::io::{Cursor, ErrorKind, Read, Seek, SeekFrom, Write};
use std::time::{SystemTime, UNIX_EPOCH};

/// The longest archive made here: a size or an offset of `0xFFFFFFFF` stands for one ZIP64 tells
/// (APPNOTE 4.4.8, 4.4.9, 4.4.16).
pub const MAX: u64 = 0xFFFF_FFFE;

/// The fixed parts of a local header, of a central header and of the archive's end (APPNOTE 4.3.7,
/// 4.3.12, 4.3.16), bytes.
const LOCAL: u64 = 30;
const CENTRAL: u64 = 46;
const END: u64 = 22;
/// Where a local header holds its CRC-32, the two sizes after it (APPNOTE 4.3.7).
const CRC_AT: u64 = 14;
/// A streamed entry's buffer, bytes.
const BUFFER: usize = 1 << 20;

/// How an entry is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Method 0: as it is (pictures and documents, which are compressed already).
    Store,
    /// Method 8: Deflate (texts and logs).
    Deflate,
}

/// A zip being written, in memory or over a file that is empty.
#[derive(Debug)]
pub struct Zip<W = Cursor<Vec<u8>>> {
    out: W,
    /// The bytes written: the next local header's offset.
    length: u64,
    /// The most bytes the whole archive may have.
    limit: u64,
    central: Vec<u8>,
    entries: u16,
    time: u16,
    date: u16,
}

/// Why an entry cannot be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipError {
    /// A name that is not plain ASCII, or longer than a header holds.
    Name(String),
    /// More than ZIP's 4 GiB or 65,535 entries without ZIP64, or than the archive's own limit.
    TooLarge,
    /// Reading or writing failed.
    Io(ErrorKind),
}

impl From<std::io::Error> for ZipError {
    fn from(error: std::io::Error) -> ZipError {
        ZipError::Io(error.kind())
    }
}

/// The length of an archive of `entries`, each its name and its bytes, stored as they are.
pub fn stored_length<'a>(entries: impl IntoIterator<Item = (&'a str, u64)>) -> u64 {
    entries.into_iter().fold(END, |sum, (name, bytes)| {
        sum.saturating_add(LOCAL + CENTRAL + 2 * name.len() as u64)
            .saturating_add(bytes)
    })
}

impl Zip {
    /// An empty zip in memory whose entries carry the DOS time of `at`, in UTC.
    pub fn new(at: SystemTime) -> Zip {
        Zip::over(Cursor::default(), MAX, at)
    }

    /// The archive's bytes.
    pub fn finish(self) -> Result<Vec<u8>, ZipError> {
        self.end().map(Cursor::into_inner)
    }
}

impl<W: Write + Seek> Zip<W> {
    /// An empty zip over `out`, which is empty, of at most `limit` bytes ([`MAX`] at the most);
    /// its entries carry the DOS time of `at`, in UTC.
    pub fn over(out: W, limit: u64, at: SystemTime) -> Zip<W> {
        let seconds = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let (time, date) = dos_time(seconds);
        Zip {
            out,
            length: 0,
            limit: limit.min(MAX),
            central: Vec::new(),
            entries: 0,
            time,
            date,
        }
    }

    /// Adds an entry.
    pub fn add(&mut self, name: &str, data: &[u8], method: Method) -> Result<(), ZipError> {
        let crc = crc32fast::hash(data);
        let stored;
        let body: &[u8] = match method {
            Method::Store => data,
            Method::Deflate => {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                // Writing into a `Vec` does not fail.
                let _ = encoder.write_all(data);
                stored = encoder.finish().unwrap_or_default();
                &stored
            }
        };
        let (size, packed) = (data.len() as u64, body.len() as u64);
        self.room(name, LOCAL + name.len() as u64 + packed)?;
        let offset = self.length;
        let common = self.common(name, method, crc, packed, size)?;
        self.local(&common, name)?;
        self.put(body)?;
        self.list(&common, name, offset)
    }

    /// Adds an entry of all that `from` still gives, stored as it is: read by a buffer, never
    /// whole into memory, each part given to `seen` on its way.
    pub fn add_stored(
        &mut self,
        name: &str,
        from: &mut impl Read,
        mut seen: impl FnMut(&[u8]),
    ) -> Result<(), ZipError> {
        self.room(name, LOCAL + name.len() as u64)?;
        let offset = self.length;
        let empty = self.common(name, Method::Store, 0, 0, 0)?;
        self.local(&empty, name)?;
        let (mut crc, start) = (crc32fast::Hasher::new(), self.length);
        let mut buffer = vec![0; BUFFER];
        loop {
            let n = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            let read = buffer.get(..n).unwrap_or_default();
            self.room(name, read.len() as u64)?;
            crc.update(read);
            seen(read);
            self.put(read)?;
        }
        let (crc, size) = (crc.finalize(), self.length - start);
        let common = self.common(name, Method::Store, crc, size, size)?;
        // The header's CRC-32 and sizes, known now.
        self.out.seek(SeekFrom::Start(offset + CRC_AT))?;
        for word in [crc, small(size)?, small(size)?] {
            self.out.write_all(&word.to_le_bytes())?;
        }
        self.out.seek(SeekFrom::Start(self.length))?;
        self.list(&common, name, offset)
    }

    /// Writes the central directory and the archive's end; gives back what it was written to.
    pub fn end(mut self) -> Result<W, ZipError> {
        let offset = small(self.length)?;
        let size = small(self.central.len() as u64)?;
        let mut end = std::mem::take(&mut self.central);
        end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        end.extend_from_slice(&[0; 4]);
        end.extend_from_slice(&self.entries.to_le_bytes());
        end.extend_from_slice(&self.entries.to_le_bytes());
        end.extend_from_slice(&size.to_le_bytes());
        end.extend_from_slice(&offset.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        self.put(&end)?;
        self.out.flush()?;
        Ok(self.out)
    }

    /// Whether the archive has room for one more entry `name`, `more` bytes of it (its local
    /// header among them) not yet written, and for its end.
    fn room(&self, name: &str, more: u64) -> Result<(), ZipError> {
        let after = [CENTRAL, name.len() as u64, self.central.len() as u64, END];
        let whole = after.into_iter().sum::<u64>() + self.length;
        match self.entries < u16::MAX && whole.saturating_add(more) <= self.limit {
            true => Ok(()),
            false => Err(ZipError::TooLarge),
        }
    }

    /// The fields both headers share, from "version needed" to "extra field length".
    fn common(
        &self,
        name: &str,
        method: Method,
        crc: u32,
        packed: u64,
        size: u64,
    ) -> Result<Vec<u8>, ZipError> {
        let length = u16::try_from(name.len()).unwrap_or_default();
        if length == 0 || !name.is_ascii() {
            return Err(ZipError::Name(name.to_string()));
        }
        let code: u16 = match method {
            Method::Store => 0,
            Method::Deflate => 8,
        };
        let mut common = Vec::with_capacity(26);
        for half in [20, 0, code, self.time, self.date] {
            common.extend_from_slice(&u16::to_le_bytes(half));
        }
        for word in [crc, small(packed)?, small(size)?] {
            common.extend_from_slice(&word.to_le_bytes());
        }
        common.extend_from_slice(&length.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());
        Ok(common)
    }

    /// Writes a local header.
    fn local(&mut self, common: &[u8], name: &str) -> Result<(), ZipError> {
        let signature = 0x0403_4b50u32.to_le_bytes();
        self.put(&[&signature, common, name.as_bytes()].concat())
    }

    /// Lists an entry written at `offset` in the central directory.
    fn list(&mut self, common: &[u8], name: &str, offset: u64) -> Result<(), ZipError> {
        let offset = small(offset)?;
        self.central
            .extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        // Made by: version 2.0 of MS-DOS's attribute form.
        self.central.extend_from_slice(&20u16.to_le_bytes());
        self.central.extend_from_slice(common);
        // Comment length, disk number, internal and external attributes.
        self.central.extend_from_slice(&[0; 10]);
        self.central.extend_from_slice(&offset.to_le_bytes());
        self.central.extend_from_slice(name.as_bytes());
        self.entries += 1;
        Ok(())
    }

    /// Writes `bytes` at the archive's end so far.
    fn put(&mut self, bytes: &[u8]) -> Result<(), ZipError> {
        self.out.write_all(bytes)?;
        self.length += bytes.len() as u64;
        Ok(())
    }
}

/// A size or an offset as a header holds it.
fn small(n: u64) -> Result<u32, ZipError> {
    u32::try_from(n).map_err(|_| ZipError::TooLarge)
}

/// The MS-DOS time and date (APPNOTE 4.4.6) of a moment in seconds since 1970, UTC; a moment
/// before 1980 is 1980-01-01 00:00.
pub fn dos_time(seconds: u64) -> (u16, u16) {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm, "chrono-Compatible Low-Level Date
    // Algorithms", days_from_civil's inverse).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    if year < 1980 {
        return (0, (1 << 5) | 1);
    }
    let year = (year - 1980).min(127) as u16;
    let time = (((rest / 3600) << 11) | ((rest % 3600 / 60) << 5) | ((rest % 60) / 2)) as u16;
    (time, (year << 9) | ((month as u16) << 5) | day as u16)
}
