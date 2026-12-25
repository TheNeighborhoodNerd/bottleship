//! Secrets taken out of a stack's files before they leave the machine:
//! for a template made from a stack (C5 Task 14) each becomes a password
//! field; for a copy to a machine that may not see them (C5 Task 13) each
//! is left empty.
//!
//! This is best effort, and the pages say so: a value counts as a secret
//! when its name says so (password, token, key and the like) or when it is
//! an address with a login in it (`postgres://user:pw@db`). Block values
//! (`PASSWORD: |`) are taken out whole, and Kubernetes `kind: Secret` files
//! are refused. A secret anywhere else (a command, a plain-named value) is
//! copied as it is.

use ghostship_proto::stacks::files::file_kind;

use super::templates::{Field, FieldKind};
use ghostship_proto::stacks::StackFile;

/// What a secret becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// A template's password field, written `{{key}}`.
    Field,
    /// Nothing: the value is left empty.
    Blank,
}

/// The files with their secrets taken out.
#[derive(Debug, Default)]
pub struct Stripped {
    pub files: Vec<StackFile>,
    /// The password fields made ([`Fill::Field`] only).
    pub fields: Vec<Field>,
    /// The names left empty: with [`Fill::Blank`] every secret, with
    /// [`Fill::Field`] those in compose's `- NAME=value` form, which can't
    /// take a field.
    pub emptied: Vec<String>,
}

/// `files` without their `.env` files and secrets, or why they can't go.
pub fn strip(files: &[StackFile], fill: Fill) -> Result<Stripped, &'static str> {
    let mut out = Stripper {
        fill,
        found: Stripped::default(),
    };
    for file in files {
        let kind = file_kind(&file.name);
        if kind == Some("env") || is_env(&file.name) {
            continue;
        }
        if holds_kube_secret(&file.text) {
            return Err(super::words::SECRET_KIND_REFUSED);
        }
        let text = match kind {
            Some("compose" | "yaml") => out.yaml(&file.text),
            _ => out.quadlet(&file.text),
        };
        out.found.files.push(StackFile {
            name: file.name.clone(),
            text,
        });
    }
    Ok(out.found)
}

fn is_env(name: &str) -> bool {
    name == ".env" || name.ends_with(".env")
}

/// Whether a name says it holds a secret.
pub fn secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "PASSWORD",
        "PASSWD",
        "PASS",
        "SECRET",
        "TOKEN",
        "KEY",
        "CREDENTIAL",
        "AUTH",
    ]
    .iter()
    .any(|word| upper.contains(word))
}

/// Whether a value holds an address with a login in it
/// (`scheme://user:password@host`, or a token as the user).
pub fn secret_value(value: &str) -> bool {
    value.split_whitespace().any(|word| {
        word.find("://").is_some_and(|at| {
            let rest = &word[at + 3..];
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            authority
                .rsplit_once('@')
                .is_some_and(|(login, _)| !login.is_empty())
        })
    })
}

/// Whether a YAML text declares a Kubernetes Secret.
pub fn holds_kube_secret(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim()
            .strip_prefix("kind:")
            .is_some_and(|kind| kind.trim().trim_matches(['"', '\'']) == "Secret")
    })
}

/// A name that may be a variable or label (`DB_PASSWORD`, `a.b/c-d`).
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
}

/// A YAML map key counts by its name only when it looks like a variable
/// (a capital or an underscore): plain words like `key:` are structure.
fn yaml_key_secret(name: &str) -> bool {
    secret_name(name) && name.chars().any(|c| c.is_ascii_uppercase() || c == '_')
}

/// Leaves out a value's quotes, then checks it is filled in and not taken
/// from the machine's own environment (`${NAME}`).
fn worth_taking(value: &str) -> bool {
    let value = value.trim().trim_matches(['"', '\'']);
    !value.is_empty() && !value.starts_with("${")
}

struct Stripper {
    fill: Fill,
    found: Stripped,
}

impl Stripper {
    /// What goes in a secret's place; `yaml` quotes an empty value.
    fn put(&mut self, name: &str, yaml: bool) -> String {
        match self.fill {
            Fill::Blank => {
                self.found.emptied.push(name.to_string());
                if yaml { "\"\"".into() } else { String::new() }
            }
            Fill::Field => ["{{", &self.field(name), "}}"].concat(),
        }
    }

