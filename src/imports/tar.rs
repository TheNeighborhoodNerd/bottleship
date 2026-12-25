//! The little of a tar file the imports need: an entry's size and path, and
//! the one file of a copy. Nothing is unpacked by name, so no path in a file
//! from elsewhere can lead out of a folder.

use std::io::{Read, Write};

/// A tar file comes in blocks of this many bytes.
pub(super) const BLOCK: usize = 512;

/// Writes the archive's first plain file to `out`; its size, or `None` when
/// there is none (a folder, a link) or the archive is damaged.
pub(super) fn first_file(mut tar: impl Read, out: &mut impl Write) -> std::io::Result<Option<u64>> {
    let mut block = [0u8; BLOCK];
    while tar.read_exact(&mut block).is_ok() {
        let Some(size) = size(&block) else {
            return Ok(None);
        };
        if path(&block).is_some() {
            let copied = std::io::copy(&mut (&mut tar).take(size), out)?;
            return Ok((copied == size).then_some(size));
        }
        // The long form of a name, before the file itself.
        let padded = size.div_ceil(BLOCK as u64) * BLOCK as u64;
        std::io::copy(&mut (&mut tar).take(padded), &mut std::io::sink())?;
    }
    Ok(None)
}

/// The size of a tar entry: octal digits, or (for a file of 8 GB and up) a
/// form no import needs, which is refused.
pub(super) fn size(block: &[u8; BLOCK]) -> Option<u64> {
    if block.get(257..262) != Some(b"ustar".as_slice()) {
        return None;
    }
    let digits = std::str::from_utf8(block.get(124..136)?).ok()?;
    u64::from_str_radix(digits.trim_matches(['\0', ' ']), 8).ok()
}

/// A plain file's path (`prefix/name`); `None` for folders and links.
pub(super) fn path(block: &[u8; BLOCK]) -> Option<String> {
    if !matches!(block.get(156), Some(b'0' | 0)) {
        return None;
    }
    let text = |from: usize, to: usize| {
        let field = block.get(from..to)?;
        let end = field.iter().position(|byte| *byte == 0);
        std::str::from_utf8(field.get(..end.unwrap_or(field.len()))?).ok()
    };
    let (name, prefix) = (text(0, 100)?, text(345, 500)?);
    Some(if prefix.is_empty() {
        name.to_owned()
    } else {
        [prefix, "/", name].concat()
    })
}
