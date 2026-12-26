//! Template pages (roadmap step 10, f80).
//!
//! An admin makes a page from a template (Help, FAQ or blank),
//! fills it in, and chooses who may see it with the same rule as websites
//! and dashboards. Bottleship draws it in the site's theme with every character
//! escaped (see [`body`] for the few marks it understands). Pictures are
//! uploaded to the page and served by Bottleship; they can't come from elsewhere.
//!
//! A visitor sees what [`PageInfo::visible_to`] allows and nothing about the
//! rest: not titles, and not even that a page exists. These pages are not
//! the uploaded websites of [`crate::sites`], which live on addresses of
//! their own.

pub mod body;

use std::net::IpAddr;

use rusqlite::{Connection, OptionalExtension};

use crate::access::{Access, Viewer, may_see};
use crate::auth::{AdminSession, AuthError, Event, GroupId, record_admin_change};
use crate::db::Db;
use crate::hub_site::HubSiteId;

/// Longest page title, in characters.
pub const MAX_TITLE_CHARS: usize = 80;
/// Longest web address name (`/p/help`), in characters.
pub const MAX_SLUG_CHARS: usize = 60;
/// Longest page description (for search engines and link previews), in
/// characters.
pub const MAX_DESCRIPTION_CHARS: usize = 300;
/// Longest page text, in bytes (about ten thousand words).
pub const MAX_BODY_BYTES: usize = 50_000;
/// Biggest picture, in bytes: 5 MB.
pub const MAX_PICTURE_BYTES: usize = 5 * 1024 * 1024;
/// Most pictures on one page.
pub const MAX_PICTURES: usize = 50;
/// Longest picture name, in characters.
pub const MAX_PICTURE_NAME_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageId(i64);

impl PageId {
    pub fn new(id: i64) -> Self {
        Self(id)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// How a page is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// Headings, text, lists and pictures, top to bottom.
    #[default]
    Plain,
    /// A list of the `#` headings at the top, each a link down the page.
    Help,
    /// Each `#` heading is a question; the text under it is the answer,
    /// opened by choosing the question.
    Faq,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Self::Help, Self::Faq, Self::Plain];

    pub fn key(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Help => "help",
            Self::Faq => "faq",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|layout| layout.key() == key)
    }

    /// Its classes on the page (`page layout-help`), for the stylesheet.
    pub fn css_class(self) -> String {
        format!("page layout-{}", self.key())
    }
}

/// A page, whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageInfo {
    pub id: PageId,
    pub title: String,
    pub slug: String,
    pub body: String,
    pub layout: Layout,
    pub draft: bool,
    pub access: Access,
    pub updated_at: i64,
    /// For search engines and link previews. Empty: the site's own.
    pub description: String,
    /// Shows its uploaded or pasted HTML, sandboxed, instead of its text
    /// (#464). The text is kept, so switching back loses nothing.
    pub html: bool,
    /// With `html`: inside the site's menu and theme (the HTML in a
    /// sandboxed frame). Otherwise full screen, the HTML alone.
    pub framed: bool,
}

impl PageInfo {
    /// Is it one to offer in a list of pages? A draft isn't, and nor is a
    /// full-screen HTML page: that is a landing page (Sign in, Welcome), with
    /// no menu of its own to come back from.
    pub fn in_menu(&self) -> bool {
        !self.draft && !(self.html && !self.framed)
    }

    /// May this visitor see the page? A draft is seen by admins only.
    /// Otherwise the page's own rule decides.
    pub fn visible_to(&self, viewer: &Viewer) -> bool {
        match viewer {
            Viewer::Admin => true,
            _ => !self.draft && may_see(&self.access.visibility(), viewer),
        }
    }
}