    /// A secret's field, once per name.
    fn field(&mut self, name: &str) -> String {
        let key: String = name
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(40)
            .collect();
        if !self.found.fields.iter().any(|field| field.key == key) {
            self.found.fields.push(Field {
                key: key.clone(),
                label: name.to_string(),
                help: Some(super::words::TEMPLATE_SECRET_HELP.to_string()),
                kind: FieldKind::Password,
                default: None,
                required: true,
                options: Vec::new(),
            });
        }
        key
    }

    /// Quadlet text: each secret in an `Environment=` or `Label=` line
    /// taken out. A quoted line holding a secret keeps only its secrets.
    fn quadlet(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            let trimmed = line.trim_start();
            let Some((key, rest)) = ["Environment=", "Label="]
                .iter()
                .find_map(|key| trimmed.strip_prefix(key).map(|rest| (*key, rest)))
            else {
                out.push_str(line);
                out.push('\n');
                continue;
            };
            let pairs: Vec<(&str, &str)> = rest
                .split_whitespace()
                .filter_map(|pair| pair.trim_matches(['"', '\'']).split_once('='))
                .collect();
            let secret = |(name, value): &(&str, &str)| {
                name_ok(name) && (secret_name(name) || secret_value(value)) && worth_taking(value)
            };
            if !pairs.iter().any(secret) {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            if rest.contains(['"', '\'']) {
                for (name, _) in pairs.iter().filter(|pair| secret(pair)) {
                    let put = self.put(name, false);
                    out.push_str(&format!("{key}{name}={put}\n"));
                }
                continue;
            }
            let mut kept = Vec::new();
            for pair in rest.split_whitespace() {
                match pair.split_once('=') {
                    Some(found) if secret(&found) => {
                        let put = self.put(found.0, false);
                        kept.push(format!("{}={put}", found.0));
                    }
                    _ => kept.push(pair.to_string()),
                }
            }
            out.push_str(key);
            out.push_str(&kept.join(" "));
            out.push('\n');
        }
        out
    }

    /// Compose or Kubernetes YAML: `NAME: value`, `- NAME=value`, block
    /// values (`NAME: |` and the deeper lines under it) and Kubernetes'
    /// `- name: NAME` then `value: …`.
    fn yaml<'a>(&mut self, text: &'a str) -> String {
        let mut out = String::with_capacity(text.len());
        // The column of a secret whose block value is being left out.
        let mut skipping: Option<usize> = None;
        // A Kubernetes `name:` that says secret, and its column.
        let mut named: Option<(usize, String)> = None;
        for line in text.lines() {
            let indent = line.len() - line.trim_start().len();
            if let Some(column) = skipping {
                if line.trim().is_empty() || indent > column {
                    continue;
                }
                skipping = None;
            }
            let body = line.trim_start();
            let (listed, item) = match body.strip_prefix("- ") {
                Some(item) => (true, item.trim_start()),
                None => (false, body),
            };
            let column = line.len() - item.len();
            if let Some((at, name)) = named.take()
                && !listed
                && column == at
                && let Some(value) = item.strip_prefix("value:")
                && worth_taking(value)
            {
                let put = self.put(&name, true);
                out.push_str(&format!("{}value: {put}\n", &line[..column]));
                continue;
            }
            let unquoted = item.trim_matches(['"', '\'']);
            let tidy = |(name, value): (&'a str, &'a str)| {
                (name.trim().trim_matches(['"', '\'']), value.trim())
            };
            // `- NAME=value` is compose's list form; anything else is a map.
            let listed_pair = unquoted
                .split_once('=')
                .map(tidy)
                .filter(|(name, _)| listed && name_ok(name));
            let (list_form, split) = match listed_pair {
                Some(pair) => (true, Some(pair)),
                None => (false, unquoted.split_once(':').map(tidy)),
            };
            let Some((name, value)) = split else {
                out.push_str(line);
                out.push('\n');
                continue;
            };
            if !list_form && name == "name" && secret_name(value) {
                named = Some((column, value.trim_matches(['"', '\'']).to_string()));
            }
            let by_name = if list_form {
                secret_name(name)
            } else {
                yaml_key_secret(name)
            };
            if !name_ok(name) || !(by_name || secret_value(value)) || !worth_taking(value) {
                out.push_str(line);
                out.push('\n');
                continue;
            }
            let lead = &line[..column];
            if list_form {
                // `- NAME=value` can't hold a quoted field: left empty.
                out.push_str(&format!("{lead}{name}="));
                if self.fill == Fill::Field {
                    self.found.emptied.push(name.to_string());
                } else {
                    self.put(name, false);
                }
            } else {
                if value.starts_with(['|', '>']) {
                    skipping = Some(column);
                }
                let put = self.put(name, true);
                out.push_str(&format!("{lead}{name}: {put}"));
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
