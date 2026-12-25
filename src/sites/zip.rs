//! Opening a zipped site (f24).
//!
//! The zip format itself is read by the `zip` package (the owner and the first
//! professional review, 2026-11-15: no hand-written zip reader; Bottleship had one
//! until then). This file adds Bottleship's own rules on top:
//!
//! - Only files stored plainly or with the usual "deflate" packing, in the
//!   usual layout or the extra-large "zip64" one (past 4 GB or 65,535
//!   files). Other packing methods, password-protected zips and zips split
//!   over several files are refused with a plain reason.
//! - Every name is checked before anything is unpacked. A name that tries to
//!   climb out of the site (`../`), starts at the top of the disk, or holds
//!   invisible characters refuses the whole zip. (Files are stored under
//!   their fingerprint, never under these names, so such a name couldn't
//!   reach the disk anyway; refusing it is a second lock on the same door.)
//!   Folders, shortcuts (symlinks) and computer clutter are left out.
//! - The zip is read from a file, one entry at a time, in small pieces: never
//!   held whole in memory (the owner dropped the size limits, 2026-11-13). Unpacking
//!   a file stops at the size the zip claims for it, so a "zip bomb" (a tiny
//!   file that unpacks to gigabytes it didn't admit to) is refused.
//! - Each file's checksum must match (the `zip` package checks it at the
//!   end of each file), so a damaged download is caught.
//! - No two entries may share bytes. A real zip tool never writes that, but
//!   a hand-made zip can point thousands of entries at one packed file, so a
//!   tiny upload unpacks into a huge site (the security review's list, issue #2): refused
//!   as damaged.

use std::collections::HashSet;
use std::io::{self, Read, Seek, Write};

use zip::result::ZipError;
use zip::{CompressionMethod, ZipArchive};

/// Longest path inside a site, in bytes.
pub const MAX_PATH_BYTES: usize = 400;
/// How much is read or written at a time while unpacking.
const PIECE: usize = 64 * 1024;

/// How much a zip may hold.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Entries in the zip, folders included.
    pub max_entries: usize,
}

/// One file from the zip, with its path inside the site (`css/site.css`),
/// held in memory. Only for tests; uploads use [`open`] and
/// [`Zip::unpack_into`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unzipped {
    pub path: String,
    pub data: Vec<u8>,
}

/// Why a zip was refused. Each one becomes a message for the admin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipRefused {
    /// Not a zip at all.
    NotAZip,
    /// A zip, but cut short or damaged.
    Damaged,
    /// Protected with a password.
    Locked,
    /// Packed with a method other than the usual one.
    UnusualPacking,
    /// A zip split over several files.
    UnusualLayout,
    TooManyFiles,
    /// A name that climbs out of the site or holds odd characters. Holds the
    /// name as written in the zip, for the message.
    BadName(String),
    /// Two files with the same path.
    SameNameTwice,
}

/// Why unpacking one file stopped.
#[derive(Debug)]
pub enum UnpackFailed {
    /// Something wrong with the zip.
    Refused(ZipRefused),
    /// Writing the unpacked file failed (a full disk, say).
    Storage(io::Error),
}

/// One file to unpack, from the zip's table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    /// Its path inside the site (`css/site.css`).
    pub path: String,
    /// Its size, unpacked, as the zip claims it.
    pub unpacked: u64,
    /// Its place in the zip.
    index: usize,
}

/// An opened zip whose table of contents passed Bottleship's checks.
pub struct Zip<R> {
    archive: ZipArchive<R>,
    entries: Vec<ZipEntry>,
}

impl<R> std::fmt::Debug for Zip<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zip")
            .field("entries", &self.entries)
            .finish()
    }
}

/// What the `zip` package's refusals mean for an admin.
fn refused(error: &ZipError) -> ZipRefused {
    match error {
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) | ZipError::InvalidPassword => {
            ZipRefused::Locked
        }
        ZipError::CompressionMethodNotSupported(_) => ZipRefused::UnusualPacking,
        ZipError::UnsupportedArchive(_) => ZipRefused::UnusualLayout,
        _ => ZipRefused::Damaged,
    }
}