/// What an admin set for a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageForm {
    pub title: String,
    /// Left empty, it is made from the title.
    pub slug: String,
    pub body: String,
    pub layout: Layout,
    pub draft: bool,
    pub access: Access,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageRefused {
    TitleMissing,
    /// Too long, or holding invisible characters that change how it reads.
    TitleTooLong,
    /// No address name was typed and the title has no letters or digits to
    /// make one from.
    SlugMissing,
    SlugTooLong,
    SlugBadCharacters,
    BodyTooLong,
    DescriptionTooLong,
    /// A picture in the text has no description for people who can't see it.
    PictureNeedsDescription,
    /// The save adds a status line without the second sign-in step.
    StatusNeedsTwoStep,
    /// The save shows a page with a status line to more people, without it.
    StatusWideningNeedsTwoStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved(PageId),
    /// Another page already has that address name.
    SlugTaken,
    Refused(Vec<PageRefused>),
    /// The page was deleted while it was being edited.
    Gone,
}

/// A picture on a page, as the editing page lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureInfo {
    pub name: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureRefused {
    TooBig,
    /// Not a PNG, JPEG, GIF or WebP picture.
    NotAPicture,
    TooMany,
}

/// The title and address name once the form passes the rules, or every
/// rule it breaks.
pub fn check_form(form: &PageForm) -> Result<(String, String), Vec<PageRefused>> {
    let mut refused = Vec::new();
    let title = form.title.trim().to_string();
    if title.is_empty() {
        refused.push(PageRefused::TitleMissing);
    } else if title.chars().count() > MAX_TITLE_CHARS
        || title
            .chars()
            .any(|character| character.is_control() || is_invisible_format(character))
    {
        refused.push(PageRefused::TitleTooLong);
    }

    let typed = form.slug.trim().to_string();
    let slug = if typed.is_empty() {
        slugify(&title)
    } else {
        typed
    };
    if slug.is_empty() {
        if !refused.contains(&PageRefused::TitleMissing) {
            refused.push(PageRefused::SlugMissing);
        }
    } else if slug.chars().count() > MAX_SLUG_CHARS {
        refused.push(PageRefused::SlugTooLong);
    } else if !valid_slug(&slug) {
        refused.push(PageRefused::SlugBadCharacters);
    }

    if clean_description(&form.description).chars().count() > MAX_DESCRIPTION_CHARS {
        refused.push(PageRefused::DescriptionTooLong);
    }
    if form.body.len() > MAX_BODY_BYTES {
        refused.push(PageRefused::BodyTooLong);
    } else if body::pictures(&form.body)
        .iter()
        .any(|(_, description)| description.is_empty())
    {
        refused.push(PageRefused::PictureNeedsDescription);
    }
    if refused.is_empty() {
        Ok((title, slug))
    } else {
        Err(refused)
    }
}

