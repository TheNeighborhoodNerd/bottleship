//! A board's own look (step s64, 64d, f160), Homarr's board settings
//! (dissection section 1.3): titles, colours, how solid the cards are, their
//! corners, custom CSS, and whether apps show their status. Applied in the
//! board's own stylesheet by changing the theme's tokens for that board only,
//! so every theme, light or dark, still decides everything else.
//!
//! Decided by Claude 2026-11-21: the primary colour colours the board's
//! buttons and accents, and its button words are white or near-black,
//! whichever reads better. Mid-tones near a luminance of 0.19 (`#777777`)
//! reach only about 4.4 to 1 with either, so those are refused: WCAG asks
//! 4.5 to 1 for words. Links
//! keep the theme's colour, which the theme has checked against its own
//! background in light and dark. Pictures (logo, favicon, background) come
//! with the icon picker in a later part of 64d.

use rusqlite::{Connection, OptionalExtension, params};

use super::pictures::{ATTACHMENTS, REPEATS, SIZES};
use crate::theme::contrast::{WORDS_AA, contrast};

/// How solid cards and containers are at least on a board with a picture, in
/// percent: at 75 words read at 4.5 to 1 in every theme, whatever is behind
/// (at 60 they didn't in most of the colour sets).
const LEAST_OVER_A_PICTURE: u8 = 75;
/// The longest custom CSS a board may have, in bytes (Homarr's limit too).
pub const MAX_CUSTOM_CSS_BYTES: usize = 16 * 1024;
/// Longest page or browser-tab title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardLook {
    /// Shown as the board's heading instead of its name.
    pub page_title: String,
    /// The browser tab's title.
    pub meta_title: String,
    /// `#rrggbb`, or empty for the theme's.
    pub primary_color: String,
    pub secondary_color: String,
    /// How solid the cards are, 0 to 100.
    pub opacity: u8,
    /// How solid the containers are, 0 to 100, or `None` for the usual: clear,
    /// or like the cards when those are below 100.
    pub container_opacity: Option<u8>,
    /// `xs` to `xl`, or empty for the theme's.
    pub item_radius: String,
    pub custom_css: String,
    /// No status lights on this board's apps.
    pub status_off: bool,
    /// Frame items may show other pages on this board (off until switched on).
    pub frames_on: bool,
    /// No summary at the top of this board in Default (on until turned off).
    pub top_off: bool,
    /// No glow around this board's widgets in Default (on until turned off).
    pub glow_off: bool,
    /// How the background picture is drawn ([`super::pictures`]).
    pub background_attachment: String,
    pub background_repeat: String,
    pub background_size: String,
    /// The board and the picture's version, when it has one. Only read: the
    /// picture is saved on its own.
    pub background: Option<(i64, i64)>,
}

impl Default for BoardLook {
    fn default() -> Self {
        Self {
            page_title: String::new(),
            meta_title: String::new(),
            primary_color: String::new(),
            secondary_color: String::new(),
            opacity: 100,
            container_opacity: None,
            item_radius: String::new(),
            custom_css: String::new(),
            status_off: false,
            frames_on: false,
            top_off: false,
            glow_off: false,
            background_attachment: super::pictures::ATTACHMENTS[0].to_string(),
            background_repeat: super::pictures::REPEATS[0].to_string(),
            background_size: super::pictures::SIZES[0].to_string(),
            background: None,
        }
    }
}

/// Why a look wasn't saved, with the field it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookRefused {
    TitleTooLong,
    NotAColour {
        field: &'static str,
    },
    /// Neither white nor near-black words would be readable on it.
    PrimaryUnreadable,
    OpacityOutOfRange,
    ContainerOpacityOutOfRange,
    UnknownRadius,
    CssTooBig,
    CssNotText,
}

