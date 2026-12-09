//! The plugin library that comes inside Bottleship (#426, 2026-12-04:
//! "lets just add the library to the container").
//!
//! Every plugin under `library/` is built into the program. Settings ->
//! Plugins -> Library lists them, and "Get" makes the plugin's zip from
//! these files and shows the usual "This plugin wants to..." page: nothing
//! runs until an admin approves its permissions. They are trusted like the
//! rest of Bottleship, so no signature is needed, and Bottleship never
//! contacts another server for plugins. Fixes ship with Bottleship's
//! releases. The signed online library ([`super::Library`]) stays in the
//! code, unused, so it can come back later.

use std::io::Write;

/// One built-in plugin: its key and its files as `(path, bytes)`.
pub struct BuiltIn {
    pub key: &'static str,
    pub files: &'static [(&'static str, &'static [u8])],
}

/// Every plugin in `library/`, in the order listed. A unit test checks the
/// folder and this list agree.
pub const PLUGINS: &[BuiltIn] = &[
    BuiltIn {
        key: "adguardhome",
        files: &[
            (
                "plugin.json",
                include_bytes!("../../library/adguardhome/plugin.json"),
            ),
            (
                "integrations/adguardhome.json",
                include_bytes!("../../library/adguardhome/integrations/adguardhome.json"),
            ),
        ],
    },
    BuiltIn {
        key: "bazarr",
        files: &[
            (
                "plugin.json",
                include_bytes!("../../library/bazarr/plugin.json"),
            ),
            (
                "integrations/bazarr.json",
                include_bytes!("../../library/bazarr/integrations/bazarr.json"),
            ),
        ],
    },
    BuiltIn {
        key: "evershop",
        files: &[
            (
                "plugin.json",
                include_bytes!("../../library/evershop/plugin.json"),
            ),
            (
                "integrations/evershop.json",
                include_bytes!("../../library/evershop/integrations/evershop.json"),
            ),
        ],
    },
    BuiltIn {
        key: "goals",
        files: &[
            (
                "plugin.json",
                include_bytes!("../../library/goals/plugin.json"),
            ),
            ("style.css", include_bytes!("../../library/goals/style.css")),
            (
                "collections/goal.json",
                include_bytes!("../../library/goals/collections/goal.json"),
            ),
        ],
    },
    BuiltIn {
        key: "transmission",
        files: &[
            (
                "plugin.json",
                include_bytes!("../../library/transmission/plugin.json"),
            ),
            (
                "integrations/transmission.json",
                include_bytes!("../../library/transmission/integrations/transmission.json"),
            ),
        ],
    },
];

/// The built-in plugin with this key.
pub fn find(key: &str) -> Option<&'static BuiltIn> {
    PLUGINS.iter().find(|plugin| plugin.key == key)
}

/// The plugin's zip, made from its built-in files, ready for the same
/// checks as an upload.
pub fn zip_of(plugin: &BuiltIn) -> std::io::Result<Vec<u8>> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (path, bytes) in plugin.files {
        writer
            .start_file(*path, options)
            .map_err(std::io::Error::other)?;
        writer.write_all(bytes)?;
    }
    let cursor = writer.finish().map_err(std::io::Error::other)?;
    Ok(cursor.into_inner())
}

/// Each built-in plugin's manifest, for the Library list. One that won't
/// read (a mistake in `library/`, caught by the tests) is left out.
pub fn manifests() -> Vec<crate::plugins::Manifest> {
    PLUGINS
        .iter()
        .filter_map(|plugin| {
            crate::plugins::read_files(plugin.files)
                .ok()
                .map(|read| read.manifest)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn every_plugin_folder_is_built_in_whole_and_reads() {
        let top = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("library");
        let mut folders: Vec<String> = std::fs::read_dir(&top)
            .unwrap()
            .filter_map(|entry| {
                let entry = entry.unwrap();
                entry
                    .file_type()
                    .unwrap()
                    .is_dir()
                    .then(|| entry.file_name().to_string_lossy().into_owned())
            })
            .collect();
        folders.sort();
        let listed: Vec<&str> = PLUGINS.iter().map(|plugin| plugin.key).collect();
        assert_eq!(folders, listed, "library/ and PLUGINS must agree");
        for plugin in PLUGINS {
            // Every file in the folder is built in.
            let mut on_disk = Vec::new();
            let mut stack = vec![top.join(plugin.key)];
            while let Some(folder) = stack.pop() {
                for entry in std::fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        stack.push(path);
                    } else {
                        on_disk.push(
                            path.strip_prefix(top.join(plugin.key))
                                .unwrap()
                                .to_string_lossy()
                                .replace('\\', "/"),
                        );
                    }
                }
            }
            on_disk.sort();
            let mut built: Vec<String> = plugin
                .files
                .iter()
                .map(|(path, _)| path.to_string())
                .collect();
            built.sort();
            assert_eq!(on_disk, built, "{}", plugin.key);
            // It reads, from the zip, as the plugin it says it is.
            let read = crate::plugins::read(&zip_of(plugin).unwrap()).unwrap();
            assert_eq!(read.manifest.key, plugin.key);
        }
        assert_eq!(manifests().len(), PLUGINS.len());
    }
}
