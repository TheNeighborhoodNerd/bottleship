//! What is inside a backup, once unlocked: a short note, then each file in
//! turn with its name, size and fingerprint.
//!
//! Why not a zip (the plan's first idea): backups are always locked
//! (2026-11-14), so no zip tool could open one anyway, and a zip keeps
//! its list of files at the end, which would mean unlocking a whole backup
//! into a second copy before reading it. This format is read front to back
//! in one go: a restore unlocks, checks and unpacks at the same time.
//!
//! ```text
//! "BTLSARC1"
//! note:   Bottleship version (u16 length + text), layout (i64), made at (i64),
//!         website files included (u8)
//! files:  name (u16 length + text), size (u64), the bytes, SHA-256 (32)
//! end:    a name of length 0, then how many files there were (u64)
//! ```
//! Numbers are big-endian.

use std::fmt;
use std::io::{self, Read, Write};

use sha2::{Digest, Sha256};

use crate::config::DATABASE_FILE;
use crate::sites::store::FOLDER as SITE_FILES;

const MAGIC: &[u8; 8] = b"BTLSARC1";
const MAX_VERSION_BYTES: usize = 64;
const MAX_NAME_BYTES: usize = 256;
const COPY_PIECE: usize = 64 * 1024;

/// The note at the start of a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The Bottleship version that made it, for people reading the Backups page.
    pub bottleship_version: String,
    /// The database layout (migration number). A backup from a newer layout
    /// than this Bottleship knows is refused, like a newer database.
    pub layout: i64,
    /// When it was made (seconds since 1970).
    pub made_at: i64,
    pub website_files: bool,
}

/// The only things a backup may hold. Anything else in a file is refused,
/// so a made-up backup can't write outside the data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Database,
    KeyFile,
    /// A website file, by its fingerprint (which is also its name).
    SiteFile([u8; 32]),
}

impl Item {
    /// Its name in the backup, which is also its place in the data folder.
    pub fn name(&self) -> String {
        match self {
            Self::Database => DATABASE_FILE.to_string(),
            Self::KeyFile => crate::auth::KEY_FILE.to_string(),
            Self::SiteFile(hash) => {
                let hex = crate::auth::hex(hash);
                format!("{SITE_FILES}/{}/{hex}", hex.get(..2).unwrap_or("00"))
            }
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        if name == DATABASE_FILE {
            return Some(Self::Database);
        }
        if name == crate::auth::KEY_FILE {
            return Some(Self::KeyFile);
        }
        let rest = name.strip_prefix(SITE_FILES)?.strip_prefix('/')?;
        let (folder, hex) = rest.split_once('/')?;
        let hash = from_hex(hex)?;
        (hex.get(..2) == Some(folder)).then_some(Self::SiteFile(hash))
    }
}

fn from_hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        *slot = digit(*pair.first()?)? << 4 | digit(*pair.get(1)?)?;
    }
    Some(out)
}