impl LookRefused {
    pub fn field(self) -> &'static str {
        match self {
            Self::TitleTooLong => "page_title",
            Self::NotAColour { field } => field,
            Self::PrimaryUnreadable => "primary_color",
            Self::OpacityOutOfRange => "opacity",
            Self::ContainerOpacityOutOfRange => "container_opacity",
            Self::UnknownRadius => "item_radius",
            Self::CssTooBig | Self::CssNotText => "custom_css",
        }
    }
}

const RADII: &[(&str, &str)] = &[
    ("xs", "0.25rem"),
    ("sm", "0.5rem"),
    ("md", "0.75rem"),
    ("lg", "1rem"),
    ("xl", "1.5rem"),
];

/// `#RRGGBB` or `#rrggbb` as lower case, `None` for anything else. An empty
/// answer is "the theme's" and is `Some("")`.
fn colour(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Some(String::new());
    }
    let hex = typed.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| typed.to_ascii_lowercase())
}

/// The word if it is one of these, else the first.
fn one_of(word: &str, words: &[&str]) -> String {
    words
        .iter()
        .find(|known| **known == word)
        .or(words.first())
        .map_or_else(String::new, |known| (*known).to_string())
}

/// Checks and tidies a look, all problems at once.
pub fn check(look: &BoardLook) -> Result<BoardLook, Vec<LookRefused>> {
    let mut refused = Vec::new();
    let page_title = look.page_title.trim().to_string();
    let meta_title = look.meta_title.trim().to_string();
    if page_title.chars().count() > MAX_TITLE_CHARS || meta_title.chars().count() > MAX_TITLE_CHARS
    {
        refused.push(LookRefused::TitleTooLong);
    }
    let mut colour_of = |typed: &str, field: &'static str| {
        colour(typed).unwrap_or_else(|| {
            refused.push(LookRefused::NotAColour { field });
            String::new()
        })
    };
    let primary_color = colour_of(&look.primary_color, "primary_color");
    let secondary_color = colour_of(&look.secondary_color, "secondary_color");
    if !primary_color.is_empty()
        && contrast(&primary_color, button_words(&primary_color)).unwrap_or(0.0) < WORDS_AA
    {
        refused.push(LookRefused::PrimaryUnreadable);
    }
    if look.opacity > 100 {
        refused.push(LookRefused::OpacityOutOfRange);
    }
    if look.container_opacity.is_some_and(|solid| solid > 100) {
        refused.push(LookRefused::ContainerOpacityOutOfRange);
    }
    let item_radius = look.item_radius.trim().to_string();
    if !item_radius.is_empty() && !RADII.iter().any(|(key, _)| *key == item_radius) {
        refused.push(LookRefused::UnknownRadius);
    }
    if look.custom_css.len() > MAX_CUSTOM_CSS_BYTES {
        refused.push(LookRefused::CssTooBig);
    }
    if look.custom_css.contains('\0') {
        refused.push(LookRefused::CssNotText);
    }
    if refused.is_empty() {
        Ok(BoardLook {
            page_title,
            meta_title,
            primary_color,
            secondary_color,
            opacity: look.opacity,
            container_opacity: look.container_opacity,
            item_radius,
            custom_css: look.custom_css.clone(),
            status_off: look.status_off,
            frames_on: look.frames_on,
            top_off: look.top_off,
            glow_off: look.glow_off,
            background_attachment: one_of(&look.background_attachment, ATTACHMENTS),
            background_repeat: one_of(&look.background_repeat, REPEATS),
            background_size: one_of(&look.background_size, SIZES),
            background: look.background,
        })
    } else {
        Err(refused)
    }
}