/// A description made safe for a `<meta>` tag and a link preview: control
/// characters (new lines, tabs) become spaces, runs of spaces become one, and
/// the ends are trimmed.
pub fn clean_description(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() || is_invisible_format(character) {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Characters that draw nothing but change how nearby text is drawn or
/// ordered (right-to-left overrides, zero-width marks, the byte-order mark).
/// A title with one could be made to read differently on screen from what it
/// is, so titles may not hold them.
pub(crate) fn is_invisible_format(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// "Our Band & Friends!" becomes `our-band-friends`. Letters that aren't
/// plain a to z are left out, so a title with none gives an empty answer and
/// the admin is asked to type a name.
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for character in title.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-')
        .chars()
        .take(MAX_SLUG_CHARS)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

/// What kind of picture the bytes are, by their first bytes. Only the four
/// kinds browsers show safely; never SVG, which can hold scripts.
pub fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// A picture's name from the name its file had: lower case letters, digits,
/// dots, hyphens and underscores (`Our Cat.JPG` becomes `our-cat.jpg`).
pub fn picture_name(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let mut name = String::new();
    for character in base.chars() {
        let character = character.to_ascii_lowercase();
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_') {
            name.push(character);
        } else if !name.ends_with('-') && !name.is_empty() {
            name.push('-');
        }
    }
    let name = name.replace("-.", ".");
    let name: String = name
        .trim_matches(['-', '.'])
        .chars()
        .take(MAX_PICTURE_NAME_CHARS)
        .collect();
    if name.is_empty() {
        "picture".to_string()
    } else {
        name
    }
}

/// Bottleship's own pages, kept in its database.
#[derive(Clone)]
pub struct Pages {
    db: Db,
    /// The site being shown or edited: the main site unless [`Self::in_site`].
    site: HubSiteId,
}

/// Each status mark a save added or removed, under the status page's log
/// subject. A name is logged as typed; a removed mark with the page's old
/// address.
fn log_status_marks(
    db: &Connection,
    who: &AdminSession,
    (before, old_slug): (&str, &str),
    (after, slug): (&str, &str),
    now: i64,
    from: IpAddr,
) -> rusqlite::Result<()> {
    let (added, removed) = body::status_changes(before, after);
    let subject = crate::uptime::STATUS_LOG_SUBJECT;
    for key in &added {
        let entry = crate::uptime::page_mark_entry(&body::status_typed(after, key), slug);
        record_admin_change(
            db,
            now,
            who,
            Event::SettingChanged,
            subject,
            Some(("", &entry)),
            from,
        )?;
    }
    for key in &removed {
        let entry = crate::uptime::page_mark_entry(&body::status_typed(before, key), old_slug);
        record_admin_change(
            db,
            now,
            who,
            Event::SettingChanged,
            subject,
            Some((&entry, "")),
            from,
        )?;
    }
    Ok(())
}

/// How far a page reaches, widest highest: a draft and admin-only pages
/// reach no further than admins.
fn reach(draft: bool, access: &Access) -> u8 {
    if draft {
        return 0;
    }
    match access {
        Access::Admins => 0,
        Access::Groups(_) => 1,
        Access::RankAndAbove(_) => 2,
        Access::SignedIn => 3,
        Access::Everyone => 4,
    }
}

/// What a save may not do without the second sign-in step: add a status
/// line, or widen who sees a page that holds one.
fn needs_two_step(before: Option<(&str, bool, &Access)>, form: &PageForm) -> Option<PageRefused> {
    let (old_body, old_reach) = match before {
        Some((body, draft, access)) => (body, reach(draft, access)),
        None => ("", 0),
    };
    if !body::status_changes(old_body, &form.body).0.is_empty() {
        return Some(PageRefused::StatusNeedsTwoStep);
    }
    (!body::status_names(&form.body).is_empty() && reach(form.draft, &form.access) > old_reach)
        .then_some(PageRefused::StatusWideningNeedsTwoStep)
}

impl Pages {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            site: HubSiteId::MAIN,
        }
    }

    /// The same, for one site of the hub.
    pub fn in_site(mut self, site: HubSiteId) -> Self {
        self.site = site;
        self
    }

    async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db
            .call(move |connection| {
                let transaction = connection.transaction()?;
                let result = work(&transaction)?;
                transaction.commit()?;
                Ok(result)
            })
            .await
            .map_err(AuthError::Db)
    }

    /// Like `run`, on a read-only connection that runs alongside other
    /// reads and writes (issue #12). For work that changes nothing.
    async fn read<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    {
        self.db.read(work).await.map_err(AuthError::Db)
    }

    // ----- for visitors ---------------------------------------------------

    /// The pages this visitor may see, in order, without their text.
    pub async fn menu(&self, viewer: &Viewer) -> Result<Vec<PageInfo>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        self.read(move |db| {
            Ok(read_pages(db, site, Filter::All, false)?
                .into_iter()
                .filter(|page| page.visible_to(&viewer))
                .collect())
        })
        .await
    }

    /// A page by its address name, if it exists **and** this visitor may
    /// see it. A page they may not see looks exactly like one that isn't
    /// there.
    pub async fn by_slug(
        &self,
        viewer: &Viewer,
        slug: &str,
    ) -> Result<Option<PageInfo>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        let slug = slug.to_string();
        self.read(move |db| {
            Ok(read_pages(db, site, Filter::Slug(slug), true)?
                .into_iter()
                .next()
                .filter(|page| page.visible_to(&viewer)))
        })
        .await
    }

    /// A page by its number, on the same terms as [`Pages::by_slug`].
    pub async fn by_id(&self, viewer: &Viewer, id: PageId) -> Result<Option<PageInfo>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        self.read(move |db| {
            Ok(read_pages(db, site, Filter::Id(id), true)?
                .into_iter()
                .next()
                .filter(|page| page.visible_to(&viewer)))
        })
        .await
    }

    /// The pages anyone at all may read (not drafts), as `(address name,
    /// last changed)`, for the sitemap. It asks the same one access check as
    /// a stranger opening the page would meet.
    pub async fn public_pages(&self) -> Result<Vec<(String, i64)>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            Ok(read_pages(db, site, Filter::All, false)?
                .into_iter()
                .filter(|page| page.visible_to(&Viewer::Anonymous))
                .map(|page| (page.slug, page.updated_at))
                .collect())
        })
        .await
    }

    /// Is there a page with this address name at all, whoever may see it?
    pub async fn slug_exists(&self, slug: &str) -> Result<bool, AuthError> {
        let site = self.site;
        let slug = slug.to_string();
        self.read(move |db| slug_taken(db, site, &slug, None)).await
    }

    /// A picture on a page this visitor may see: its kind and bytes.
    pub async fn picture(
        &self,
        viewer: &Viewer,
        page: PageId,
        name: &str,
    ) -> Result<Option<(String, Vec<u8>)>, AuthError> {
        let site = self.site;
        let viewer = viewer.clone();
        let name = name.to_string();
        self.read(move |db| {
            let visible = read_pages(db, site, Filter::Id(page), false)?
                .into_iter()
                .next()
                .is_some_and(|info| info.visible_to(&viewer));
            if !visible {
                return Ok(None);
            }
            db.prepare(
                "SELECT content_type, data FROM page_pictures WHERE page_id = ?1 AND name = ?2",
            )?
            .query_row((page.get(), &name), |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
        })
        .await
    }

    /// The names of a page's pictures, so the page only draws ones that
    /// exist. The caller has already checked the visitor may see the page.
    pub async fn picture_names(&self, page: PageId) -> Result<Vec<String>, AuthError> {
        self.read(move |db| {
            db.prepare("SELECT name FROM page_pictures WHERE page_id = ?1 ORDER BY name")?
                .query_map([page.get()], |row| row.get(0))?
                .collect()
        })
        .await
    }

    // ----- for admins -----------------------------------------------------

    /// Every page in order, drafts too, without their text.
    pub async fn list(&self, _who: &AdminSession) -> Result<Vec<PageInfo>, AuthError> {
        let site = self.site;
        self.read(move |db| read_pages(db, site, Filter::All, false))
            .await
    }

    /// One page with its text.
    pub async fn get(
        &self,
        _who: &AdminSession,
        id: PageId,
    ) -> Result<Option<PageInfo>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            Ok(read_pages(db, site, Filter::Id(id), true)?
                .into_iter()
                .next())
        })
        .await
    }

    /// Adds a page at the end of the list.
    pub async fn create(
        &self,
        who: &AdminSession,
        form: PageForm,
        two_step: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<SaveOutcome, AuthError> {
        let site = self.site;
        let (title, slug) = match check_form(&form) {
            Ok(checked) => checked,
            Err(refused) => return Ok(SaveOutcome::Refused(refused)),
        };
        let who = who.clone();
        self.run(move |db| {
            if slug_taken(db, site, &slug, None)? {
                return Ok(SaveOutcome::SlugTaken);
            }
            if !two_step && let Some(refused) = needs_two_step(None, &form) {
                return Ok(SaveOutcome::Refused(vec![refused]));
            }
            db.prepare(
                "INSERT INTO pages
                     (title, slug, body, layout, position, draft, visibility, min_rank,
                      created_at, updated_at, description, hub_site_id)
                 VALUES (?1, ?2, ?3, ?4,
                         (SELECT COALESCE(MAX(position), 0) + 1 FROM pages WHERE hub_site_id = ?10),
                         ?5, ?6, ?7, ?8, ?8, ?9, ?10)",
            )?
            .execute((
                &title,
                &slug,
                &form.body,
                form.layout.key(),
                form.draft,
                form.access.word(),
                form.access.min_rank_word(),
                now,
                clean_description(&form.description),
                site,
            ))?;
            let id = PageId::new(db.last_insert_rowid());
            write_groups(db, id, &form.access)?;
            record_admin_change(db, now, &who, Event::PageAdded, &title, None, from)?;
            log_status_marks(db, &who, ("", ""), (&form.body, &slug), now, from)?;
            Ok(SaveOutcome::Saved(id))
        })
        .await
    }

    /// Saves changes to a page.
    pub async fn update(
        &self,
        who: &AdminSession,
        id: PageId,
        form: PageForm,
        two_step: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<SaveOutcome, AuthError> {
        let site = self.site;
        let (title, slug) = match check_form(&form) {
            Ok(checked) => checked,
            Err(refused) => return Ok(SaveOutcome::Refused(refused)),
        };
        let who = who.clone();
        self.run(move |db| {
            let Some(before) = read_pages(db, site, Filter::Id(id), true)?
                .into_iter()
                .next()
            else {
                return Ok(SaveOutcome::Gone);
            };
            if slug_taken(db, site, &slug, Some(id))? {
                return Ok(SaveOutcome::SlugTaken);
            }
            if !two_step
                && let Some(refused) =
                    needs_two_step(Some((&before.body, before.draft, &before.access)), &form)
            {
                return Ok(SaveOutcome::Refused(vec![refused]));
            }
            db.prepare(
                "UPDATE pages SET title = ?1, slug = ?2, body = ?3, layout = ?4, draft = ?5,
                                  visibility = ?6, min_rank = ?7, updated_at = ?8,
                                  description = ?10
                 WHERE id = ?9 AND hub_site_id = ?11",
            )?
            .execute((
                &title,
                &slug,
                &form.body,
                form.layout.key(),
                form.draft,
                form.access.word(),
                form.access.min_rank_word(),
                now,
                id.get(),
                clean_description(&form.description),
                site,
            ))?;
            write_groups(db, id, &form.access)?;
            new_html_secret(db, id)?;
            let old = who_can_see(db, before.draft, &before.access)?;
            let new = who_can_see(db, form.draft, &form.access)?;
            // Changing who can see a page is what an admin reviewing the log
            // most wants to find, so it is recorded as a before and after.
            let change = (old != new).then_some((old.as_str(), new.as_str()));
            record_admin_change(db, now, &who, Event::PageChanged, &title, change, from)?;
            log_status_marks(
                db,
                &who,
                (&before.body, &before.slug),
                (&form.body, &slug),
                now,
                from,
            )?;
            Ok(SaveOutcome::Saved(id))
        })
        .await
    }

    /// Moves a page up, down or to a place in the list. Returns false if gone.
    pub async fn move_page(
        &self,
        _who: &AdminSession,
        id: PageId,
        step: crate::order::Step,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        self.run(move |db| {
            let mut order: Vec<PageId> = read_pages(db, site, Filter::All, false)?
                .into_iter()
                .map(|page| page.id)
                .collect();
            let Some(at) = order.iter().position(|page| *page == id) else {
                return Ok(false);
            };
            if step.apply(&mut order, at) {
                let mut update = db
                    .prepare("UPDATE pages SET position = ?1 WHERE id = ?2 AND hub_site_id = ?3")?;
                for (position, page) in (1_i64..).zip(&order) {
                    update.execute((position, page.get(), site))?;
                }
            }
            Ok(true)
        })
        .await
    }

    /// Deletes a page and its pictures. Returns false if it was gone.
    /// Whether a page shows its HTML (#464), and whether inside the site's
    /// menu or full screen. False if the page is gone.
    pub async fn set_html(
        &self,
        who: &AdminSession,
        id: PageId,
        html: bool,
        framed: bool,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        let who = who.clone();
        self.run(move |db| {
            let Some(page) = read_pages(db, site, Filter::Id(id), false)?
                .into_iter()
                .next()
            else {
                return Ok(false);
            };
            if page.html == html && page.framed == framed {
                return Ok(true);
            }
            db.prepare(
                "UPDATE pages SET html = ?1, framed = ?2, updated_at = ?3
                 WHERE id = ?4 AND hub_site_id = ?5",
            )?
            .execute((html, framed, now, id.get(), site))?;
            new_html_secret(db, id)?;
            let shown = |html: bool, framed: bool| match (html, framed) {
                (false, _) => "text",
                (true, true) => "html",
                (true, false) => "html full screen",
            };
            let change = Some((shown(page.html, page.framed), shown(html, framed)));
            record_admin_change(db, now, &who, Event::PageChanged, &page.title, change, from)?;
            Ok(true)
        })
        .await
    }

    pub async fn delete(
        &self,
        who: &AdminSession,
        id: PageId,
        from: IpAddr,
        now: i64,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        let who = who.clone();
        self.run(move |db| {
            let Some(page) = read_pages(db, site, Filter::Id(id), false)?
                .into_iter()
                .next()
            else {
                return Ok(false);
            };
            db.prepare("DELETE FROM pages WHERE id = ?1 AND hub_site_id = ?2")?
                .execute((id.get(), site))?;
            record_admin_change(db, now, &who, Event::PageDeleted, &page.title, None, from)?;
            Ok(true)
        })
        .await
    }

    /// The pictures on a page, by name.
    pub async fn pictures(
        &self,
        _who: &AdminSession,
        id: PageId,
    ) -> Result<Vec<PictureInfo>, AuthError> {
        let site = self.site;
        self.read(move |db| {
            if read_pages(db, site, Filter::Id(id), false)?.is_empty() {
                return Ok(Vec::new());
            }
            db.prepare(
                "SELECT name, length(data) FROM page_pictures WHERE page_id = ?1 ORDER BY name",
            )?
            .query_map([id.get()], |row| {
                Ok(PictureInfo {
                    name: row.get(0)?,
                    bytes: row.get::<_, i64>(1)?.try_into().unwrap_or(0),
                })
            })?
            .collect()
        })
        .await
    }

    /// Adds a picture to a page, replacing one of the same name. Returns the
    /// name it was given, `Ok(Ok(None))` if the page is gone.
    pub async fn add_picture(
        &self,
        _who: &AdminSession,
        id: PageId,
        file_name: &str,
        bytes: Vec<u8>,
        now: i64,
    ) -> Result<Result<Option<String>, PictureRefused>, AuthError> {
        let site = self.site;
        if bytes.len() > MAX_PICTURE_BYTES {
            return Ok(Err(PictureRefused::TooBig));
        }
        let Some(kind) = picture_kind(&bytes) else {
            return Ok(Err(PictureRefused::NotAPicture));
        };
        let name = picture_name(file_name);
        self.run(move |db| {
            if read_pages(db, site, Filter::Id(id), false)?.is_empty() {
                return Ok(Ok(None));
            }
            let (count, replacing): (usize, bool) = db
                .prepare(
                    "SELECT COUNT(*), COALESCE(SUM(name = ?2), 0) > 0
                     FROM page_pictures WHERE page_id = ?1",
                )?
                .query_row((id.get(), &name), |row| {
                    Ok((
                        row.get::<_, i64>(0)?.try_into().unwrap_or(usize::MAX),
                        row.get(1)?,
                    ))
                })?;
            if count >= MAX_PICTURES && !replacing {
                return Ok(Err(PictureRefused::TooMany));
            }
            db.prepare(
                "INSERT INTO page_pictures (page_id, name, content_type, data, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (page_id, name) DO UPDATE SET
                     content_type = excluded.content_type, data = excluded.data,
                     created_at = excluded.created_at",
            )?
            .execute((id.get(), &name, kind, &bytes, now))?;
            Ok(Ok(Some(name)))
        })
        .await
    }

    /// Removes a picture. Returns false if there was no such picture.
    pub async fn delete_picture(
        &self,
        _who: &AdminSession,
        id: PageId,
        name: &str,
    ) -> Result<bool, AuthError> {
        let site = self.site;
        let name = name.to_string();
        self.run(move |db| {
            if read_pages(db, site, Filter::Id(id), false)?.is_empty() {
                return Ok(false);
            }
            Ok(db
                .prepare("DELETE FROM page_pictures WHERE page_id = ?1 AND name = ?2")?
                .execute((id.get(), &name))?
                > 0)
        })
        .await
    }
}

// ----- reading and writing --------------------------------------------------------

enum Filter {
    All,
    Id(PageId),
    Slug(String),
}

/// Gives a page's HTML a new secret folder name (#464), so an address
/// handed out before a save (perhaps to someone who may no longer see the
/// page) stops working. SQLite's random numbers come from the system's.
fn new_html_secret(db: &Connection, id: PageId) -> rusqlite::Result<()> {
    db.prepare("UPDATE page_versions SET secret = lower(hex(randomblob(16))) WHERE page_id = ?1")?
        .execute([id.get()])?;
    Ok(())
}

type PageRow = (
    i64,
    String,
    String,
    String,
    String,
    bool,
    String,
    String,
    i64,
    String,
    bool,
    bool,
);

/// Pages in order, with or without their text (a page can hold 50,000
/// bytes, and lists don't need it).
fn read_pages(
    db: &Connection,
    site: HubSiteId,
    filter: Filter,
    with_body: bool,
) -> rusqlite::Result<Vec<PageInfo>> {
    let body = if with_body { "body" } else { "''" };
    let (condition, value) = match &filter {
        Filter::All => ("(1 = 1 OR ?1 IS NULL)", None),
        Filter::Id(id) => ("(id = ?1)", Some(id.get().to_string())),
        Filter::Slug(slug) => ("(slug = ?1)", Some(slug.clone())),
    };
    let rows: Vec<PageRow> = db
        .prepare(&format!(
            "SELECT id, title, slug, {body}, layout, draft, visibility, min_rank, updated_at,
                    description, html, framed
             FROM pages WHERE hub_site_id = ?2 AND {condition} ORDER BY position, id"
        ))?
        .query_map((value, site), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut pages = Vec::with_capacity(rows.len());
    for (
        id,
        title,
        slug,
        body,
        layout,
        draft,
        word,
        min_rank,
        updated_at,
        description,
        html,
        framed,
    ) in rows
    {
        let groups = db
            .prepare("SELECT group_id FROM page_groups WHERE page_id = ?1 ORDER BY group_id")?
            .query_map([id], |row| row.get(0).map(GroupId::new))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        pages.push(PageInfo {
            id: PageId::new(id),
            title,
            slug,
            body,
            layout: Layout::from_key(&layout).unwrap_or_default(),
            draft,
            access: Access::from_words(&word, &min_rank, groups),
            updated_at,
            description,
            html,
            framed,
        });
    }
    Ok(pages)
}

fn slug_taken(
    db: &Connection,
    site: HubSiteId,
    slug: &str,
    except: Option<PageId>,
) -> rusqlite::Result<bool> {
    db.prepare(
        "SELECT EXISTS (SELECT 1 FROM pages
                        WHERE slug = ?1 AND id != ?2 AND hub_site_id = ?3)",
    )?
    .query_row((slug, except.map_or(-1, PageId::get), site), |row| {
        row.get(0)
    })
}

fn write_groups(db: &Connection, page: PageId, access: &Access) -> rusqlite::Result<()> {
    db.prepare("DELETE FROM page_groups WHERE page_id = ?1")?
        .execute([page.get()])?;
    if let Access::Groups(groups) = access {
        let mut add = db.prepare(
            "INSERT OR IGNORE INTO page_groups (page_id, group_id)
             SELECT ?1, id FROM groups WHERE id = ?2",
        )?;
        for group in groups {
            add.execute((page.get(), group.get()))?;
        }
    }
    Ok(())
}

/// A short phrase for the activity log, naming groups so a change from one
/// group to another shows.
fn who_can_see(db: &Connection, draft: bool, access: &Access) -> rusqlite::Result<String> {
    if draft {
        return Ok("admins only (draft)".to_string());
    }
    Ok(match access {
        Access::Everyone => "everyone".to_string(),
        Access::SignedIn => "signed-in people".to_string(),
        Access::RankAndAbove(rank) => format!("{}s and above", rank.name()),
        Access::Admins => "admins only".to_string(),
        Access::Groups(ids) => {
            let mut names = Vec::new();
            for id in ids {
                let name: Option<String> = db
                    .prepare("SELECT name FROM groups WHERE id = ?1")?
                    .query_row([id.get()], |row| row.get(0))
                    .optional()?;
                names.extend(name);
            }
            names.sort();
            if names.is_empty() {
                "no group (admins only)".to_string()
            } else {
                format!("groups: {}", names.join(", "))
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Rank;

    fn form(title: &str, slug: &str, body: &str) -> PageForm {
        PageForm {
            title: title.to_string(),
            slug: slug.to_string(),
            body: body.to_string(),
            layout: Layout::Plain,
            draft: false,
            access: Access::SignedIn,
            description: String::new(),
        }
    }

    #[test]
    fn addresses_are_made_from_titles() {
        assert_eq!(slugify("Our Band & Friends!"), "our-band-friends");
        assert_eq!(slugify("  Help  "), "help");
        assert_eq!(slugify("Ünïcödé"), "n-c-d");
        assert_eq!(slugify("日本"), "");
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        assert_eq!(
            check_form(&form("", "Bad Slug", &"x".repeat(MAX_BODY_BYTES + 1))),
            Err(vec![
                PageRefused::TitleMissing,
                PageRefused::SlugBadCharacters,
                PageRefused::BodyTooLong
            ])
        );
        assert_eq!(
            check_form(&form("日本", "", "")),
            Err(vec![PageRefused::SlugMissing])
        );
        assert_eq!(
            check_form(&form("Evil\u{202E}txt", "", "")),
            Err(vec![PageRefused::TitleTooLong])
        );
        assert_eq!(
            check_form(&form("Cats", "", "![](cat.jpg)")),
            Err(vec![PageRefused::PictureNeedsDescription])
        );
        assert_eq!(
            check_form(&form(" Help ", "", "![A sleeping cat](cat.jpg)")),
            Ok(("Help".to_string(), "help".to_string()))
        );
    }

    #[test]
    fn drafts_are_for_admins_only() {
        let mut page = PageInfo {
            id: PageId::new(1),
            title: "Help".into(),
            slug: "help".into(),
            body: String::new(),
            layout: Layout::Help,
            draft: true,
            access: Access::Everyone,
            updated_at: 0,
            description: String::new(),
            html: false,
            framed: true,
        };
        let user = Viewer::Member {
            rank: Rank::User,
            groups: Vec::new(),
        };
        assert!(!page.visible_to(&Viewer::Anonymous));
        assert!(!page.visible_to(&user));
        assert!(page.visible_to(&Viewer::Admin));
        page.draft = false;
        assert!(page.visible_to(&Viewer::Anonymous));
    }

    #[test]
    fn only_four_kinds_of_picture_are_taken() {
        assert_eq!(picture_kind(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(picture_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(picture_kind(b"GIF89a..."), Some("image/gif"));
        assert_eq!(picture_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_kind(b"<svg onload=alert(1)>"), None);
        assert_eq!(picture_kind(b"<html>"), None);
        assert_eq!(picture_kind(b""), None);
    }

    #[test]
    fn picture_names_are_tidied() {
        assert_eq!(picture_name("Our Cat.JPG"), "our-cat.jpg");
        assert_eq!(picture_name("C:\\Users\\me\\photo (1).png"), "photo-1.png");
        assert_eq!(picture_name("../../etc/passwd"), "passwd");
        assert_eq!(picture_name("???"), "picture");
    }
}
