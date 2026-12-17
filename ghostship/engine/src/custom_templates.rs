//! An admin's own app templates as files in the data folder (C5 Task 14):
//! `templates/<key>.json`, owner-only, written whole (a new file, then
//! renamed over the old one), at most [`MAX_TEMPLATES`].

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use ghostship_proto::custom_templates::{
    FOLDER, MAX_TEMPLATE_BYTES, MAX_TEMPLATES, TemplateSummary, key_ok, summary_from,
};

fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

fn file(data: &Path, key: &str) -> Result<PathBuf, String> {
    if !key_ok(key) {
        return Err("that isn't a template's name".to_string());
    }
    Ok(folder(data).join(format!("{key}.json")))
}

/// Every template file that reads as one, by name.
pub fn list(data: &Path) -> Vec<TemplateSummary> {
    let Ok(entries) = std::fs::read_dir(folder(data)) else {
        return Vec::new();
    };
    let mut listed: Vec<TemplateSummary> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let key = name.strip_suffix(".json")?;
            let meta = entry.metadata().ok()?;
            if !key_ok(key) || !meta.is_file() || meta.len() > MAX_TEMPLATE_BYTES as u64 {
                return None;
            }
            summary_from(key, &std::fs::read_to_string(entry.path()).ok()?)
        })
        .collect();
    listed.sort_by_key(|a| a.name.to_lowercase());
    listed.truncate(MAX_TEMPLATES);
    listed
}

pub fn read(data: &Path, key: &str) -> Result<String, String> {
    let path = file(data, key)?;
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|_| "there's no template of that name here".to_string())?;
    if !meta.is_file() || meta.len() > MAX_TEMPLATE_BYTES as u64 {
        return Err("that template can't be read".to_string());
    }
    std::fs::read_to_string(&path).map_err(|error| format!("can't read the template: {error}"))
}

pub fn write(data: &Path, key: &str, text: &str) -> Result<String, String> {
    let path = file(data, key)?;
    if text.len() > MAX_TEMPLATE_BYTES || summary_from(key, text).is_none() {
        return Err("that isn't a template".to_string());
    }
    let dir = folder(data);
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("can't make the templates folder: {error}"))?;
    if !path.exists() && list(data).len() >= MAX_TEMPLATES {
        return Err(format!(
            "this machine keeps {MAX_TEMPLATES} templates at most: remove one first"
        ));
    }
    let fresh = dir.join(format!(".{key}.json.new"));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&fresh)
        .and_then(|mut out| {
            out.write_all(text.as_bytes())?;
            out.sync_all()
        })
        .and_then(|()| std::fs::rename(&fresh, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("can't save the template: {error}"));
    }
    Ok(format!("saved the template {key}"))
}

pub fn remove(data: &Path, key: &str) -> Result<String, String> {
    let path = file(data, key)?;
    std::fs::remove_file(&path).map_err(|_| "there's no template of that name here".to_string())?;
    Ok(format!("removed the template {key}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn text(key: &str) -> String {
        serde_json::json!({"format": 1, "key": key, "name": "Mine", "description": "", "category": "Mine", "fields": []}).to_string()
    }

    #[test]
    fn custom_templates_live_on_the_machine() {
        let place = tempfile::tempdir().unwrap();
        let data = place.path();
        assert!(list(data).is_empty());
        write(data, "my-app", &text("my-app")).unwrap();
        // A file of its own in the machine's data folder, owner only.
        let path = data.join("templates/my-app.json");
        let mode = std::fs::metadata(&path).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o600
        );
        assert_eq!(list(data).len(), 1);
        assert_eq!(read(data, "my-app").unwrap(), text("my-app"));
        assert!(write(data, "../evil", &text("../evil")).is_err());
        assert!(write(data, "other", &text("my-app")).is_err());
        remove(data, "my-app").unwrap();
        assert!(list(data).is_empty());
        assert!(read(data, "my-app").is_err());
    }
}