/// Reads a zip's table of contents, checking every name, packing method and
/// size, without unpacking anything. Folders, shortcuts (symlinks) and the
/// clutter some computers add (`__MACOSX/`, `.DS_Store`) are left out. If
/// every file sits inside one shared folder and there's no `index.html` at
/// the top, that folder is removed from the paths, so zipping a folder "just
/// works".
pub fn open<R: Read + Seek>(file: R, limits: Limits) -> Result<Zip<R>, ZipRefused> {
    let mut archive = ZipArchive::new(file).map_err(|error| match error {
        // No table of contents at all: not a zip.
        ZipError::InvalidArchive(_) | ZipError::Io(_) => ZipRefused::NotAZip,
        other => refused(&other),
    })?;
    if archive.len() > limits.max_entries {
        return Err(ZipRefused::TooManyFiles);
    }
    // The package keeps one of two files with the same name; different
    // tools would pick different ones, so such a zip is turned away.
    if archive.has_duplicate_names() {
        return Err(ZipRefused::SameNameTwice);
    }
    let mut entries = Vec::new();
    // Where each entry sits in the zip, from its header to the end of its
    // packed data: [start, end).
    let mut spans: Vec<(u64, u64)> = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        // "Raw": the table of contents only, nothing unpacked.
        let file = archive
            .by_index_raw(index)
            .map_err(|error| refused(&error))?;
        let end = file
            .data_start()
            .and_then(|start| start.checked_add(file.compressed_size()))
            .ok_or(ZipRefused::Damaged)?;
        spans.push((file.header_start(), end));
        let name = file.name().map_err(|_| ZipRefused::Damaged)?.into_owned();
        if file.is_symlink() {
            continue;
        }
        let Some(path) = clean_path(&name)? else {
            continue;
        };
        if file.is_dir() {
            continue;
        }
        if file.encrypted() {
            return Err(ZipRefused::Locked);
        }
        if !matches!(
            file.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            return Err(ZipRefused::UnusualPacking);
        }
        entries.push(ZipEntry {
            path,
            unpacked: file.size(),
            index,
        });
    }
    spans.sort_unstable();
    if spans.windows(2).any(|pair| match pair {
        [(_, end), (next_start, _)] => next_start < end,
        _ => false,
    }) {
        return Err(ZipRefused::Damaged);
    }
    let mut seen = HashSet::new();
    for entry in &entries {
        if !seen.insert(entry.path.as_str()) {
            return Err(ZipRefused::SameNameTwice);
        }
    }
    strip_shared_folder(&mut entries);
    Ok(Zip { archive, entries })
}

impl<R: Read + Seek> Zip<R> {
    /// Keeps only the files inside `folder` (after any shared top folder was
    /// removed), as if that folder were the zip. `folder` is checked by the
    /// caller: plain names separated by `/`.
    pub fn keep_folder(&mut self, folder: &str) {
        let prefix = [folder.trim_matches('/'), "/"].concat();
        self.entries.retain(|entry| entry.path.starts_with(&prefix));
        for entry in &mut self.entries {
            if let Some(rest) = entry.path.strip_prefix(&prefix) {
                entry.path = rest.to_string();
            }
        }
    }

    /// The files to unpack, in the zip's order.
    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    /// Unpacks one entry into `out`, in pieces, stopping at the size the zip
    /// claimed for it. The checksum is checked at the end of the file.
    pub fn unpack_into<W: Write>(
        &mut self,
        entry: &ZipEntry,
        out: &mut W,
    ) -> Result<(), UnpackFailed> {
        let damaged = || UnpackFailed::Refused(ZipRefused::Damaged);
        let file = self
            .archive
            .by_index(entry.index)
            .map_err(|error| UnpackFailed::Refused(refused(&error)))?;
        // One byte more than claimed is let through, to tell "too big" from
        // "just fits"; reading up to it also reaches the end of the file,
        // where the checksum is checked.
        let mut limited = file.take(entry.unpacked.saturating_add(1));
        let mut piece = vec![0u8; PIECE];
        let mut written: u64 = 0;
        loop {
            let read = limited.read(&mut piece).map_err(|_| damaged())?;
            if read == 0 {
                break;
            }
            written = written.saturating_add(read as u64);
            if written > entry.unpacked {
                return Err(damaged());
            }
            out.write_all(piece.get(..read).ok_or_else(damaged)?)
                .map_err(UnpackFailed::Storage)?;
        }
        if written != entry.unpacked {
            return Err(damaged());
        }
        Ok(())
    }
}

