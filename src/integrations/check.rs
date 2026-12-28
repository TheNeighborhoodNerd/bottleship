//! Checking an integration file before it is used (#138: split out of
//! `mod.rs`). Everything here only reads the file; nothing runs.

use super::*;

/// The placeholders an account body may use.
pub(super) const ACCOUNT_PLACEHOLDERS: [&str; 4] =
    ["{username}", "{password}", "{email}", "{domain}"];

/// Whether a template uses only these placeholders (never `{key}`).
pub(super) fn only_placeholders(template: &str, allowed: &[&str]) -> Option<String> {
    let mut rest = template.to_string();
    for placeholder in allowed {
        rest = rest.replace(placeholder, "x");
    }
    let other_placeholder = rest.match_indices('{').any(|(at, _)| {
        let after = &rest[at + 1..];
        let word: String = after
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || *c == '_')
            .collect();
        !word.is_empty() && after[word.len()..].starts_with('}')
    });
    (!other_placeholder).then_some(rest)
}

pub(super) fn accounts_ok(accounts: &Accounts) -> bool {
    let create = &accounts.create;
    let remove = &accounts.remove;
    let json_body_ok = |body: &str, allowed: &[&str]| {
        body.len() <= 1000
            && only_placeholders(body, allowed)
                .is_some_and(|filled| serde_json::from_str::<Value>(&filled).is_ok())
    };
    // `{domain_id}` only where a domain id is asked for first.
    let mut create_placeholders = ACCOUNT_PLACEHOLDERS.to_vec();
    if create.domain_id.is_some() {
        create_placeholders.push("{domain_id}");
    }
    // `{once}` only where a code for one account is made first.
    if create.once.is_some() {
        create_placeholders.push("{once}");
    }
    let once_ok = create.once.as_ref().is_none_or(|once| {
        create.method == "POST"
            && !create.jmap
            && create.body_form.is_none()
            && create
                .body
                .as_deref()
                .is_some_and(|body| body.matches("{once}").count() == 1)
            && plain_path_ok(&once.path)
            && !once.path.contains('{')
            && json_body_ok(&once.body, &[])
            && !once.at.is_empty()
            && template::path_ok(&once.at)
            && once.undo.matches("{once}").count() == 1
            && plain_path_ok(&once.undo.replace("{once}", "x"))
    });
    let taken_ok = create.taken.as_ref().is_none_or(|taken| {
        !create.jmap
            && template::path_ok(&taken.field)
            && !taken.is.is_empty()
            && taken.is.len() <= 64
    });
    let body_ok = match (&create.body, &create.body_form) {
        (Some(body), None) => json_body_ok(body, &create_placeholders),
        (None, Some(form)) => {
            !form.is_empty()
                && form.len() <= 12
                && form.iter().all(|(field, value)| {
                    key_ok(&field.to_ascii_lowercase().replace('_', "-"))
                        && value.len() <= 200
                        && only_placeholders(value, &ACCOUNT_PLACEHOLDERS).is_some()
                })
        }
        _ => false,
    };
    // POST, or a PUT that checks first: a create that updates an existing
    // user could hand someone else's app account to a member (review,
    // 2026-11-18; plan review, 2026-11-19).
    let method_ok = match create.method.as_str() {
        "POST" => create.absent.is_none(),
        "PUT" => create.absent.as_ref().is_some_and(|absent| {
            template::path_ok(&absent.field) && !absent.is.is_empty() && absent.is.len() <= 64
        }),
        _ => false,
    };
    let create_path_ok = only_placeholders(&create.path, &["{username}", "{domain}"])
        .is_some_and(|filled| plain_path_ok(&filled));
    let id_ok = if create.jmap {
        // The id is read from `created.new.id`, nowhere else.
        create.id.is_none()
    } else {
        create.id.as_deref().is_some_and(|id| {
            id == "{username}" || (!id.is_empty() && id.len() <= 100 && template::path_ok(id))
        })
    };
    // JMAP (step 45, Stalwart): one POST to a plain path, one `new` account,
    // the call id `c1` the answer is matched on.
    let create_jmap_ok = if create.jmap {
        create.method == "POST"
            && !create.path.contains('{')
            && create.body_form.is_none()
            && create.absent.is_none()
            && create.unique.is_none()
            && create.body.as_deref().is_some_and(|body| {
                body.matches("\"create\": {\"new\":").count() == 1 && body.contains("\"c1\"")
            })
    } else {
        create.domain_id.is_none()
    };
    let domain_id_ok = create.domain_id.as_ref().is_none_or(|domain| {
        json_body_ok(&domain.body, &["{domain}"])
            && domain.body.contains("\"c1\"")
            && !domain.at.is_empty()
            && template::path_ok(&domain.at)
            && create
                .body
                .as_deref()
                .is_some_and(|body| body.matches("{domain_id}").count() == 1)
    });
    let (remove_ok, remove_path_ok) = match remove.style {
        RemoveStyle::Delete => (
            matches!(remove.method.as_str(), "DELETE" | "POST")
                && remove.body.is_none()
                && !remove.jmap
                && remove.domain_id.is_none(),
            remove.path.matches("{id}").count() == 1
                && plain_path_ok(&remove.path.replace("{id}", "x")),
        ),
        RemoveStyle::Lock if remove.jmap => (
            remove.method == "POST"
                && remove.domain_id.is_none()
                && remove.body.as_deref().is_some_and(|body| {
                    json_body_ok(body, &["{id}"])
                        && body.matches("{id}").count() == 1
                        && body.contains("\"c1\"")
                }),
            !remove.path.contains('{') && plain_path_ok(&remove.path),
        ),
        RemoveStyle::Lock => (
            matches!(remove.method.as_str(), "POST" | "PUT" | "PATCH")
                && remove.domain_id.is_none()
                && remove
                    .body
                    .as_deref()
                    .is_none_or(|body| json_body_ok(body, &["{password}"])),
            remove.path.matches("{id}").count() == 1
                && plain_path_ok(&remove.path.replace("{id}", "x")),
        ),
        // Nothing is sent, so nothing else may be given.
        RemoveStyle::ByHand => (
            remove.method.is_empty()
                && remove.body.is_none()
                && !remove.jmap
                && remove.domain_id.is_none(),
            remove.path.is_empty(),
        ),
    };
    // A password call: one of three methods, `{id}` once in a plain path, a
    // JSON body that holds `{password}` and nothing else of ours.
    let password_ok = accounts.password.as_ref().is_none_or(|call| {
        matches!(call.method.as_str(), "POST" | "PUT" | "PATCH")
            && call.path.matches("{id}").count() == 1
            && plain_path_ok(&call.path.replace("{id}", "x"))
            && call.body.as_deref().is_some_and(|body| {
                json_body_ok(body, &["{password}"]) && body.matches("{password}").count() == 1
            })
            && call.body_form.is_none()
            && call.id.is_none()
            && !call.jmap
            && call.absent.is_none()
            && call.unique.is_none()
            && call.once.is_none()
            && call.domain_id.is_none()
            && call.taken.is_none()
            && call.id_starts.is_none()
            && call.style == RemoveStyle::Delete
    });
    method_ok
        && password_ok
        && create_path_ok
        && body_ok
        && id_ok
        && create_jmap_ok
        && domain_id_ok
        && once_ok
        && create.id_starts.as_deref().is_none_or(|starts| {
            !create.jmap
                && starts.contains("{username}")
                && starts.len() <= 100
                && only_placeholders(starts, &["{username}", "{domain}"]).is_some()
        })
        && remove.id_starts.is_none()
        && taken_ok
        && remove.once.is_none()
        && remove.taken.is_none()
        && create.style == RemoveStyle::Delete
        && remove_ok
        && remove_path_ok
        && remove.id.is_none()
        && remove.body_form.is_none()
        && remove.absent.is_none()
        && remove.unique.is_none()
        && create.unique.as_ref().is_none_or(|unique| {
            plain_path_ok(&unique.path)
                && (unique.rows.is_empty() || template::path_ok(&unique.rows))
                && template::path_ok(&unique.field)
        })
        && accounts.reserved.len() <= 32
        && accounts
            .reserved
            .iter()
            .all(|name| !name.is_empty() && name.len() <= 32)
        && accounts.login.as_deref().is_none_or(|login| {
            !login.is_empty()
                && login.len() <= 100
                && only_placeholders(login, &["{username}", "{domain}"]).is_some()
        })
        && accounts.sign_in.as_ref().is_none_or(|sign_in| {
            !matches!(
                sign_in,
                SignIn::None | SignIn::Query { .. } | SignIn::PostField { .. }
            )
        })
}