pub fn read(db: &Connection, dashboard: i64) -> rusqlite::Result<Option<BoardLook>> {
    db.query_row(
        "SELECT COALESCE(page_title, ''), COALESCE(meta_title, ''), COALESCE(primary_color, ''),
                COALESCE(secondary_color, ''), opacity, COALESCE(item_radius, ''), custom_css,
                status_off, frames_on, background_attachment, background_repeat,
                background_size,
                (SELECT version FROM board_pictures WHERE dashboard_id = dashboards.id),
                top_off, container_opacity, glow_off
         FROM dashboards WHERE id = ?1",
        [dashboard],
        |row| {
            let opacity: i64 = row.get(4)?;
            let container_opacity: Option<i64> = row.get(14)?;
            let status_off: i64 = row.get(7)?;
            let frames_on: i64 = row.get(8)?;
            let top_off: i64 = row.get(13)?;
            let glow_off: i64 = row.get(15)?;
            Ok(BoardLook {
                page_title: row.get(0)?,
                meta_title: row.get(1)?,
                primary_color: row.get(2)?,
                secondary_color: row.get(3)?,
                opacity: u8::try_from(opacity.clamp(0, 100)).unwrap_or(100),
                container_opacity: container_opacity
                    .and_then(|solid| u8::try_from(solid.clamp(0, 100)).ok()),
                item_radius: row.get(5)?,
                custom_css: row.get(6)?,
                status_off: status_off == 1,
                frames_on: frames_on == 1,
                top_off: top_off == 1,
                glow_off: glow_off == 1,
                background_attachment: row.get(9)?,
                background_repeat: row.get(10)?,
                background_size: row.get(11)?,
                background: row
                    .get::<_, Option<i64>>(12)?
                    .map(|version| (dashboard, version)),
            })
        },
    )
    .optional()
}

/// Saves a checked look; `false` when the board is gone.
pub fn write(db: &Connection, dashboard: i64, look: &BoardLook) -> rusqlite::Result<bool> {
    let empty_is_null = |text: &str| (!text.is_empty()).then(|| text.to_string());
    let changed = db.execute(
        "UPDATE dashboards SET page_title = ?1, meta_title = ?2, primary_color = ?3,
             secondary_color = ?4, opacity = ?5, item_radius = ?6, custom_css = ?7,
             status_off = ?8, frames_on = ?9, background_attachment = ?10,
             background_repeat = ?11, background_size = ?12, top_off = ?13,
             container_opacity = ?14, glow_off = ?15, changes = changes + 1
         WHERE id = ?16",
        params![
            empty_is_null(&look.page_title),
            empty_is_null(&look.meta_title),
            empty_is_null(&look.primary_color),
            empty_is_null(&look.secondary_color),
            look.opacity,
            empty_is_null(&look.item_radius),
            look.custom_css,
            look.status_off,
            look.frames_on,
            one_of(&look.background_attachment, ATTACHMENTS),
            one_of(&look.background_repeat, REPEATS),
            one_of(&look.background_size, SIZES),
            look.top_off,
            look.container_opacity,
            look.glow_off,
            dashboard
        ],
    )?;
    Ok(changed == 1)
}

/// The words on a button of `background`: white or near-black, whichever
/// reads better.
fn button_words(background: &str) -> &'static str {
    let white = contrast(background, "#ffffff").unwrap_or(0.0);
    let black = contrast(background, "#0b0c0c").unwrap_or(0.0);
    if white >= black { "#ffffff" } else { "#0b0c0c" }
}

/// The page behind a board, named so that it wins from a theme's own page
/// background (Default's hid the picture). More contrast, asked for, still
/// wins from it.
const PAGE: &str = ":root:root:root:root body.on-board";

/// A rule that fills `these` with the theme's card colour, `solid` percent.
fn fill(these: &str, solid: u8) -> String {
    format!("{these}{{background:color-mix(in srgb,var(--surface) {solid}%,transparent)}}\n")
}