/// Opens a zip held in memory and unpacks every file. For tests.
#[cfg(test)]
pub fn read(bytes: &[u8], limits: Limits) -> Result<Vec<Unzipped>, ZipRefused> {
    let mut zip = open(io::Cursor::new(bytes), limits)?;
    let entries = zip.entries().to_vec();
    entries
        .into_iter()
        .map(|entry| {
            let mut data = Vec::new();
            match zip.unpack_into(&entry, &mut data) {
                Ok(()) => Ok(Unzipped {
                    path: entry.path,
                    data,
                }),
                Err(UnpackFailed::Refused(reason)) => Err(reason),
                Err(UnpackFailed::Storage(_)) => Err(ZipRefused::Damaged),
            }
        })
        .collect()
}

/// The path a zip entry will have inside the site, or `None` for an entry
/// that is skipped (a folder, or computer clutter). Windows-style `\` is read
/// as `/`.
fn clean_path(name: &str) -> Result<Option<String>, ZipRefused> {
    let bad = || ZipRefused::BadName(name.to_string());
    let path = name.replace('\\', "/");
    if path.ends_with('/') {
        return Ok(None);
    }
    if path.len() > MAX_PATH_BYTES || path.starts_with('/') || path.chars().any(char::is_control) {
        return Err(bad());
    }
    let parts: Vec<&str> = path.split('/').collect();
    // `..` climbs out; `.` and empty parts (`a//b`) have no business in a
    // site; `:` is how Windows names a drive (`C:`).
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == ".." || part.contains(':'))
    {
        return Err(bad());
    }
    let clutter = parts.first() == Some(&"__MACOSX")
        || matches!(
            parts.last(),
            Some(&(".DS_Store" | "Thumbs.db" | "desktop.ini"))
        );
    if clutter {
        return Ok(None);
    }
    Ok(Some(path))
}

/// Removes one folder that every file shares, when there's no `index.html`
/// at the top (someone zipped the folder rather than what was in it).
fn strip_shared_folder(entries: &mut [ZipEntry]) {
    if entries.iter().any(|entry| entry.path == "index.html") {
        return;
    }
    let Some((top, _)) = entries.first().and_then(|entry| entry.path.split_once('/')) else {
        return;
    };
    let prefix = format!("{top}/");
    if !entries.iter().all(|entry| entry.path.starts_with(&prefix)) {
        return;
    }
    for entry in entries.iter_mut() {
        if let Some(rest) = entry.path.strip_prefix(&prefix) {
            entry.path = rest.to_string();
        }
    }
}

/// A tiny zip writer, for tests here and in the rest of Bottleship. Hand-written
/// on purpose: it makes the broken and hostile zips (false sizes, password
/// flags, odd packing) that a proper zip writer refuses to make, to prove
/// they are turned away. Never part of Bottleship itself.
#[cfg(test)]
pub(crate) mod testing {
    /// The standard zip checksum.
    fn crc32(data: &[u8]) -> u32 {
        crc32fast::hash(data)
    }