/// Whether an accounts section uses what only Bottleship's own files may.
/// Each new power has its own line (step 45, Stalwart): the older `{domain}`
/// check looks only at the create body.
pub(super) fn accounts_built_in_only(accounts: &Accounts) -> bool {
    let create = &accounts.create;
    let remove = &accounts.remove;
    create.method != "POST"
        || accounts.options.is_some()
        || create.absent.is_some()
        || create.unique.is_some()
        || create.body_form.is_some()
        || create.path.contains('{')
        || create.id.as_deref() == Some("{username}")
        || create
            .body
            .as_deref()
            .is_some_and(|body| body.contains("{domain}"))
        || create.jmap
        || create.domain_id.is_some()
        || create.once.is_some()
        || create.id_starts.is_some()
        || create.taken.is_some()
        || create
            .body
            .as_deref()
            .is_some_and(|body| body.contains("{domain_id}"))
        || accounts.password.is_some()
        || remove.style == RemoveStyle::Lock
        || remove.style == RemoveStyle::ByHand
        || remove.jmap
        || remove.domain_id.is_some()
        || remove
            .body
            .as_deref()
            .is_some_and(|body| body.contains("{id}") || body.contains("{domain"))
        || accounts.login.is_some()
        || accounts.sign_in.is_some()
        || accounts.elsewhere.is_some()
}

