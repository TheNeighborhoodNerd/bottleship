//! App templates (containers C4, spec section 10, plan Task 13): a quadlet
//! stack and/or a compose file with fill-in fields, shipped in the image as
//! `templates/<key>.json`, never fetched online. Values are checked, then
//! put in: in quadlet text `%` becomes `%%` (systemd specifiers); in
//! compose text each value is a double-quoted YAML string with `$` as `$$`
//! (so compose never reads it as a variable).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use ghostship_proto::stacks::files::is_system_folder;
use ghostship_proto::stacks::powers::{Limits, bind_ok};
use ghostship_proto::stacks::{Engine, StackFile, StackKind};
use serde::Deserialize;

/// The template files, built in.
pub const BUILT_IN: [(&str, &str); 10] = [
    (
        "adguardhome",
        include_str!("../../templates/adguardhome.json"),
    ),
    (
        "audiobookshelf",
        include_str!("../../templates/audiobookshelf.json"),
    ),
    (
        "homeassistant",
        include_str!("../../templates/homeassistant.json"),
    ),
    ("jellyfin", include_str!("../../templates/jellyfin.json")),
    (
        "paperless-ngx",
        include_str!("../../templates/paperless-ngx.json"),
    ),
    ("prowlarr", include_str!("../../templates/prowlarr.json")),
    (
        "qbittorrent",
        include_str!("../../templates/qbittorrent.json"),
    ),
    ("radarr", include_str!("../../templates/radarr.json")),
    ("sonarr", include_str!("../../templates/sonarr.json")),
    (
        "vaultwarden",
        include_str!("../../templates/vaultwarden.json"),
    ),
];

/// A made password's length.
pub const MADE_PASSWORD_CHARS: usize = 24;
/// The longest a text value may be.
pub const MOST_VALUE_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Port,
    Folder,
    Timezone,
    Password,
    Choice,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub help: Option<String>,
    pub kind: FieldKind,
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub format: u32,
    pub key: String,
    pub name: String,
    pub description: String,
    pub category: String,
    #[serde(default)]
    pub integration: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    pub fields: Vec<Field>,
    #[serde(default)]
    pub quadlet: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub compose: Option<String>,
}

impl Template {
    /// The form this engine needs, when the template has it.
    pub fn kind_for(&self, engine: Engine) -> Option<StackKind> {
        match engine {
            Engine::Podman if self.quadlet.is_some() => Some(StackKind::Quadlet),
            Engine::Docker if self.compose.is_some() => Some(StackKind::Compose),
            _ => None,
        }
    }
}

/// Every built-in template that parses, in name order. A bad file is left
/// out (the tests fail on it; the start never does).
pub fn all() -> &'static [Template] {
    static ALL: OnceLock<Vec<Template>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<Template> = BUILT_IN
            .iter()
            .filter_map(|(_, text)| serde_json::from_str::<Template>(text).ok())
            .filter(|template| template.format == 1)
            .collect();
        all.sort_by_key(|template| template.name.to_lowercase());
        all
    })
}

pub fn find(key: &str) -> Option<&'static Template> {
    all().iter().find(|template| template.key == key)
}

/// Templates matching a search (name, description, category) and a category.
pub fn matching(search: &str, category: &str) -> Vec<&'static Template> {
    let search = search.trim().to_lowercase();
    all()
        .iter()
        .filter(|template| category.is_empty() || template.category == category)
        .filter(|template| {
            search.is_empty()
                || [&template.name, &template.description, &template.category]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&search))
        })
        .collect()
}

/// Categories, sorted, once each.
pub fn categories() -> Vec<&'static str> {
    let mut found: Vec<&'static str> = all().iter().map(|t| t.category.as_str()).collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// A template filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    pub files: Vec<StackFile>,
    pub kind: StackKind,
    /// Labels of the password fields Bottleship filled.
    pub made_passwords: Vec<String>,
}