/// The look's part of the board's stylesheet: the theme's tokens changed
/// for `#board` only, then the board's custom CSS, last, so it can change
/// anything on the board. Only checked colours and fixed words go in before
/// the custom CSS.
pub fn css(look: &BoardLook) -> String {
    let mut tokens = String::new();
    if !look.primary_color.is_empty() {
        let words = button_words(&look.primary_color);
        tokens.push_str(&format!(
            "--accent:{p};--button:{p};--button-text:{words};",
            p = look.primary_color
        ));
    }
    if !look.secondary_color.is_empty() {
        tokens.push_str(&format!("--accent-soft:{};", look.secondary_color));
    }
    if let Some((_, size)) = RADII.iter().find(|(key, _)| *key == look.item_radius) {
        tokens.push_str(&format!("--radius:{size};"));
    }
    if look.glow_off {
        // Only Default has a glow (themes/standard/colour.css).
        tokens.push_str("--tile-glow:0%;");
    }
    if look.background.is_some() {
        // Default lets a heading stand on its mesh and a little of it through
        // the cards (themes/standard/colour.css). A picture can be any colour,
        // so words need their ground, and 100 percent is 100.
        tokens.push_str("--heading-back:var(--surface);");
        if look.opacity == 100 {
            tokens.push_str("--tile-solid:100%;");
        }
    }
    let mut css = String::new();
    if let Some((dashboard, version)) = look.background {
        // Only numbers and words from fixed lists go in. What is written
        // straight on the page gets a plain ground, so it can be read on any
        // picture. Default's plain strip behind the globe goes, or it would
        // hide the picture there.
        css.push_str(&format!(
            "{PAGE}{{background:var(--layer-0) url(\"{picture}?id={dashboard}&v={version}\") center/{size} {repeat} {attachment};--strip-back:none}}\n\
             main > :not(#board,.day,link,script,noscript,.visually-hidden){{inline-size:fit-content;max-inline-size:100%;padding:var(--s1) var(--s2);background:var(--surface);border-radius:0.5rem}}\n\
             .day-words,.site-footer nav{{inline-size:fit-content;padding:var(--s1) var(--s2);background:var(--surface);border-radius:0.5rem}}\n\
             .site-footer nav{{margin-inline:auto}}\n",
            picture = super::pictures::ADDRESS,
            size = one_of(&look.background_size, SIZES),
            repeat = one_of(&look.background_repeat, REPEATS),
            attachment = one_of(&look.background_attachment, ATTACHMENTS),
        ));
    }
    if !tokens.is_empty() {
        css.push_str(&format!("#board{{{tokens}}}\n"));
    }
    // Over a picture, never so see-through that words can't be read: what is
    // behind a card can be any colour.
    let over_a_picture = look.background.is_some();
    let at_least = |solid: u8| {
        if over_a_picture {
            solid.max(LEAST_OVER_A_PICTURE)
        } else {
            solid
        }
    };
    let cards = at_least(look.opacity);
    let own = look.container_opacity.map(at_least);
    match own {
        // The same as the cards. At 100 neither gets a rule, so a container
        // keeps the theme's look: its line and no fill.
        None => {
            if cards < 100 {
                css.push_str(&fill("#board .tile,#board .board-container", cards));
            }
        }
        Some(containers) => {
            if cards < 100 {
                css.push_str(&fill("#board .tile", cards));
            }
            css.push_str(&fill("#board .board-container", containers));
        }
    }
    if over_a_picture {
        // Nor softer words and links, nor the picture's own lines under them.
        let see_through = match own {
            None if cards < 100 => "#board .tile,#board .board-container",
            Some(containers) if cards < 100 && containers < 100 => {
                "#board .tile,#board .board-container"
            }
            Some(_) if cards < 100 => "#board .tile",
            Some(containers) if containers < 100 => "#board .board-container",
            _ => "",
        };
        if !see_through.is_empty() {
            css.push_str(&format!(
                "{see_through}{{backdrop-filter:blur(8px);--muted:var(--text)}}\n"
            ));
        }
        if cards < 100 {
            css.push_str("#board .tile a{color:var(--text)}\n");
        }
    }
    if look.status_off {
        css.push_str("#board .status{display:none}\n");
    }
    if !look.custom_css.trim().is_empty() {
        css.push_str("/* The board's own CSS */\n");
        css.push_str(&look.custom_css);
        css.push('\n');
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_checked_and_tidied() {
        let good = BoardLook {
            primary_color: " #3366FF ".into(),
            item_radius: "lg".into(),
            opacity: 80,
            ..BoardLook::default()
        };
        let checked = check(&good);
        assert_eq!(
            checked.as_ref().map(|look| look.primary_color.as_str()),
            Ok("#3366ff")
        );
        let bad = BoardLook {
            primary_color: "red".into(),
            secondary_color: "#12345".into(),
            opacity: 101,
            item_radius: "huge".into(),
            custom_css: "a\0b".into(),
            ..BoardLook::default()
        };
        assert_eq!(
            check(&bad),
            Err(vec![
                LookRefused::NotAColour {
                    field: "primary_color"
                },
                LookRefused::NotAColour {
                    field: "secondary_color"
                },
                LookRefused::OpacityOutOfRange,
                LookRefused::UnknownRadius,
                LookRefused::CssNotText,
            ])
        );
    }

    #[test]
    fn a_primary_colour_needs_readable_button_words() {
        for background in [
            "#ffffff", "#000000", "#3366ff", "#ffcc00", "#b00020", "#0b5394",
        ] {
            let look = BoardLook {
                primary_color: background.into(),
                ..BoardLook::default()
            };
            assert!(check(&look).is_ok(), "{background}");
            let words = button_words(background);
            assert!(
                contrast(background, words).unwrap_or(0.0) >= WORDS_AA,
                "{background}"
            );
        }
        // Mid-grey: about 4.4 to 1 with white and with near-black.
        let grey = BoardLook {
            primary_color: "#777777".into(),
            ..BoardLook::default()
        };
        assert_eq!(check(&grey), Err(vec![LookRefused::PrimaryUnreadable]));
    }

    /// Cards at 100, as boards are unless someone changes it: the card rules
    /// below 100 don't apply, so Default's own see-through must be off.
    #[test]
    fn headings_and_solid_cards_keep_their_ground_over_a_picture() {
        let solid = BoardLook {
            background: Some((3, 7)),
            ..BoardLook::default()
        };
        assert_eq!(solid.opacity, 100);
        assert!(
            super::css(&solid)
                .contains("#board{--heading-back:var(--surface);--tile-solid:100%;}\n")
        );
        let softer = BoardLook {
            opacity: 80,
            ..solid
        };
        let css = super::css(&softer);
        assert!(
            css.contains("#board{--heading-back:var(--surface);}\n"),
            "{css}"
        );
        assert!(css.contains("var(--surface) 80%"), "{css}");
        // The names are the ones Default reads.
        let theme = include_str!("../../themes/standard/colour.css");
        assert!(theme.contains("var(--heading-back, none)"));
        // Nor does the plain strip Default has behind the globe.
        assert!(theme.contains("var(--strip-back, var(--ground))"));
        assert!(css.contains(";--strip-back:none}"), "{css}");
        assert!(theme.contains("var(--surface) var(--tile-solid)"));
    }

    #[test]
    fn words_stay_readable_over_a_picture() {
        let look = BoardLook {
            opacity: 10,
            background: Some((3, 7)),
            background_size: "evil;}".into(),
            ..BoardLook::default()
        };
        let over = css(&look);
        assert!(
            over.contains("url(\"/dashboard/picture?id=3&v=7\") center/cover no-repeat fixed"),
            "{over}"
        );
        assert!(
            over.contains("var(--surface) 75%") && over.contains("--muted:var(--text)"),
            "{over}"
        );
        assert!(!over.contains("evil"));
        assert!(over.contains(".day-words,.site-footer nav{"), "{over}");
        // As weighty as Default's own page background, and after it.
        assert!(
            over.starts_with(":root:root:root:root body.on-board{background:"),
            "{over}"
        );
        let plain = css(&BoardLook {
            background: None,
            ..look
        });
        assert!(
            plain.contains("var(--surface) 10%") && !plain.contains("--muted"),
            "{plain}"
        );
    }

    #[test]
    fn containers_are_as_solid_as_the_cards_until_they_have_their_own() {
        // As every board was before containers had a level of their own.
        let cards = BoardLook {
            opacity: 40,
            background: Some((3, 7)),
            ..BoardLook::default()
        };
        assert!(
            css(&cards).ends_with(
                "#board .tile,#board .board-container{background:color-mix(in srgb,var(--surface) 75%,transparent)}\n\
                 #board .tile,#board .board-container{backdrop-filter:blur(8px);--muted:var(--text)}\n\
                 #board .tile a{color:var(--text)}\n"
            ),
            "{}",
            css(&cards)
        );
        // Its own level leaves the cards alone, and 100 is solid.
        for (solid, over_a_picture, wanted) in [
            (0, false, 0),
            (100, false, 100),
            (0, true, 75),
            (80, true, 80),
        ] {
            let own = css(&BoardLook {
                container_opacity: Some(solid),
                background: over_a_picture.then_some((3, 7)),
                ..BoardLook::default()
            });
            assert!(
                own.contains(&format!(
                    "#board .board-container{{background:color-mix(in srgb,var(--surface) {wanted}%"
                )) && !own.contains("#board .tile"),
                "{own}"
            );
            assert_eq!(own.contains("--muted:var(--text)"), over_a_picture, "{own}");
        }
        let both = css(&BoardLook {
            opacity: 90,
            container_opacity: Some(20),
            ..BoardLook::default()
        });
        assert!(
            both.contains("#board .tile{background:color-mix(in srgb,var(--surface) 90%")
                && both.contains(
                    "#board .board-container{background:color-mix(in srgb,var(--surface) 20%"
                ),
            "{both}"
        );
        assert_eq!(
            check(&BoardLook {
                container_opacity: Some(101),
                ..BoardLook::default()
            }),
            Err(vec![LookRefused::ContainerOpacityOutOfRange])
        );
    }

    #[test]
    fn the_stylesheet_changes_tokens_for_this_board_only_and_ends_with_its_css() {
        let look = BoardLook {
            primary_color: "#3366ff".into(),
            item_radius: "xl".into(),
            opacity: 60,
            status_off: true,
            custom_css: ".tile { letter-spacing: 1px; }".into(),
            ..BoardLook::default()
        };
        let css = css(&look);
        assert!(
            css.starts_with(
                "#board{--accent:#3366ff;--button:#3366ff;--button-text:#ffffff;--radius:1.5rem;}\n"
            ),
            "{css}"
        );
        assert!(css.contains("var(--surface) 60%"));
        assert!(css.contains("#board .status{display:none}"));
        assert!(css.trim_end().ends_with(".tile { letter-spacing: 1px; }"));
        assert_eq!(super::css(&BoardLook::default()), "");
        let no_glow = BoardLook {
            glow_off: true,
            ..BoardLook::default()
        };
        assert_eq!(super::css(&no_glow), "#board{--tile-glow:0%;}\n");
    }

    /// A tile too small for a name shows the app's picture alone, in every
    /// theme: the rule is in the site's stylesheet, not in Default's, and comes
    /// after the one that cuts a name short.
    #[test]
    fn small_app_tiles_have_no_name_in_any_theme() {
        let site = include_str!("../../static/bottleship.css");
        let (before, small) = site
            .split_once("@container (max-inline-size: 5rem) and (max-block-size: 4.5rem) {")
            .unwrap_or_default();
        assert!(before.contains(".tile-name { display: block; white-space: nowrap;"));
        let (rule, _) = small.split_once("\n}\n").unwrap_or_default();
        assert!(rule.contains(".tile-name {\n    position: absolute; inline-size: 1px;"));
    }
}