    /// Packed the usual way ("deflate").
    fn deflate(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).unwrap_or_default();
        encoder.finish().unwrap_or_default()
    }

    pub struct Item<'a> {
        pub name: &'a str,
        pub data: &'a [u8],
        pub deflate: bool,
        /// Bit 0 marks it password-protected.
        pub flags: u16,
        /// Overrides the size the zip claims for the unpacked file.
        pub claimed_size: Option<u32>,
        pub method: Option<u16>,
    }

    impl<'a> Item<'a> {
        pub fn new(name: &'a str, data: &'a [u8]) -> Self {
            Self {
                name,
                data,
                deflate: true,
                flags: 0,
                claimed_size: None,
                method: None,
            }
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "test zips are small")]
    pub fn zip(items: &[Item<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for item in items {
            let packed = if item.deflate {
                deflate(item.data)
            } else {
                item.data.to_vec()
            };
            let method = item.method.unwrap_or(if item.deflate { 8 } else { 0 });
            let size = item.claimed_size.unwrap_or(item.data.len() as u32);
            let crc = crc32(item.data);
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&item.flags.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&(item.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(item.name.as_bytes());
            out.extend_from_slice(&packed);

            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&item.flags.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&(item.name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&[0; 2]);
            central.extend_from_slice(&[0; 2]);
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(item.name.as_bytes());
        }
        let directory_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(items.len() as u16).to_le_bytes());
        out.extend_from_slice(&(items.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&directory_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    /// The same files in the zip64 layout: every size and offset written as
    /// all ones with the real value in the zip64 extra field, and the zip64
    /// end records (what tools write past 4 GB or 65,535 files).
    #[expect(clippy::cast_possible_truncation, reason = "test zips are small")]
    pub fn zip64(items: &[Item<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for item in items {
            let packed = if item.deflate {
                deflate(item.data)
            } else {
                item.data.to_vec()
            };
            let method: u16 = if item.deflate { 8 } else { 0 };
            let crc = crc32(item.data);
            let offset = out.len() as u64;
            let mut extra = Vec::new();
            extra.extend_from_slice(&1u16.to_le_bytes());
            extra.extend_from_slice(&24u16.to_le_bytes());
            extra.extend_from_slice(&(item.data.len() as u64).to_le_bytes());
            extra.extend_from_slice(&(packed.len() as u64).to_le_bytes());
            extra.extend_from_slice(&offset.to_le_bytes());

            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&45u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&u32::MAX.to_le_bytes());
            out.extend_from_slice(&u32::MAX.to_le_bytes());
            out.extend_from_slice(&(item.name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(item.name.as_bytes());
            out.extend_from_slice(&packed);

            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&45u16.to_le_bytes());
            central.extend_from_slice(&45u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&u32::MAX.to_le_bytes());
            central.extend_from_slice(&u32::MAX.to_le_bytes());
            central.extend_from_slice(&(item.name.len() as u16).to_le_bytes());
            central.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 2]);
            central.extend_from_slice(&[0; 2]);
            central.extend_from_slice(&[0; 2]);
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&u32::MAX.to_le_bytes());
            central.extend_from_slice(item.name.as_bytes());
            central.extend_from_slice(&extra);
        }
        let directory_offset = out.len() as u64;
        out.extend_from_slice(&central);
        let record_offset = out.len() as u64;
        let count = items.len() as u64;
        out.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&45u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(central.len() as u64).to_le_bytes());
        out.extend_from_slice(&directory_offset.to_le_bytes());
        out.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&record_offset.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&u16::MAX.to_le_bytes());
        out.extend_from_slice(&u16::MAX.to_le_bytes());
        out.extend_from_slice(&u32::MAX.to_le_bytes());
        out.extend_from_slice(&u32::MAX.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::testing::{Item, zip};
    use super::*;

    const LIMITS: Limits = Limits { max_entries: 100 };

    fn paths(files: &[Unzipped]) -> Vec<&str> {
        files.iter().map(|file| file.path.as_str()).collect()
    }

    #[test]
    fn packed_and_plain_files_come_out_as_they_went_in() {
        let page = b"<h1>Hello</h1>".repeat(50);
        let bytes = zip(&[
            Item::new("index.html", &page),
            Item {
                deflate: false,
                ..Item::new("css/site.css", b"body { color: red }")
            },
            Item::new("images/", b""),
        ]);
        let files = read(&bytes, LIMITS).unwrap();
        assert_eq!(paths(&files), ["index.html", "css/site.css"]);
        assert_eq!(files[0].data, page);
        assert_eq!(files[1].data, b"body { color: red }");
    }

    #[test]
    fn a_zipped_folder_loses_its_outer_folder() {
        let bytes = zip(&[
            Item::new("my-site/index.html", b"hi"),
            Item::new("my-site/about/index.html", b"about"),
        ]);
        let files = read(&bytes, LIMITS).unwrap();
        assert_eq!(paths(&files), ["index.html", "about/index.html"]);

        // Not when there's already an index.html at the top, or the files
        // don't all share it.
        let bytes = zip(&[
            Item::new("a/index.html", b"a"),
            Item::new("b/index.html", b"b"),
        ]);
        assert_eq!(
            paths(&read(&bytes, LIMITS).unwrap()),
            ["a/index.html", "b/index.html"]
        );
    }

    #[test]
    fn mac_and_windows_clutter_is_left_out() {
        let bytes = zip(&[
            Item::new("index.html", b"hi"),
            Item::new("__MACOSX/._index.html", b"junk"),
            Item::new(".DS_Store", b"junk"),
            Item::new("img/Thumbs.db", b"junk"),
        ]);
        assert_eq!(paths(&read(&bytes, LIMITS).unwrap()), ["index.html"]);
    }

    #[test]
    fn names_that_climb_out_or_hide_things_refuse_the_whole_zip() {
        for name in [
            "../outside.html",
            "a/../../outside.html",
            "/etc/passwd",
            "..\\outside.html",
            "C:/windows.html",
            "a//b.html",
            "./index.html",
            "line\nbreak.html",
        ] {
            let bytes = zip(&[Item::new("index.html", b"hi"), Item::new(name, b"x")]);
            assert_eq!(
                read(&bytes, LIMITS),
                Err(ZipRefused::BadName(name.to_string())),
                "{name:?}"
            );
        }
    }

    #[test]
    fn locked_and_unusual_zips_are_refused() {
        let locked = zip(&[Item {
            flags: 1,
            ..Item::new("index.html", b"hi")
        }]);
        assert_eq!(read(&locked, LIMITS), Err(ZipRefused::Locked));

        let bzip = zip(&[Item {
            method: Some(12),
            ..Item::new("index.html", b"hi")
        }]);
        assert_eq!(read(&bzip, LIMITS), Err(ZipRefused::UnusualPacking));

        assert_eq!(
            read(b"<html>not a zip</html>", LIMITS),
            Err(ZipRefused::NotAZip)
        );
        assert_eq!(read(b"", LIMITS), Err(ZipRefused::NotAZip));
    }

    #[test]
    fn a_zip_bomb_stops_at_the_size_it_claimed() {
        // Lies about its size: unpacking stops at the claimed size, so a tiny
        // file can't unpack to gigabytes it didn't admit to.
        let big = vec![0u8; 2_000_000];
        let bytes = zip(&[Item {
            claimed_size: Some(10),
            ..Item::new("index.html", &big)
        }]);
        assert!(bytes.len() < 10_000, "zeros pack very small");
        assert_eq!(read(&bytes, LIMITS), Err(ZipRefused::Damaged));

        // Claims less than it really holds, stored without packing: the same.
        let bytes = zip(&[Item {
            deflate: false,
            claimed_size: Some(3),
            ..Item::new("index.html", b"hello")
        }]);
        assert_eq!(read(&bytes, LIMITS), Err(ZipRefused::Damaged));
    }

    #[test]
    fn a_big_file_is_unpacked_in_pieces_and_comes_out_whole() {
        // Several pieces' worth, packed and plain.
        let page: Vec<u8> = (0..1_000_000u32).map(|n| (n % 251) as u8).collect();
        let bytes = zip(&[
            Item::new("index.html", &page),
            Item {
                deflate: false,
                ..Item::new("video.mp4", &page)
            },
        ]);
        let files = read(&bytes, LIMITS).unwrap();
        assert_eq!(files[0].data, page);
        assert_eq!(files[1].data, page);
    }

    #[test]
    fn the_extra_large_zip64_layout_is_read() {
        let bytes = super::testing::zip64(&[
            Item::new("index.html", b"<h1>Big</h1>"),
            Item {
                deflate: false,
                ..Item::new("css/site.css", b"body {}")
            },
        ]);
        let files = read(&bytes, LIMITS).unwrap();
        assert_eq!(paths(&files), ["index.html", "css/site.css"]);
        assert_eq!(files[0].data, b"<h1>Big</h1>");
        assert_eq!(files[1].data, b"body {}");
    }

    #[test]
    fn no_cut_short_or_scrambled_zip64_makes_the_reader_panic() {
        let bytes = super::testing::zip64(&[Item::new("index.html", b"<h1>Hello</h1>")]);
        for len in 0..bytes.len() {
            let _ = read(&bytes[..len], LIMITS);
        }
        for at in 0..bytes.len() {
            for value in [0x00, 0xFF, 0x7F] {
                let mut changed = bytes.clone();
                changed[at] = value;
                let _ = read(&changed, LIMITS);
            }
        }
    }

    /// The offset field of the `n`th entry in the zip's table of contents.
    fn central_offset_field(bytes: &[u8], n: usize) -> usize {
        let at = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, four)| *four == [0x50, 0x4b, 0x01, 0x02])
            .nth(n)
            .map(|(at, _)| at)
            .unwrap();
        at + 42
    }

    #[test]
    fn entries_that_share_bytes_are_refused() {
        // Two names in the table of contents, both pointing at one packed
        // file: what a hand-made "overlapping" zip bomb does.
        let mut bytes = zip(&[
            Item::new("index.html", b"<p>hi"),
            Item::new("other.html", b"x"),
        ]);
        let field = central_offset_field(&bytes, 1);
        bytes[field..field + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(read(&bytes, LIMITS), Err(ZipRefused::Damaged));

        // The same zip as written is fine.
        let bytes = zip(&[
            Item::new("index.html", b"<p>hi"),
            Item::new("other.html", b"x"),
        ]);
        assert_eq!(
            paths(&read(&bytes, LIMITS).unwrap()),
            ["index.html", "other.html"]
        );
    }

    #[test]
    fn too_many_files_or_the_same_name_twice_is_refused() {
        let names: Vec<String> = (0..101).map(|n| format!("{n}.html")).collect();
        let items: Vec<Item<'_>> = names.iter().map(|name| Item::new(name, b"x")).collect();
        assert_eq!(read(&zip(&items), LIMITS), Err(ZipRefused::TooManyFiles));

        let bytes = zip(&[Item::new("index.html", b"a"), Item::new("index.html", b"b")]);
        assert_eq!(read(&bytes, LIMITS), Err(ZipRefused::SameNameTwice));

        // Different in the zip, the same path in the site.
        let bytes = zip(&[
            Item::new("index.html", b"a"),
            Item::new("css\\site.css", b"b"),
            Item::new("css/site.css", b"c"),
        ]);
        assert_eq!(read(&bytes, LIMITS), Err(ZipRefused::SameNameTwice));
    }

    #[test]
    fn a_damaged_file_is_caught_by_its_checksum() {
        let mut bytes = zip(&[Item {
            deflate: false,
            ..Item::new("index.html", b"hello there")
        }]);
        let at = bytes.windows(5).position(|w| w == b"hello").unwrap();
        bytes[at] = b'j';
        assert_eq!(read(&bytes, LIMITS), Err(ZipRefused::Damaged));
    }

    #[test]
    fn no_cut_short_or_scrambled_zip_makes_the_reader_panic() {
        let bytes = zip(&[
            Item::new("index.html", b"<h1>Hello</h1>"),
            Item::new("css/site.css", b"body {}"),
        ]);
        for len in 0..bytes.len() {
            let _ = read(&bytes[..len], LIMITS);
        }
        for at in 0..bytes.len() {
            for value in [0x00, 0xFF, 0x7F] {
                let mut changed = bytes.clone();
                changed[at] = value;
                let _ = read(&changed, LIMITS);
            }
        }
    }
}