/// Why the inside of a backup can't be read.
#[derive(Debug)]
pub enum ArchiveError {
    /// Unlocked, but not laid out as a backup (or changed on purpose).
    Damaged(&'static str),
    /// A file's contents don't match its fingerprint.
    WrongContents(String),
    Io(io::Error),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged(what) => write!(f, "the backup is damaged ({what})"),
            Self::WrongContents(name) => write!(f, "the backup is damaged ({name} has changed)"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl ArchiveError {
    /// The backup ends before it should (cut short while copied or saved).
    pub fn is_cut_short(&self) -> bool {
        matches!(self, Self::Damaged(what) if *what == ENDS_TOO_EARLY)
    }
}

const ENDS_TOO_EARLY: &str = "ends too early";

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Writes a backup's contents.
pub struct ArchiveWriter<W: Write> {
    out: W,
    count: u64,
}

impl<W: Write> ArchiveWriter<W> {
    pub fn start(mut out: W, note: &Note) -> io::Result<Self> {
        out.write_all(MAGIC)?;
        write_text(&mut out, &note.bottleship_version)?;
        out.write_all(&note.layout.to_be_bytes())?;
        out.write_all(&note.made_at.to_be_bytes())?;
        out.write_all(&[u8::from(note.website_files)])?;
        Ok(Self { out, count: 0 })
    }

    /// Adds one file of `size` bytes, read from `contents`. Fails if
    /// `contents` holds more or fewer bytes than `size`.
    pub fn add(&mut self, item: &Item, size: u64, contents: &mut impl Read) -> io::Result<()> {
        write_text(&mut self.out, &item.name())?;
        self.out.write_all(&size.to_be_bytes())?;
        let mut hasher = Sha256::new();
        let mut piece = vec![0u8; COPY_PIECE];
        let mut left = size;
        while left > 0 {
            let want = usize::try_from(left).unwrap_or(COPY_PIECE).min(COPY_PIECE);
            let got = contents.read(&mut piece[..want])?;
            if got == 0 {
                return Err(io::Error::other(format!(
                    "{} got shorter while being backed up",
                    item.name()
                )));
            }
            let done = piece.get(..got).unwrap_or_default();
            hasher.update(done);
            self.out.write_all(done)?;
            left -= got as u64;
        }
        self.out.write_all(&hasher.finalize())?;
        self.count += 1;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&0u16.to_be_bytes())?;
        self.out.write_all(&self.count.to_be_bytes())?;
        Ok(self.out)
    }
}

fn write_text(out: &mut impl Write, text: &str) -> io::Result<()> {
    let len = u16::try_from(text.len()).map_err(io::Error::other)?;
    out.write_all(&len.to_be_bytes())?;
    out.write_all(text.as_bytes())
}

/// Reads a backup's contents, front to back.
pub struct ArchiveReader<R: Read> {
    input: R,
    count: u64,
    finished: bool,
}

/// The next file in a backup: what it is and how big.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub item: Item,
    pub size: u64,
}

impl<R: Read> ArchiveReader<R> {
    pub fn start(mut input: R) -> Result<(Self, Note), ArchiveError> {
        let mut magic = [0u8; 8];
        read_exact(&mut input, &mut magic)?;
        if &magic != MAGIC {
            return Err(ArchiveError::Damaged("not laid out as a backup"));
        }
        let bottleship_version = read_text(&mut input, MAX_VERSION_BYTES)?;
        let layout = i64::from_be_bytes(read_array(&mut input)?);
        let made_at = i64::from_be_bytes(read_array(&mut input)?);
        let [website_files] = read_array::<1>(&mut input)?;
        let note = Note {
            bottleship_version,
            layout,
            made_at,
            website_files: website_files == 1,
        };
        Ok((
            Self {
                input,
                count: 0,
                finished: false,
            },
            note,
        ))
    }

    /// The next file, or `None` at the (checked) end. After `Some`, call
    /// [`ArchiveReader::copy_to`] before asking again.
    pub fn next_entry(&mut self) -> Result<Option<Entry>, ArchiveError> {
        if self.finished {
            return Ok(None);
        }
        let name = read_text(&mut self.input, MAX_NAME_BYTES)?;
        if name.is_empty() {
            let count = u64::from_be_bytes(read_array(&mut self.input)?);
            if count != self.count {
                return Err(ArchiveError::Damaged("files missing"));
            }
            let mut more = [0u8; 1];
            if self.input.read(&mut more)? != 0 {
                return Err(ArchiveError::Damaged("something after the end"));
            }
            self.finished = true;
            return Ok(None);
        }
        let item =
            Item::from_name(&name).ok_or(ArchiveError::Damaged("a file Bottleship doesn't use"))?;
        let size = u64::from_be_bytes(read_array(&mut self.input)?);
        Ok(Some(Entry { item, size }))
    }

    /// Copies the current file's contents to `out`, then checks them
    /// against the fingerprint. On an error `out` holds rubbish: throw it
    /// away.
    pub fn copy_to(&mut self, entry: &Entry, out: &mut impl Write) -> Result<(), ArchiveError> {
        let mut hasher = Sha256::new();
        let mut piece = vec![0u8; COPY_PIECE];
        let mut left = entry.size;
        while left > 0 {
            let want = usize::try_from(left).unwrap_or(COPY_PIECE).min(COPY_PIECE);
            let got = self.input.read(&mut piece[..want])?;
            if got == 0 {
                return Err(ArchiveError::Damaged(ENDS_TOO_EARLY));
            }
            let done = piece.get(..got).unwrap_or_default();
            hasher.update(done);
            out.write_all(done)?;
            left -= got as u64;
        }
        let expected: [u8; 32] = read_array(&mut self.input)?;
        let got: [u8; 32] = hasher.finalize().into();
        let named_for = match entry.item {
            Item::SiteFile(hash) => Some(hash),
            _ => None,
        };
        if got != expected || named_for.is_some_and(|hash| hash != got) {
            return Err(ArchiveError::WrongContents(entry.item.name()));
        }
        self.count += 1;
        Ok(())
    }
}

fn read_exact(input: &mut impl Read, out: &mut [u8]) -> Result<(), ArchiveError> {
    input.read_exact(out).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            ArchiveError::Damaged(ENDS_TOO_EARLY)
        } else {
            ArchiveError::Io(error)
        }
    })
}

