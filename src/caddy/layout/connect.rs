//! The Caddyfile changes the setup script makes (#513): Caddy's control
//! address, Bottleship's import line, and taking out a site that has the
//! address Bottleship is to have. `bottleship caddy-edit` runs these on the
//! text it is given; the script shows the difference before anything is
//! saved. Lines that aren't part of the change stay as they are.

use std::path::Path;

use super::{EditRefused, Kind, Line, caddyfile, joined, lines, new_line, parts};
use crate::net::Network;

/// Why Bottleship can't be connected to this Caddyfile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectRefused {
    /// `admin off`: Caddy takes no changes while it runs.
    AdminOff,
    /// Its control address was moved on purpose: this is its line.
    AdminElsewhere(String),
    /// It imports this file by a path that isn't whole: Caddy would look for
    /// it somewhere else when Bottleship asks it to reload, and lose the
    /// sites in it.
    RelativeImport(String),
    /// The line (from 1) that isn't in a shape Bottleship can change safely.
    NotUnderstood(usize),
}

impl std::fmt::Display for ConnectRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AdminOff => write!(
                f,
                "the Caddyfile has \"admin off\", so Caddy takes no changes while it runs. Take that line out first."
            ),
            Self::AdminElsewhere(line) => write!(
                f,
                "the Caddyfile already moves Caddy's control address (\"{line}\"). Something else may use it, so it is left alone."
            ),
            Self::RelativeImport(import) => write!(
                f,
                "the Caddyfile has \"import {import}\". Write its whole path, starting with /, so Caddy finds it however it is reloaded."
            ),
            Self::NotUnderstood(line) => write!(
                f,
                "line {line} of the Caddyfile isn't in a shape Bottleship can change safely."
            ),
        }
    }
}

/// Adds what Bottleship needs: the admin socket in `folder/admin`, the import
/// of `folder/*.caddy`, and, with `cloudflare`, trust in those proxies'
/// word for who the visitor is. Given back as it was when nothing is missing.
pub fn connect(
    text: &str,
    folder: &Path,
    cloudflare: &[Network],
) -> Result<String, ConnectRefused> {
    keeping_endings(text, |text| connect_lines(text, folder, cloudflare))
}

fn connect_lines(
    text: &str,
    folder: &Path,
    cloudflare: &[Network],
) -> Result<String, ConnectRefused> {
    let refused = |refused: super::NotUnderstood| ConnectRefused::NotUnderstood(refused.line);
    let folder = folder.display();
    // Caddy opens it for itself only unless told otherwise; its folder keeps
    // everyone but Bottleship out.
    let admin = format!("unix/{folder}/admin/admin.sock|0660");
    let mut all = lines(text).map_err(refused)?;
    let found = parts(&all).map_err(refused)?;
    let global = found.parts.first().filter(|part| part.kind == Kind::Global);
    let options = global.map_or(0..0, |part| part.start..part.end);
    let option = |name: &str| {
        options
            .clone()
            .find(|at| all[*at].depth == 1 && all[*at].first() == name)
    };
    let admin_at = option("admin");
    let has_servers = option("servers").is_some();
    let read = caddyfile::read(text);
    if let Some(import) = read.relative_file_imports().first() {
        return Err(ConnectRefused::RelativeImport((*import).to_string()));
    }

    let mut add: Vec<Line> = Vec::new();
    match admin_at {
        None => add.push(new_line(&format!("\tadmin {admin}"))),
        Some(at) => {
            let line = &mut all[at];
            let words: Vec<&str> = line.words.iter().map(String::as_str).collect();
            match words.as_slice() {
                [_, now] if *now == admin => {}
                [_, "off"] => return Err(ConnectRefused::AdminOff),
                [_, now]
                    if !line.inside
                        && line.unfinished == super::Open::Nothing
                        && (["localhost:2019", "127.0.0.1:2019"].contains(now)
                            || admin.strip_suffix("|0660") == Some(*now)) =>
                {
                    line.raw = line.raw.replacen(now, &admin, 1);
                }
                _ => return Err(ConnectRefused::AdminElsewhere(line.tidy())),
            }
        }
    }
    // A `servers` block is the owner's own answer to the same question.
    if !cloudflare.is_empty() && !has_servers {
        let ranges: Vec<String> = cloudflare.iter().map(ToString::to_string).collect();
        add.extend([
            new_line("\tservers {"),
            new_line(&format!("\t\ttrusted_proxies static {}", ranges.join(" "))),
            new_line("\t\tclient_ip_headers CF-Connecting-IP"),
            new_line("\t}"),
        ]);
    }

    let pattern = format!("{folder}/*.caddy");
    let import = (!read.imports_exactly(&pattern)).then(|| new_line(&format!("import {pattern}")));
    if global.is_some() {
        if let Some(import) = import {
            all.splice(options.end..options.end, [new_line(""), import]);
        }
        // After the options' own opening line.
        all.splice(options.start + 1..options.start + 1, add);
    } else {
        let mut top = vec![new_line("{")];
        top.append(&mut add);
        top.push(new_line("}"));
        if let Some(line) = import {
            top.extend([new_line(""), line]);
        }
        if !all.is_empty() {
            top.push(new_line(""));
        }
        all.splice(0..0, top);
    }
    Ok(joined(&all))
}