/// Whether a value suits its field; the value as it is used.
pub fn checked(field: &Field, value: &str) -> Option<String> {
    let value = value.trim();
    if value.chars().count() > MOST_VALUE_CHARS || value.chars().any(char::is_control) {
        return None;
    }
    let ok = match field.kind {
        FieldKind::Text => !value.is_empty() || !field.required,
        FieldKind::Port => {
            value
                .parse::<u32>()
                .is_ok_and(|port| (1..=65535).contains(&port))
                && value.chars().all(|c| c.is_ascii_digit())
        }
        FieldKind::Folder => folder_ok(value),
        FieldKind::Timezone => jiff::tz::TimeZone::get(value).is_ok() && !value.is_empty(),
        FieldKind::Password => {
            value.chars().count() >= 8 && !value.chars().any(char::is_whitespace)
        }
        FieldKind::Choice => field.options.iter().any(|option| option == value),
    };
    ok.then(|| value.to_string())
}

/// An absolute folder of the machine: no `..`, not a system folder or one
/// inside the system's own, nothing that would break a `Volume=` line.
pub fn folder_ok(path: &str) -> bool {
    const INSIDE: [&str; 8] = [
        "/etc", "/usr", "/boot", "/proc", "/sys", "/dev", "/run", "/root",
    ];
    path.starts_with('/')
        && !path.split('/').any(|part| part == ".." || part == ".")
        && !path.contains([':', ',', '"', '\'', '\\', '$', '%', '{', '}'])
        && !path.chars().any(char::is_whitespace)
        && !is_system_folder(path)
        && !INSIDE
            .iter()
            .any(|top| path == *top || path.starts_with(&format!("{top}/")))
}

/// In quadlet text: systemd specifiers kept as text.
fn quadlet_value(value: &str) -> String {
    value.replace('%', "%%")
}