/// A path on the connection's address: starts with `/`, plain characters
/// only (no `%`, so no encoded `..`; review, 2026-11-18), no `..`, and
/// `{…}` only where `braces` allows (a read's `{time:±N}`).
pub(super) fn path_ok_with(path: &str, braces: bool) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= 512
        && !path.contains("..")
        && path.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'/' | b'.'
                        | b'_'
                        | b'~'
                        | b'-'
                        | b'?'
                        | b'&'
                        | b'='
                        | b','
                        | b':'
                        | b'+'
                        | b'@'
                        | b'['
                        | b']'
                )
                || (braces && matches!(byte, b'{' | b'}'))
        })
        // Square brackets name a filter (`?filter[start_at]=`, #588), so
        // only in the query.
        && !path
            .split('?')
            .next()
            .is_some_and(|before| before.contains(['[', ']']))
}

pub(super) fn path_ok(path: &str) -> bool {
    path_ok_with(path, true)
}

/// A path with no placeholders (sign-in, sign-out, actions, a health page).
pub(crate) fn plain_path_ok(path: &str) -> bool {
    path_ok_with(path, false)
}

/// Short names and hints, two boxes at most, and a second way only where the
/// first is one box and the second a name and a password.
fn ask_ok(ask: &super::Ask) -> bool {
    let short = |boxes: &[String], hint: &str| {
        boxes.len() <= 2
            && boxes.iter().all(|label| {
                !label.trim().is_empty() && label.chars().count() <= super::MAX_BOX_LABEL_CHARS
            })
            && hint.chars().count() <= super::MAX_BOX_HINT_CHARS
    };
    short(&ask.boxes, &ask.hint)
        && ask
            .join
            .as_deref()
            .is_none_or(|join| join == ":" || join == "=")
        && ask.other.as_ref().is_none_or(|other| {
            ask.boxes.len() == 1 && other.boxes.len() == 2 && short(&other.boxes, &other.hint)
        })
}

/// A login header's `value`: plain header text holding `{token}` once
/// (`Bearer {token}`), and no other placeholder.
pub(super) fn login_value_ok(value: &str) -> bool {
    value.len() <= MAX_FIXED_HEADER_VALUE
        && value.matches("{token}").count() == 1
        && !value.replace("{token}", "").contains(['{', '}'])
        && value
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
}

/// Headers a file may never set: Bottleship's own, the request's framing,
/// and the ones proxies trust (review, 2026-11-18).
pub(super) fn header_reserved(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "host"
            | "connection"
            | "content-length"
            | "content-type"
            | "transfer-encoding"
            | "te"
            | "trailer"
            | "upgrade"
            | "keep-alive"
            | "forwarded"
            | "via"
            | "cookie"
            | "x-real-ip"
            | "true-client-ip"
            | "cf-connecting-ip"
            | "accept"
            | "user-agent"
    ) || name.starts_with("x-forwarded-")
        || name.starts_with("proxy-")
        || name.starts_with("x-bottleship-")
        // Headers that proxies and sign-in gateways use to say who someone
        // is: an app that trusts them would let a file sign in as anyone
        // (plan review, 2026-11-19).
        || name.starts_with("remote-")
        || name.starts_with("x-remote-")
        || name.starts_with("x-auth-request-")
        || name.starts_with("x-authentik-")
        || name.starts_with("x-webauth-")
        || name.starts_with("x-pomerium-")
        || name.starts_with("cf-access-")
        || matches!(
            name.as_str(),
            "x-user" | "x-username" | "x-email" | "x-groups" | "x-token-subject"
        )
}

/// One sentence for the notice: ends in a full stop, short, no control
/// characters.
fn sentence_ok(text: &str) -> bool {
    let text = text.trim();
    text.ends_with('.')
        && text.chars().count() <= 200
        && text.chars().count() > 5
        && !text.chars().any(char::is_control)
}