/// Takes `address` out of the site that has it: the whole site when that is
/// its only address. `None` when no site has it.
pub fn remove_site(text: &str, address: &str) -> Result<Option<String>, EditRefused> {
    if caddyfile::read(text).site_at(address).is_none() {
        // Not read is not the same as not there.
        parts(&lines(text)?)?;
        return Ok(None);
    }
    keeping_endings(text, |text| {
        let mut all = lines(text)?;
        let mut sites = parts(&all)?.parts.into_iter().filter_map(|part| {
            let Kind::Site(addresses) = part.kind else {
                return None;
            };
            let here = |written: &String| same_address(written, address);
            addresses
                .iter()
                .any(here)
                .then_some((part.start, part.end, addresses))
        });
        let (Some((start, end, addresses)), None) = (sites.next(), sites.next()) else {
            return Err(EditRefused::NoSuchSite);
        };
        drop(sites);
        let left: Vec<&str> = addresses
            .iter()
            .map(String::as_str)
            .filter(|written| !same_address(written, address))
            .collect();
        let Some(first) = addresses.first() else {
            return Err(EditRefused::NoSuchSite);
        };
        if left.is_empty() {
            return super::remove(text, first);
        }
        // The lines with its addresses become one; their comments stay.
        let opening = (start..end)
            .find(|at| all[*at].opens())
            .ok_or(EditRefused::NotOnePlace)?;
        if all[start..=opening]
            .iter()
            .any(|line| line.inside || line.unfinished != super::Open::Nothing)
        {
            return Err(EditRefused::NotOnePlace);
        }
        let mut new: Vec<Line> = all[start..=opening]
            .iter()
            .filter_map(|line| line.comment.as_deref().map(new_line))
            .collect();
        new.push(new_line(&format!("{} {{", left.join(", "))));
        all.splice(start..=opening, new);
        Ok(joined(&all))
    })
    .map(Some)
}

fn same_address(written: &str, address: &str) -> bool {
    written
        .trim_start_matches("https://")
        .trim_end_matches(":443")
        .eq_ignore_ascii_case(address)
}