/// In compose text: a double-quoted YAML string.
fn compose_value(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for c in value.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '$' => quoted.push_str("$$"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// What the machine adds itself: `wanted_by`, the SELinux labels, `stack`,
/// and the user numbers LinuxServer images take.
fn built_in_fills(rootless: bool, selinux: bool, stack: &str) -> BTreeMap<&'static str, String> {
    let pick = |on: &str, off: &str| {
        if selinux {
            on.to_string()
        } else {
            off.to_string()
        }
    };
    // Rootless, the container's root is your own account; rootful, the
    // first ordinary account.
    let user = if rootless { "0" } else { "1000" };
    BTreeMap::from([
        (
            "wanted_by",
            if rootless {
                "default.target"
            } else {
                "multi-user.target"
            }
            .to_string(),
        ),
        ("selinux_z", pick(",Z", "")),
        ("label_private", pick(":Z", "")),
        ("label_shared", pick(":z", "")),
        ("ro_shared", pick(":ro,z", ":ro")),
        ("stack", stack.to_string()),
        ("puid", user.to_string()),
        ("pgid", user.to_string()),
    ])
}

fn fill(
    text: &str,
    values: &BTreeMap<String, String>,
    built: &BTreeMap<&str, String>,
    compose: bool,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        if let Some(value) = values.get(name) {
            out.push_str(&if compose {
                compose_value(value)
            } else {
                quadlet_value(value)
            });
        } else if let Some(value) = built.get(name) {
            // Built-in fills are plain words of Bottleship's own.
            if compose && matches!(name, "stack" | "puid" | "pgid") {
                out.push_str(&compose_value(value));
            } else {
                out.push_str(value);
            }
        } else {
            // Unknown: left as it is, so the tests see it.
            out.push_str("{{");
            out.push_str(name);
            out.push_str("}}");
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// Fills a template in for one machine. `values` are what the admin typed
/// (an empty password field is made here). A folder must also be one the
/// machine lets stacks mount (`limits`: its bind roots, or `stack_powers`).
/// The labels of the fields that failed, when any did.
pub fn render(
    template: &Template,
    engine: Engine,
    rootless: bool,
    selinux: bool,
    stack: &str,
    values: &BTreeMap<String, String>,
    limits: &Limits,
) -> Result<Rendered, Vec<String>> {
    let Some(kind) = template.kind_for(engine) else {
        return Err(vec![template.name.clone()]);
    };
    let mut filled: BTreeMap<String, String> = BTreeMap::new();
    let mut failed = Vec::new();
    let mut made_passwords = Vec::new();
    for field in &template.fields {
        let typed = values
            .get(&field.key)
            .map(String::as_str)
            .unwrap_or("")
            .trim();
        if typed.is_empty() && field.kind == FieldKind::Password {
            match crate::auth::random_password(MADE_PASSWORD_CHARS) {
                Ok(made) => {
                    filled.insert(field.key.clone(), made);
                    made_passwords.push(field.label.clone());
                }
                Err(_) => failed.push(field.label.clone()),
            }
            continue;
        }
        let typed = if typed.is_empty() {
            field.default.as_deref().unwrap_or("")
        } else {
            typed
        };
        if typed.is_empty() && !field.required {
            filled.insert(field.key.clone(), String::new());
            continue;
        }
        match checked(field, typed)
            .filter(|value| field.kind != FieldKind::Folder || bind_ok(value, limits))
        {
            Some(value) => {
                filled.insert(field.key.clone(), value);
            }
            None => failed.push(field.label.clone()),
        }
    }
    if !failed.is_empty() {
        return Err(failed);
    }
    let built = built_in_fills(rootless, selinux, stack);
    let files = match kind {
        StackKind::Quadlet => template
            .quadlet
            .iter()
            .flatten()
            .map(|(name, text)| StackFile {
                name: name.clone(),
                text: fill(text, &filled, &built, false),
            })
            .collect(),
        StackKind::Compose => vec![StackFile {
            name: "compose.yaml".to_string(),
            text: fill(
                template.compose.as_deref().unwrap_or(""),
                &filled,
                &built,
                true,
            ),
        }],
    };
    Ok(Rendered {
        files,
        kind,
        made_passwords,
    })
}

/// The values a form starts with: each field's default, the time zone of
/// Bottleship when a time zone field has none.
pub fn starting_values(template: &Template, zone: Option<&str>) -> BTreeMap<String, String> {
    template
        .fields
        .iter()
        .map(|field| {
            let value = match (&field.default, field.kind) {
                (Some(default), _) => default.clone(),
                (None, FieldKind::Timezone) => zone.unwrap_or("UTC").to_string(),
                (None, _) => String::new(),
            };
            (field.key.clone(), value)
        })
        .collect()
}

/// An admin's own template from its file on a machine (C5 Task 14),
/// checked as strictly as the built-in ones: format 1, its file's key
/// (never a built-in one's), plain field keys once each, choices with
/// options, and a quadlet set of stack files or a compose text.
pub fn parse_custom(key: &str, text: &str) -> Result<Template, &'static str> {
    use ghostship_proto::custom_templates::{MAX_TEMPLATE_BYTES, key_ok};
    if !key_ok(key) || BUILT_IN.iter().any(|(built, _)| *built == key) {
        return Err(super::words::TEMPLATE_BAD_KEY);
    }
    if text.len() > MAX_TEMPLATE_BYTES {
        return Err(super::words::TEMPLATE_TOO_BIG);
    }
    let template: Template =
        serde_json::from_str(text).map_err(|_| super::words::TEMPLATE_NOT_ONE)?;
    if template.format != 1 || template.key != key || template.name.trim().is_empty() {
        return Err(super::words::TEMPLATE_NOT_ONE);
    }
    let mut keys = std::collections::BTreeSet::new();
    for field in &template.fields {
        let plain = !field.key.is_empty()
            && field.key.len() <= 40
            && field
                .key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        let reserved = built_in_fills(false, false, "").contains_key(field.key.as_str());
        if !plain || reserved || !keys.insert(field.key.clone()) {
            return Err(super::words::TEMPLATE_BAD_FIELD);
        }
        if field.kind == FieldKind::Choice && field.options.is_empty() {
            return Err(super::words::TEMPLATE_BAD_FIELD);
        }
    }
    let quadlet_ok = template.quadlet.as_ref().is_some_and(|files| {
        !files.is_empty()
            && files.keys().all(|name| {
                ghostship_proto::stacks::files::file_kind(name)
                    .is_some_and(|kind| kind != "compose" && kind != "env")
            })
    });
    let compose_ok = template
        .compose
        .as_ref()
        .is_some_and(|text| !text.trim().is_empty());
    if !quadlet_ok && !compose_ok {
        return Err(super::words::TEMPLATE_NO_FILES);
    }
    Ok(template)
}

/// A template made from a stack's files (C5 Task 14): `.env` files left
/// out, and each secret [`super::secrets`] recognises made a password
/// field (filled when the template is used, made if left empty). Best
/// effort: the page asks the admin to check the files. A Kubernetes
/// Secret file is refused.
pub fn from_stack(
    key: &str,
    name: &str,
    kind: StackKind,
    files: &[StackFile],
) -> Result<Template, &'static str> {
    let wanted: Vec<StackFile> = files
        .iter()
        .filter(|file| {
            let compose = ghostship_proto::stacks::files::file_kind(&file.name) == Some("compose");
            compose == (kind == StackKind::Compose)
        })
        .cloned()
        .collect();
    let stripped = super::secrets::strip(&wanted, super::secrets::Fill::Field)?;
    let (quadlet, compose) = match kind {
        StackKind::Quadlet => (
            Some(
                stripped
                    .files
                    .into_iter()
                    .map(|file| (file.name, file.text))
                    .collect::<BTreeMap<String, String>>(),
            ),
            None,
        ),
        StackKind::Compose => (
            None,
            stripped.files.into_iter().next().map(|file| file.text),
        ),
    };
    let emptied = stripped.emptied;
    Ok(Template {
        format: 1,
        key: key.to_string(),
        name: name.to_string(),
        description: super::words::template_from_stack_about(name),
        category: super::words::TEMPLATE_MINE.to_string(),
        integration: None,
        note: (!emptied.is_empty()).then(|| super::words::template_emptied(&emptied.join(", "))),
        fields: stripped.fields,
        quadlet,
        compose,
    })
}

/// The `key` written in a template's text, if any.
pub fn key_in(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value.get("key")?.as_str().map(str::to_string)
}

/// What a new template's text starts as: one field, both forms.
pub fn starter() -> Template {
    let words = &super::words::STARTER;
    Template {
        format: 1,
        key: words.key.to_string(),
        name: words.name.to_string(),
        description: words.description.to_string(),
        category: super::words::TEMPLATE_MINE.to_string(),
        integration: None,
        note: None,
        fields: vec![Field {
            key: "port".to_string(),
            label: words.port.to_string(),
            help: None,
            kind: FieldKind::Port,
            default: Some("8080".to_string()),
            required: true,
            options: Vec::new(),
        }],
        quadlet: Some(BTreeMap::from([(
            words.file.to_string(),
            words.quadlet.to_string(),
        )])),
        compose: Some(words.compose.to_string()),
    }
}

fn field_value(field: &Field) -> serde_json::Value {
    let mut one = serde_json::json!({
        "key": field.key,
        "label": field.label,
        "kind": field.kind.word(),
        "required": field.required,
    });
    if let Some(help) = &field.help {
        one["help"] = help.clone().into();
    }
    if let Some(default) = &field.default {
        one["default"] = default.clone().into();
    }
    if !field.options.is_empty() {
        one["options"] = field.options.clone().into();
    }
    one
}

/// A template as the file it is kept in.
pub fn to_file(template: &Template) -> String {
    let fields: Vec<serde_json::Value> = template.fields.iter().map(field_value).collect();
    let mut value = serde_json::json!({
        "format": template.format,
        "key": template.key,
        "name": template.name,
        "description": template.description,
        "category": template.category,
        "fields": fields,
    });
    if let Some(note) = &template.note {
        value["note"] = note.clone().into();
    }
    if let Some(quadlet) = &template.quadlet {
        value["quadlet"] = serde_json::to_value(quadlet).unwrap_or_default();
    }
    if let Some(compose) = &template.compose {
        value["compose"] = compose.clone().into();
    }
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

impl FieldKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Port => "port",
            Self::Folder => "folder",
            Self::Timezone => "timezone",
            Self::Password => "password",
            Self::Choice => "choice",
        }
    }
}

#[cfg(test)]
#[path = "templates_tests.rs"]
mod tests;