/// The rules for a privacy sheet.
fn privacy_ok(sheet: &PrivacySheet) -> Result<(), Refused> {
    let refuse = |why: &str| Err(Refused(format!("its privacy sheet ({why})")));
    if sheet.records.is_empty() || sheet.records.len() > 6 {
        return refuse("1 to 6 records");
    }
    if !sheet.records.iter().all(|record| sentence_ok(record))
        || !sentence_ok(&sheet.why)
        || !sentence_ok(&sheet.how_long)
    {
        return refuse("each sentence ends with a full stop, 200 characters at most");
    }
    if sheet.evidence.is_empty() || sheet.evidence.len() > 40 {
        return refuse("evidence");
    }
    // `<note file id>#<evidence id>`: `^[a-z0-9-]+#[A-Za-z0-9._-]+$`.
    let evidence_ok = |id: &str| {
        id.split_once('#').is_some_and(|(note, item)| {
            !note.is_empty()
                && note.len() <= 80
                && note
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !item.is_empty()
                && item.len() <= 80
                && item
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
    };
    if !sheet.evidence.iter().all(|id| evidence_ok(id)) {
        return refuse("an evidence id (note-file#evidence-id)");
    }
    if let Some(limit) = &sheet.limit_read
        && (!plain_path_ok(&limit.path)
            || limit.path.contains('{')
            || !template::path_ok(&limit.field))
    {
        return refuse("where to read the limit");
    }
    Ok(())
}

pub(super) fn check(found: &Integration) -> Result<(), Refused> {
    let refuse = |why: &str| Err(Refused(why.to_string()));
    if found.format != FORMAT {
        return refuse("a format this Bottleship doesn't read");
    }
    // "other" is the connections page's word for apps with no integration
    // (review, 2026-11-18).
    if !key_ok(&found.key) || found.key == crate::connections::OTHER {
        return refuse("its key");
    }
    if found.name.trim().is_empty() || found.name.chars().count() > 60 {
        return refuse("its name");
    }
    if found.version.is_empty() || found.version.len() > 32 {
        return refuse("its version");
    }
    if let Some(find) = &found.find
        && (find.images.len() > super::MAX_FIND_IMAGES
            || find.key_hint.chars().count() > 200
            || find.port == Some(0)
            || find.images.iter().any(|image| {
                image.is_empty()
                    || image.chars().count() > super::MAX_FIND_IMAGE_CHARS
                    || *image != super::image_name(image)
                    || image.chars().any(char::is_control)
            }))
    {
        return refuse("how to find the app (image names)");
    }
    if let Some(ask) = &found.ask
        && !ask_ok(ask)
    {
        return refuse("what it asks for when connected");
    }
    if found.recognise_only() {
        // Nothing to ask the app: only how to find it and its privacy sheet.
        let finds = found
            .find
            .as_ref()
            .is_some_and(|find| !find.images.is_empty());
        if !finds
            || found.privacy.is_none()
            || !found.views.is_empty()
            || !found.actions.is_empty()
            || found.accounts.is_some()
            || found.needs_key
        {
            return refuse(
                "a file with no reads (it needs images to find and a privacy sheet, and nothing else)",
            );
        }
    } else if found.reads.len() > MAX_READS {
        return refuse("how many reads it has");
    }
    if let Some(sheet) = &found.privacy {
        privacy_ok(sheet)?;
    }
    if found.words.len() > MAX_WORDS || found.actions.len() > MAX_ACTIONS {
        return refuse("too many words or actions");
    }
    for (key, words) in &found.words {
        if !key_ok(&key.replace('_', "-")) {
            return refuse("a word key");
        }
        template::check(words).map_err(|bad| Refused(bad.0))?;
        // A band with no words would only show on the board, as nothing; one
        // with too many is refused rather than cut short.
        if template::band_prefixes(words).iter().any(|prefix| {
            let count = template::bands(&found.words, prefix).len();
            count == 0 || count > template::MAX_BANDS
        }) {
            return refuse("a band with no words, or too many");
        }
    }
    let known_words = |keys: &[String]| keys.iter().all(|key| found.words.contains_key(key));
    match &found.sign_in {
        SignIn::Header { name, value } => {
            let value_ok = value.as_deref().is_none_or(|value| {
                value.contains("{key}")
                    && value.len() <= 200
                    && !value.chars().any(char::is_control)
            });
            if !header_ok(name) || header_reserved(name) || !value_ok {
                return refuse("its sign-in header");
            }
        }
        SignIn::Query { name } => {
            if !key_ok(&name.to_ascii_lowercase().replace('_', "-")) {
                return refuse("its sign-in parameter");
            }
        }
        SignIn::Login {
            path,
            body,
            header,
            value,
            sign_out,
            valid,
            token,
            into,
            basic,
        } => {
            // `{key}`, or `{username}` and `{password}`: never both. With
            // `basic` there is no body at all and the token goes in a header.
            if *basic && (!body.is_empty() || *into != TokenInto::Header) {
                return refuse("its sign-in");
            }
            let key_style = body.contains("{key}");
            let pair_style = body.contains("{username}") && body.contains("{password}");
            let blanked = body
                .replace("{key}", "")
                .replace("{username}", "")
                .replace("{password}", "");
            // A cookie sign-in signs out with a POST beside it, like a form
            // (`/api/login` → `/api/logout`); the others only to the sign-in
            // path itself (below).
            let logout = path
                .rsplit_once('/')
                .map(|(folder, _)| [folder, "/logout"].concat());
            let header_fits = match (into, header) {
                (TokenInto::Header, Some(header)) => {
                    header_ok(header)
                        && !header_reserved(header)
                        && value.as_deref().is_none_or(login_value_ok)
                }
                (TokenInto::Body, None) => sign_out.is_none() && value.is_none(),
                (TokenInto::Cookie, None) => {
                    value.is_none()
                        && sign_out
                            .as_deref()
                            .is_none_or(|out| Some(out) == logout.as_deref() && out != path)
                }
                _ => false,
            };
            // A token where one is used, none where cookies are.
            let token_fits = match into {
                TokenInto::Cookie => token.is_empty(),
                _ => template::path_ok(token),
            };
            if !plain_path_ok(path)
                || !header_fits
                // Sign-out goes only to the sign-in path itself (review,
                // 2026-11-18: otherwise a file could DELETE anything in the
                // app on every read, under "ask for information").
                || (*into != TokenInto::Cookie && sign_out.as_deref().is_some_and(|out| out != path))
                || body.len() > 1024
                || (!*basic && key_style == pair_style)
                || (!*basic && serde_json::from_str::<Value>(&blanked).is_err())
                || !token_fits
                || valid
                    .as_deref()
                    .is_some_and(|valid| !template::path_ok(valid))
            {
                return refuse("its sign-in");
            }
        }
        SignIn::Form {
            path,
            username_field,
            password_field,
            token_field,
            text_token,
            sign_out,
        } => {
            let field_ok = |field: &str| key_ok(&field.to_ascii_lowercase().replace('_', "-"));
            // A token read from a text answer goes in a plain header, with
            // `{token}` once, and takes neither a one-field key nor a
            // sign-out (there are no cookies to end).
            if text_token.as_ref().is_some_and(|text| {
                !field_ok(&text.line)
                    || !header_ok(&text.header)
                    || header_reserved(&text.header)
                    || text
                        .value
                        .as_deref()
                        .is_some_and(|value| !login_value_ok(value))
                    || token_field.is_some()
                    || sign_out.is_some()
            }) {
                return refuse("its sign-in");
            }
            if token_field.as_deref().is_some_and(|field| !field_ok(field)) {
                return refuse("its sign-in");
            }
            // Sign-out only beside the sign-in: `/api/v2/auth/login` →
            // `/api/v2/auth/logout` (it is a POST, so never anything else).
            let logout = path
                .rsplit_once('/')
                .map(|(folder, _)| [folder, "/logout"].concat());
            if !plain_path_ok(path)
                || !field_ok(username_field)
                || !field_ok(password_field)
                || username_field == password_field
                || sign_out
                    .as_deref()
                    .is_some_and(|out| Some(out) != logout.as_deref() || out == path)
            {
                return refuse("its sign-in");
            }
        }
        SignIn::None
        | SignIn::Bearer
        | SignIn::Basic
        | SignIn::Place
        | SignIn::Path
        | SignIn::Omada => {}
        SignIn::PostField { name } => {
            // A plain field name, and no read that posts its own body or
            // resends with a session header (the key would go out twice).
            if !key_ok(&name.to_ascii_lowercase().replace('_', "-"))
                || found
                    .all_reads()
                    .any(|read| read.post.is_some() || read.session_header.is_some())
            {
                return refuse("its sign-in");
            }
        }
        SignIn::OauthPassword {
            client,
            client_id,
            client_secret,
            token,
            access_token,
            revoke,
        } => {
            if !plain_path_ok(client)
                || !plain_path_ok(token)
                || client == token
                || revoke.as_deref().is_some_and(|out| !plain_path_ok(out))
                || ![client_id, client_secret, access_token]
                    .iter()
                    .all(|path| template::path_ok(path))
            {
                return refuse("its sign-in");
            }
        }
    }
    // Fixed headers: plain words, never one Bottleship, the proxy or the
    // sign-in sets.
    let sign_in_header = match &found.sign_in {
        SignIn::Header { name, .. }
        | SignIn::Login {
            header: Some(name), ..
        }
        | SignIn::Form {
            text_token: Some(TextToken { header: name, .. }),
            ..
        } => Some(name.as_str()),
        _ => None,
    };
    if found
        .every
        .is_some_and(|every| !(30..=86_400).contains(&every))
    {
        return refuse("how often it is read (30 to 86,400 seconds)");
    }
    if found.headers.len() > MAX_FIXED_HEADERS
        || found.headers.iter().enumerate().any(|(index, fixed)| {
            !header_ok(&fixed.name)
                || header_reserved(&fixed.name)
                || ["authorization", "cookie", "accept"]
                    .iter()
                    .any(|name| fixed.name.eq_ignore_ascii_case(name))
                || sign_in_header.is_some_and(|other| other.eq_ignore_ascii_case(&fixed.name))
                || found
                    .all_reads()
                    .filter_map(|read| read.session_header.as_deref())
                    .any(|other| other.eq_ignore_ascii_case(&fixed.name))
                || found.headers[..index]
                    .iter()
                    .any(|earlier| earlier.name.eq_ignore_ascii_case(&fixed.name))
                || fixed.value.is_empty()
                || fixed.value.len() > MAX_FIXED_HEADER_VALUE
                || !fixed
                    .value
                    .bytes()
                    .all(|byte| byte == b' ' || byte.is_ascii_graphic())
                || fixed.value.contains('{')
        })
    {
        return refuse("its fixed headers");
    }
    if found.views.iter().any(|(name, reads)| {
        !VIEWS.contains(&name.as_str())
            || reads.is_empty()
            || reads.len() > MAX_VIEW_READS
            || reads
                .iter()
                .any(|read| read.devices.is_some() || read.optional || read.lines.is_empty())
    }) {
        return refuse("its views");
    }
    for read in found.all_reads() {
        if read.sort_by_moment && read.newest_first {
            return refuse("soonest first and newest first at once");
        }
        // An empty path reads the connection's address itself (a news feed).
        // With the `path` sign-in the key goes where `{key}` stands, once.
        let path = if matches!(found.sign_in, SignIn::Path) {
            if read.path.matches("{key}").count() != 1 {
                return refuse("a read's path (it needs {key} once)");
            }
            read.path.replace("{key}", "x")
        } else if matches!(found.sign_in, SignIn::Omada) {
            read.path.replace("{omada}", "x").replace("{site}", "x")
        } else {
            read.path.clone()
        };
        if !(path.is_empty() || path_ok(&path)) || fill_path(&path, 0).is_none() {
            return refuse("a read's path");
        }
        if read.or_path.as_deref().is_some_and(|other| {
            !plain_path_ok(other)
                || read.post.is_some()
                || matches!(found.sign_in, SignIn::Path)
                || read.reader == Reader::Warrior
        }) || read.or_rows.as_deref().is_some_and(|rows| {
            read.or_path.is_none()
                || read.rows.is_none()
                || (!rows.is_empty() && !template::path_ok(rows))
        }) {
            return refuse("a read's second address");
        }
        // One JSON object; with `each`, a list of them too (OpenWrt takes
        // several calls in one request).
        let posts_ok = |post: &str, list_too: bool| {
            post.len() <= MAX_POST_BYTES
                && serde_json::from_str::<Value>(post).is_ok_and(|value| match value {
                    Value::Object(_) => true,
                    Value::Array(calls) => {
                        list_too && !calls.is_empty() && calls.iter().all(Value::is_object)
                    }
                    _ => false,
                })
        };
        if read
            .post
            .as_deref()
            .is_some_and(|post| !posts_ok(post, read.each.is_some()))
            || [
                read.join.as_ref().and_then(|join| join.post.as_deref()),
                read.each.as_ref().and_then(|each| each.post.as_deref()),
            ]
            .into_iter()
            .flatten()
            .any(|post| !posts_ok(post, false))
        {
            return refuse("what a read posts");
        }
        if read.session_header.as_deref().is_some_and(|name| {
            let sign_in_header = match &found.sign_in {
                SignIn::Header { name, .. }
                | SignIn::Login {
                    header: Some(name), ..
                } => Some(name.as_str()),
                _ => None,
            };
            !header_ok(name)
                || header_reserved(name)
                || name.eq_ignore_ascii_case("authorization")
                || sign_in_header.is_some_and(|other| other.eq_ignore_ascii_case(name))
                || read.post.is_none()
        }) {
            return refuse("a read's session header");
        }
        if read
            .rows
            .as_deref()
            .is_some_and(|rows| !rows.is_empty() && !template::path_ok(rows))
        {
            return refuse("a read's rows");
        }
        if [&read.heading, &read.or_say]
            .into_iter()
            .flatten()
            .any(|key| !found.words.contains_key(key))
            || read
                .graph_under_first
                .as_deref()
                .is_some_and(|field| !template::path_ok(field) || !read.lines.is_empty())
        {
            return refuse("a read's heading or graph");
        }
        if (read.lines.is_empty()
            && read.devices.is_none()
            && read.expect.is_empty()
            && read.graph_under_first.is_none())
            || read.lines.len() > MAX_LINES_PER_READ
            || read.expect.len() > MAX_PER_LIST
        {
            return refuse("a read's lines");
        }
        if read.keyed.as_deref().is_some_and(|field| {
            read.rows.is_none() || !key_ok(&field.to_ascii_lowercase().replace('_', "-"))
        }) {
            return refuse("a read's keyed rows");
        }
        if !read.matching.is_empty()
            && (read.rows.is_none()
                || read.matching.len() > MAX_PER_LIST
                || read.matching.iter().any(|(path, wanted)| {
                    !template::path_ok(path)
                        || wanted.len() > MAX_MATCH_BYTES
                        || wanted.strip_suffix('*').unwrap_or(wanted).contains('*')
                }))
        {
            return refuse("a read's match");
        }
        if let Some(shape) = &read.devices
            && (read.rows.is_none() || shape.check().is_err())
        {
            return refuse("a read's devices");
        }
        if let Some(join) = &read.join
            && (read.rows.is_none()
                || read.each.is_some()
                || (join.path.is_none() && join.post.is_none())
                || join.under.contains('.')
                || (join.keyed.is_some() && join.by.is_none())
                || join
                    .keyed
                    .as_deref()
                    .is_some_and(|field| field.contains('.'))
                || (join.rows.is_empty() && join.by.is_none())
                || ![&join.rows, &join.on, &join.under]
                    .into_iter()
                    .filter(|path| !path.is_empty() || join.by.is_none())
                    .chain(&join.by)
                    .chain(&join.keyed)
                    .all(|path| template::path_ok(path)))
        {
            return refuse("a read's join");
        }
        let names_each =
            |text: &str| text.contains("{each}") && text.matches("{each}").count() <= MAX_PER_LIST;
        let asks_each = names_each(&read.path) || read.post.as_deref().is_some_and(names_each);
        if match &read.each {
            Some(each) => {
                !asks_each
                    || read.rows.is_none()
                    || read.summary
                    || (each.path.is_none() && each.post.is_none())
                    || !template::path_ok(&each.rows)
                    || each.carry.len() > MAX_PER_LIST
                    || each.carry.iter().any(|(name, path)| {
                        name.contains('.') || !template::path_ok(name) || !template::path_ok(path)
                    })
            }
            None => {
                read.path.contains("{each}")
                    || read
                        .post
                        .as_deref()
                        .is_some_and(|post| post.contains("{each}"))
            }
        } {
            return refuse("a read's each");
        }
        // Skipping a read must never change what a tile says.
        if read.optional
            && (read.devices.is_none()
                || !read.lines.is_empty()
                // With `each`, `expect` only leaves one answer out.
                || (!read.expect.is_empty() && read.each.is_none())
                || !read.sums.is_empty())
        {
            return refuse("an optional read that isn't only a device list");
        }
        if !read.sums.is_empty()
            && (!read.summary
                || read.rows.is_none()
                || read.sums.len() > MAX_SUMS
                || read.sums.iter().any(|(name, path)| {
                    name == "count"
                        || !key_ok(&name.to_ascii_lowercase().replace('_', "-"))
                        || !template::path_ok(path)
                }))
        {
            return refuse("a read's sums");
        }
        // `{token}` only where a sign-in hands one out for the body.
        let body_token = matches!(
            found.sign_in,
            SignIn::Login {
                into: TokenInto::Body,
                ..
            }
        );
        if read
            .post
            .as_deref()
            .is_some_and(|post| post.contains("{token}") && !body_token)
            || (body_token && read.post.is_none())
        {
            return refuse("a read's token");
        }
        for line in &read.lines {
            if line.main.is_empty() || !known_words(&line.main) || !known_words(&line.detail) {
                return refuse("a line's words");
            }
            // Cells (the table face): each a known header word and value word.
            if line.cells.len() > crate::widgets::MAX_CELLS
                || !line.cells.iter().all(|cell| {
                    found.words.contains_key(&cell.label) && found.words.contains_key(&cell.value)
                })
            {
                return refuse("a line's cells");
            }
            // Admins-only words (#396): each one the line uses, and a main
            // word for everyone after the last admins-only one. Only main,
            // detail and cell values are hidden: a file must not put a name
            // in `require`, a bar, a code or a picture's path either.
            let used = |key: &String| {
                line.main.contains(key)
                    || line.detail.contains(key)
                    || line.cells.iter().any(|cell| cell.value == *key)
            };
            if !line.admins_only.iter().all(used)
                || line
                    .main
                    .last()
                    .is_some_and(|last| line.admins_only.contains(last))
            {
                return refuse("a line's admins-only words");
            }
            let too_long = |count: usize| count > MAX_PER_LIST;
            if too_long(line.require.len())
                || too_long(line.main.len())
                || too_long(line.detail.len())
                || too_long(line.admins_only.len())
            {
                return refuse("a line's lists are too long");
            }
            match &line.moment {
                Some(Moment::Field(field)) if !template::path_ok(field) => {
                    return refuse("a moment's field");
                }
                Some(Moment::Soonest {
                    soonest,
                    not_before,
                }) if too_long(soonest.len())
                    || not_before.abs() > MAX_NOT_BEFORE
                    || soonest.iter().any(|(field, _)| !template::path_ok(field)) =>
                {
                    return refuse("a moment's fields");
                }
                _ => {}
            }
            for required in &line.require {
                template::check(required).map_err(|bad| Refused(bad.0))?;
            }
            if let Some(from) = &line.from {
                template::check(from).map_err(|bad| Refused(bad.0))?;
            }
            if line
                .graph
                .as_deref()
                .is_some_and(|path| !template::path_ok(path))
            {
                return Err(Refused("a graph's place".into()));
            }
            if line.graph.is_none() && (line.graph_name.is_some() || line.graph_least_top.is_some())
            {
                return refuse("a graph's name or scale on a line with no graph");
            }
            if line.graph_name.as_ref().is_some_and(|key| {
                !found
                    .words
                    .get(key)
                    .is_some_and(|words| crate::widgets::graph_name_ok(words))
            }) {
                return refuse("a graph's name (a word of 1 to 60 plain letters, no {…})");
            }
            if line
                .graph_least_top
                .is_some_and(|top| !(1..=crate::widgets::MAX_GRAPH_TOP).contains(&top))
            {
                return refuse("a graph's least top (1 to 1000000000000)");
            }
            if let Some(code) = &line.code {
                template::check(code).map_err(|bad| Refused(bad.0))?;
            }
            // A link: a path on the app's own pages, nothing is asked there.
            if let Some(link) = &line.link {
                if !picture_template_ok(link) {
                    return refuse("a line's link");
                }
                template::check(link).map_err(|bad| Refused(bad.0))?;
            }
            // A picture (widget faces, part 4): a path on the app, asked in
            // one request with the key as a header or a bearer, or with the
            // cookie a sign-in gave.
            if let Some(picture) = &line.picture {
                if !picture_template_ok(picture)
                    || !matches!(
                        found.sign_in,
                        SignIn::None
                            | SignIn::Header { .. }
                            | SignIn::Bearer
                            | SignIn::Login {
                                into: super::TokenInto::Cookie,
                                ..
                            }
                    )
                {
                    return refuse("a line's picture");
                }
                template::check(picture).map_err(|bad| Refused(bad.0))?;
            }
        }
        for expected in &read.expect {
            template::check(expected).map_err(|bad| Refused(bad.0))?;
        }
        if !read.only.is_empty()
            && (read.rows.is_none() || read.devices.is_some() || read.only.len() > MAX_PER_LIST)
        {
            return refuse("a read's row filter");
        }
        for kept in &read.only {
            template::check(kept).map_err(|bad| Refused(bad.0))?;
        }
        for line in &read.lines {
            if (line.look == LookName::Bar) != line.bar.is_some() {
                return refuse("a bar needs its value and most, and only a bar has them");
            }
            if let Some(bar) = &line.bar {
                template::check(&bar.value).map_err(|bad| Refused(bad.0))?;
                template::check(&bar.max).map_err(|bad| Refused(bad.0))?;
            }
            if let Some(Moment::Soonest { soonest, .. }) = &line.moment
                && !soonest
                    .iter()
                    .all(|(_, words)| found.words.contains_key(words))
            {
                return refuse("a moment's words");
            }
        }
    }
    // Accounts need a sign-in that goes with every request (not a query
    // parameter, which these calls don't carry).
    // A token in posted bodies doesn't reach these calls either.
    let query_sign_in = matches!(
        found.sign_in,
        SignIn::Query { .. }
            | SignIn::Place
            | SignIn::Path
            | SignIn::PostField { .. }
            | SignIn::Login {
                into: TokenInto::Body,
                ..
            }
    );
    if found
        .accounts
        .as_ref()
        .is_some_and(|accounts| !accounts_ok(accounts) || query_sign_in)
    {
        return refuse("its accounts section");
    }
    // The accounts' own sign-in is checked like the file's.
    if let Some(sign_in) = found
        .accounts
        .as_ref()
        .and_then(|accounts| accounts.sign_in.clone())
    {
        let mut acting = found.clone();
        acting.sign_in = sign_in;
        acting.accounts = None;
        acting.needs_key = true;
        check(&acting)?;
    }
    for action in &found.actions {
        if !key_ok(&action.id)
            || !found.words.contains_key(&action.words)
            || !matches!(action.method.as_str(), "POST" | "PUT" | "DELETE")
            || !plain_path_ok(&action.path)
            || action
                .confirm
                .as_ref()
                .is_some_and(|confirm| !found.words.contains_key(confirm))
            || action
                .or_path
                .as_ref()
                .is_some_and(|path| !plain_path_ok(path))
            || action
                .on
                .as_ref()
                .is_some_and(|on| !matches!(on.as_str(), "downloads" | "dnshole"))
            || action.expect.len() > MAX_PER_LIST
            // One with no placeholder would always be met.
            || action
                .expect
                .iter()
                .any(|expect| !expect.contains('{') || template::check(expect).is_err())
            || (action.form && action.body.is_none())
            // Such a sign-in goes with reads: the action would go out unsigned.
            || (action.on.is_some()
                && matches!(
                    found.sign_in,
                    SignIn::Query { .. } | SignIn::Place | SignIn::Path | SignIn::PostField { .. }
                ))
            || !action.body.as_deref().is_none_or(|body| {
                body.len() <= 1000
                    && if action.form {
                        body.bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"=&._-".contains(&byte))
                    } else {
                        serde_json::from_str::<serde_json::Value>(body).is_ok()
                    }
            })
        {
            return refuse("an action");
        }
    }
    if found
        .health
        .as_ref()
        .is_some_and(|health| !crate::uptime::health::health_ok(health))
    {
        return refuse("its health page");
    }
    // A key check: a plain path, at least one expectation, asked only with
    // a sign-in that sends the key in a header (no query to add).
    if let Some(check) = &found.key_check {
        if !plain_path_ok(&check.path)
            || check.expect.is_empty()
            || check.expect.len() > MAX_PER_LIST
            || !matches!(found.sign_in, SignIn::Header { .. } | SignIn::Bearer)
        {
            return refuse("its key check");
        }
        for expected in &check.expect {
            template::check(expected).map_err(|bad| Refused(bad.0))?;
        }
    }
    Ok(())
}

/// A picture's template (widget faces, part 4): every placeholder's last
/// modifier is `encode`, and with each placeholder as a plain `x` it is a
/// path [`crate::boards::line_pictures::path_ok`] allows.
pub(super) fn picture_template_ok(template: &str) -> bool {
    let mut plain = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        plain.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            return false;
        };
        let inside = &rest[open + 1..open + close];
        if inside.contains('{') || !inside.ends_with("|encode") {
            return false;
        }
        plain.push('x');
        rest = &rest[open + close + 1..];
    }
    if rest.contains('}') {
        return false;
    }
    plain.push_str(rest);
    crate::boards::line_pictures::path_ok(&plain)
}

pub(super) fn header_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}