fn read_array<const N: usize>(input: &mut impl Read) -> Result<[u8; N], ArchiveError> {
    let mut out = [0u8; N];
    read_exact(input, &mut out)?;
    Ok(out)
}

fn read_text(input: &mut impl Read, most: usize) -> Result<String, ArchiveError> {
    let len = usize::from(u16::from_be_bytes(read_array(input)?));
    if len > most {
        return Err(ArchiveError::Damaged("a name that is too long"));
    }
    let mut bytes = vec![0u8; len];
    read_exact(input, &mut bytes)?;
    String::from_utf8(bytes).map_err(|_| ArchiveError::Damaged("a name that isn't text"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn note() -> Note {
        Note {
            bottleship_version: "0.1.0".into(),
            layout: 16,
            made_at: 1_763_100_000,
            website_files: true,
        }
    }

    fn site_file(contents: &[u8]) -> Item {
        Item::SiteFile(Sha256::digest(contents).into())
    }

    fn write(files: &[(Item, &[u8])]) -> Vec<u8> {
        let mut writer = ArchiveWriter::start(Vec::new(), &note()).unwrap();
        for (item, contents) in files {
            writer
                .add(item, contents.len() as u64, &mut &contents[..])
                .unwrap();
        }
        writer.finish().unwrap()
    }

    type Files = Vec<(Item, Vec<u8>)>;

    fn read_all(bytes: &[u8]) -> Result<(Note, Files), ArchiveError> {
        let (mut reader, note) = ArchiveReader::start(bytes)?;
        let mut files = Vec::new();
        while let Some(entry) = reader.next_entry()? {
            let mut out = Vec::new();
            reader.copy_to(&entry, &mut out)?;
            files.push((entry.item, out));
        }
        Ok((note, files))
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let picture: &[u8] = b"\x89PNG not really";
        let files = [
            (Item::Database, &b"SQLite format 3"[..]),
            (Item::KeyFile, &[9u8; 32][..]),
            (site_file(picture), picture),
            (site_file(b""), &b""[..]),
        ];
        let (read_note, read_files) = read_all(&write(&files)).unwrap();
        assert_eq!(read_note, note());
        assert_eq!(read_files.len(), 4);
        for ((item, contents), (read_item, read_contents)) in files.iter().zip(&read_files) {
            assert_eq!(item, read_item);
            assert_eq!(*contents, &read_contents[..]);
        }
    }

    #[test]
    fn names_that_could_escape_the_data_folder_are_refused() {
        for name in [
            "../bottleship.db",
            "/etc/passwd",
            "site-files/../../x",
            "site-files/incoming/abc",
            "site-files/00/../../../../etc/passwd",
            "backups/bottleship.db",
            "Bottleship.DB",
        ] {
            assert_eq!(Item::from_name(name), None, "{name}");
        }
        let item = site_file(b"x");
        assert_eq!(Item::from_name(&item.name()), Some(item.clone()));
        // The folder must match the name.
        let wrong = item.name().replacen("site-files/", "site-files/z", 1);
        assert_eq!(Item::from_name(&wrong), None);
    }

    #[test]
    fn changed_cut_or_padded_contents_are_refused() {
        let files = [(Item::Database, &b"the database"[..])];
        let good = write(&files);

        // A changed byte in the file (its fingerprint no longer matches).
        let mut changed = good.clone();
        let at = changed.windows(3).position(|w| w == b"the").unwrap();
        changed[at] = b'T';
        assert!(matches!(
            read_all(&changed),
            Err(ArchiveError::WrongContents(_))
        ));

        // Cut short anywhere.
        for cut in 1..good.len() {
            assert!(read_all(&good[..cut]).is_err(), "cut at {cut}");
        }

        // Something after the end.
        let mut padded = good.clone();
        padded.push(0);
        assert!(read_all(&padded).is_err());
    }

    #[test]
    fn a_website_file_must_match_its_own_name() {
        // Right fingerprint for its contents, but stored under another name.
        let mut writer = ArchiveWriter::start(Vec::new(), &note()).unwrap();
        writer
            .add(&site_file(b"other"), 4, &mut &b"evil"[..])
            .unwrap();
        let bytes = writer.finish().unwrap();
        assert!(matches!(
            read_all(&bytes),
            Err(ArchiveError::WrongContents(_))
        ));
    }

    #[test]
    fn a_file_that_shrinks_while_being_backed_up_is_an_error() {
        let mut writer = ArchiveWriter::start(Vec::new(), &note()).unwrap();
        assert!(
            writer
                .add(&Item::Database, 100, &mut &b"short"[..])
                .is_err()
        );
    }
}