/// Runs `change` on the text with plain line endings, and gives it back with
/// the endings it had.
fn keeping_endings<E>(
    text: &str,
    change: impl FnOnce(&str) -> Result<String, E>,
) -> Result<String, E> {
    let windows = text.contains("\r\n") && !text.replace("\r\n", "").contains('\n');
    let plain = if windows {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    };
    let mut out = change(&plain)?;
    if !text.is_empty() && !text.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    Ok(if windows {
        out.replace('\n', "\r\n")
    } else {
        out
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const FOLDER: &str = "/opt/bottleship/caddy";
    const ADMIN: &str = "\tadmin unix//opt/bottleship/caddy/admin/admin.sock|0660\n";
    const IMPORT: &str = "import /opt/bottleship/caddy/*.caddy\n";

    fn connected(text: &str) -> Result<String, ConnectRefused> {
        connect(text, Path::new(FOLDER), &[])
    }

    #[test]
    fn connect_adds_a_global_block_when_there_is_none() {
        let site = "# Mine\n:80 {\n\trespond hi\n}\n";
        assert_eq!(
            connected(site).unwrap(),
            format!("{{\n{ADMIN}}}\n\n{IMPORT}\n{site}")
        );
        assert_eq!(connected("").unwrap(), format!("{{\n{ADMIN}}}\n\n{IMPORT}"));
    }

    #[test]
    fn connect_adds_to_an_existing_global_block() {
        assert_eq!(
            connected("# Top\n\n{\n    email  a@b.c # me\n}\n\n(x) {\n\tlog\n}\n").unwrap(),
            format!(
                "# Top\n\n{{\n{ADMIN}    email  a@b.c # me\n}}\n\n{IMPORT}\n(x) {{\n\tlog\n}}\n"
            )
        );
    }

    #[test]
    fn connect_twice_changes_nothing() {
        for text in [
            "",
            "a.com {\n\trespond hi\n}\n",
            "{\n\temail a@b.c\n}\na.com {\n}\n",
            "a.com {\r\n\trespond hi\r\n}",
        ] {
            let ranges = [Network::parse("173.245.48.0/20").unwrap()];
            let once = connect(text, Path::new(FOLDER), &ranges).unwrap();
            let twice = connect(&once, Path::new(FOLDER), &ranges).unwrap();
            assert_eq!(once, twice);
        }
    }

    #[test]
    fn connect_refuses_admin_off_and_a_different_admin_address() {
        assert_eq!(
            connected("{\n\tadmin off\n}\n"),
            Err(ConnectRefused::AdminOff)
        );
        for line in [
            "admin :2019",
            "admin unix//run/caddy/admin.sock",
            "admin localhost:2019 {\n\t\torigins x\n\t}",
        ] {
            let refused = connected(&format!("{{\n\t{line}\n}}\n"));
            assert!(matches!(refused, Err(ConnectRefused::AdminElsewhere(_))));
        }
        for usual in [
            "localhost:2019",
            "127.0.0.1:2019",
            "unix//opt/bottleship/caddy/admin/admin.sock",
        ] {
            assert_eq!(
                connected(&format!("{{\n\tadmin {usual}\n}}\n")).unwrap(),
                format!("{{\n{ADMIN}}}\n\n{IMPORT}")
            );
        }
    }

    #[test]
    fn connect_refuses_an_import_caddy_would_lose() {
        assert_eq!(
            connected("import sites/*.caddy\n"),
            Err(ConnectRefused::RelativeImport("sites/*.caddy".into()))
        );
        assert!(
            connected("import /srv/sites/*.caddy\n(log) {\n}\na.com {\n\timport log\n}\n").is_ok()
        );
    }

    #[test]
    fn connect_trusts_cloudflare_only_when_asked() {
        let ranges = ["173.245.48.0/20", "2400:cb00::/32"].map(|r| Network::parse(r).unwrap());
        let out = connect("", Path::new(FOLDER), &ranges).unwrap();
        assert!(out.contains(
            "\tservers {\n\t\ttrusted_proxies static 173.245.48.0/20 2400:cb00::/32\n\t\tclient_ip_headers CF-Connecting-IP\n\t}\n}\n"
        ));
    }

    #[test]
    fn connect_keeps_an_existing_servers_block() {
        let ranges = [Network::parse("173.245.48.0/20").unwrap()];
        let text = "{\n\tservers {\n\t\ttrusted_proxies static private_ranges\n\t}\n}\n";
        assert_eq!(connect(text, Path::new(FOLDER), &ranges), connected(text));
    }

    #[test]
    fn braces_in_comments_quotes_and_placeholders_are_not_blocks() {
        let text = "# }\na.com {\n\ttls {env.X}\n\trespond \"}\" # {\n\theader X {$Y}\n}\n";
        assert!(connected(text).unwrap().ends_with(&format!("\n\n{text}")));
        assert_eq!(remove_site(text, "a.com").unwrap().unwrap(), "");
    }

    #[test]
    fn crlf_and_no_final_newline_survive() {
        let out = connected("{\r\n\temail a@b.c\r\n}\r\na.com {\r\n\trespond hi\r\n}").unwrap();
        assert!(!out.replace("\r\n", "").contains(['\r', '\n']));
        assert!(out.ends_with("\r\na.com {\r\n\trespond hi\r\n}"));
    }

    #[test]
    fn remove_site_takes_one_address_from_a_shared_block() {
        let text = "a.com, https://B.com:443 { # both\n\trespond hi\n}\n";
        assert_eq!(
            remove_site(text, "b.com").unwrap().unwrap(),
            "# both\na.com {\n\trespond hi\n}\n"
        );
        assert_eq!(remove_site(text, "c.com").unwrap(), None);
    }

    #[test]
    fn remove_site_leaves_neighbours_byte_for_byte() {
        let one = "one.com   {\n  respond  1\n}\n";
        let three = "\n# three\nthree.com { # x\n\t\trespond  3 \n}\n";
        let text = format!("{one}\n# two\ntwo.com {{\n\trespond 2\n}}\n{three}");
        assert_eq!(
            remove_site(&text, "two.com").unwrap().unwrap(),
            format!("{one}{three}")
        );
    }

    #[test]
    fn unbalanced_braces_are_refused_with_the_line() {
        assert_eq!(
            connected("a.com {\n\trespond hi\n}\n}\n"),
            Err(ConnectRefused::NotUnderstood(4))
        );
        assert!(remove_site("a.com {\n\trespond hi\n", "b.com").is_err());
    }
}
