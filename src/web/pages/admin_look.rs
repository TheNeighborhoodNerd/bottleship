//! The Look page (roadmap step 24, `s32`; it began as the Theme page of step
//! 9): one look for every Bottleship page, chosen without writing CSS.
//!
//! The owner picks a theme, an accent colour, a font, the corners and a
//! background picture, and "Apply" makes it live at once. The decision,
//! 2026-11-20: the old Preview, draft, sample page, "Use this" and discard
//! steps made applying a theme too complicated. The safety net instead is
//! Undo: the look before the last Apply is kept, and one button puts it back.
//! An accent colour that can't be read is still refused on the form, with
//! the nearest readable one suggested. The admin's own CSS and the way out
//! when a look goes wrong live here too.

use axum::response::Response;
use maud::{Markup, html};

use crate::auth::{AdminSession, BackgroundChange, Look, LookChoice, PackageInfo, ViewMode};
use crate::theme::board::{self, Board, ChipColour, Strength};
use crate::theme::builtin;
use crate::theme::downloaded::Downloaded;
use crate::theme::globe::Globe;
use crate::theme::look::{ICONS_ONE, MAX_BACKGROUND_BYTES, accent_reads_on, nearest_readable};
use crate::theme::manifest::{Corners, FontChoice, Manifest, Motion, Palette, is_colour};
use crate::theme::top_bar::{self, TopBar};
use crate::web::form::FormAnswers;
use crate::web::pages::admin_look_globe::GlobeForm;
use crate::web::pages::admin_page_html::ai_prompt;
use crate::web::pages::common::{
    ADMIN_LOOK, ADMIN_LOOK_APPLY, ADMIN_LOOK_CSS, ADMIN_LOOK_CSS_REMOVE, ADMIN_LOOK_MORE,
    ADMIN_LOOK_MORE_REMOVE, ADMIN_LOOK_PACKAGE_PREVIEW, ADMIN_LOOK_UNDO, HOME, answer, problem_for,
    redirect, server_error, with_cookie,
};
use crate::web::text::Text;
use crate::web::theme::{
    CUSTOM_CSS_PATH, MAX_CUSTOM_CSS_BYTES, RESET_COMMAND, THEME_OFF_PATH, THEME_ON_PATH,
    plain_look_cookie,
};
use crate::web::ui::{
    Choice, FileField, InputKind, NoticeKind, Problem, TextField, Ui, choices, file_field, notice,
    page, problem_list, secondary_button, submit_button, text_field,
};
use crate::web::{Context, Posted, Uploaded, now};

/// What the form asks for, as typed (or as the look in progress has it).
#[derive(Debug, Clone, Default)]
pub(super) struct Form {
    pub theme: String,
    pub accent: String,
    /// A font's key, or `theme` for "the theme's own".
    pub font: String,
    /// A corner key, or `theme`.
    pub corners: String,
    pub motion: String,
    /// A colour set of the theme's scene (step 26), or `theme`.
    pub colour_set: String,
    /// Default's icons: `many` (its own) or `one`.
    pub icons: String,
    /// The top bar's way of naming its items: `both` (the default), `letter`
    /// or `name` (2026-12-18).
    pub top_bar: String,
    /// Cyberpunk's board (2026-12-03): four strengths in percent and the
    /// chips' colour, as typed.
    pub board_lines: String,
    pub board_chips: String,
    pub board_chip_colour: String,
    pub board_glows: String,
    pub board_runs: String,
    /// Default's globe (2026-12-19).
    pub(super) globe: GlobeForm,
}

const OWN: &str = "theme";
/// Default's icons on many colours, its own (2026-11-29).
const ICONS_MANY: &str = "many";

/// A ready-made accent colour (#257): `deep` for light pages, `pale` for dark
/// ones. `look.js` offers whichever reads on the picked theme; the box under
/// it stays what the form sends.
struct AccentPreset {
    name: Text,
    deep: &'static str,
    pale: &'static str,
}

const ACCENT_PRESETS: &[AccentPreset] = &[
    AccentPreset {
        name: Text::AccentColourRed,
        deep: "#b00900",
        pale: "#ff8d87",
    },
    AccentPreset {
        name: Text::AccentColourOrange,
        deep: "#903f00",
        pale: "#ff923e",
    },
    AccentPreset {
        name: Text::AccentColourGold,
        deep: "#6a5400",
        pale: "#ffcc00",
    },
    AccentPreset {
        name: Text::AccentColourLime,
        deep: "#3a6100",
        pale: "#77c700",
    },
    AccentPreset {
        name: Text::AccentColourGreen,
        deep: "#006522",
        pale: "#00cf45",
    },
    AccentPreset {
        name: Text::AccentColourTeal,
        deep: "#006252",
        pale: "#00c9a8",
    },
    AccentPreset {
        name: Text::AccentColourSky,
        deep: "#005f76",
        pale: "#00c2f2",
    },
    AccentPreset {
        name: Text::AccentColourBlue,
        deep: "#004bcd",
        pale: "#80aeff",
    },
    AccentPreset {
        name: Text::AccentColourIndigo,
        deep: "#2b2bff",
        pale: "#a5a5ff",
    },
    AccentPreset {
        name: Text::AccentColourPurple,
        deep: "#6f00ed",
        pale: "#c898ff",
    },
    AccentPreset {
        name: Text::AccentColourMagenta,
        deep: "#a00090",
        pale: "#ff7cf2",
    },
    AccentPreset {
        name: Text::AccentColourPink,
        deep: "#ae0046",
        pale: "#ff87b7",
    },
    AccentPreset {
        name: Text::AccentColourBrown,
        deep: "#6b4226",
        pale: "#dcb394",
    },
    AccentPreset {
        name: Text::AccentColourGrey,
        deep: "#3c4248",
        pale: "#c3cad1",
    },
];

impl Form {
    fn of(look: &Look) -> Self {
        Self {
            theme: look.theme.clone(),
            accent: look.accent.clone().unwrap_or_default(),
            font: look.font.clone().unwrap_or_else(|| OWN.to_string()),
            corners: look.corners.clone().unwrap_or_else(|| OWN.to_string()),
            motion: look.motion.clone().unwrap_or_else(|| OWN.to_string()),
            colour_set: look.colour_set.clone().unwrap_or_else(|| OWN.to_string()),
            icons: look.icons.clone().unwrap_or_else(|| ICONS_MANY.to_string()),
            top_bar: TopBar::from_stored(look.top_bar.as_deref())
                .key()
                .to_string(),
            globe: GlobeForm::of(
                look.globe
                    .as_deref()
                    .and_then(Globe::parse)
                    .unwrap_or_default(),
            ),
            ..Self::default()
        }
        .with_board(
            look.board
                .as_deref()
                .and_then(Board::parse)
                .unwrap_or_default(),
        )
    }

    /// The theme choice as the form sends it: `harbour`, or `gothic/blood-moon`.
    fn picked(&self) -> String {
        if self.colour_set.is_empty() || self.colour_set == OWN {
            self.theme.clone()
        } else {
            [self.theme.as_str(), "/", self.colour_set.as_str()].concat()
        }
    }

    /// The form with `board`'s values in its board fields.
    fn with_board(mut self, board: Board) -> Self {
        self.board_lines = board.lines.to_string();
        self.board_chips = board.chips.to_string();
        self.board_chip_colour = board.chip_colour.key().to_string();
        self.board_glows = board.glows.to_string();
        self.board_runs = board.runs.to_string();
        self
    }

    /// The theme choice is a tree (step 26): `harbour`, or a fun theme and
    /// one of its colour sets, `gothic/blood-moon`. So a colour set always
    /// comes with its own theme. A separate `colour_set` answer (a form from
    /// before the tree) still counts when the theme has no `/`.
    fn typed(answers: &FormAnswers) -> Self {
        // A theme's own Apply (#442) wins over the theme in use.
        let picked = Some(answer(answers, "apply_theme"))
            .filter(|picked| !picked.is_empty())
            .unwrap_or_else(|| answer(answers, "theme"));
        let (theme, colour_set) = match picked.split_once('/') {
            Some((theme, set)) => (theme, set),
            None => (picked, answer(answers, "colour_set")),
        };
        Self {
            theme: theme.to_string(),
            accent: answer(answers, "accent").trim().to_lowercase(),
            font: answer(answers, "font").to_string(),
            corners: answer(answers, "corners").to_string(),
            motion: answer(answers, "motion").to_string(),
            colour_set: colour_set.to_string(),
            icons: answer(answers, "icons").to_string(),
            top_bar: answer(answers, "top_bar").to_string(),
            board_lines: answer(answers, board::LINES.field).to_string(),
            board_chips: answer(answers, board::CHIPS.field).to_string(),
            board_chip_colour: answer(answers, "board_chip_colour").to_string(),
            board_glows: answer(answers, board::GLOWS.field).to_string(),
            board_runs: answer(answers, board::RUNS.field).to_string(),
            globe: GlobeForm::typed(answers),
        }
    }
}

/// A theme on offer: a built-in one or an installed package.
pub(super) struct ThemeOffer {
    pub manifest: Manifest,
    pub package: Option<PackageInfo>,
    /// From the signed list (0.0.6).
    pub downloaded: Option<Downloaded>,
}

impl ThemeOffer {
    /// Its colour sets, none for a theme without them.
    fn sets(&self) -> &[crate::theme::scene::ColourSet] {
        match (&self.downloaded, &self.package) {
            (Some(downloaded), _) => &downloaded.sets,
            (None, Some(_)) => &[],
            (None, None) => crate::theme::scene::sets(&self.manifest.key),
        }
    }

    /// Its screenshot in colour set (or side) `name`, else a small drawing
    /// in its colours.
    fn picture(&self, name: &str, colours: &Palette) -> Markup {
        if self.downloaded.is_some() {
            let src = format!(
                "{}/{}/preview/{name}.webp",
                crate::theme::downloaded::FILES_PATH,
                self.manifest.key
            );
            return html! {
                img.theme-preview.theme-picture src=(src) alt=""
                    width="500" height="300" loading="lazy" decoding="async";
            };
        }
        picture_or_drawing(&self.manifest.key, name, colours)
    }

    /// The colours an accent must read on: those of colour set `set` when
    /// this is a fun theme, or the theme's own (the first set).
    fn palette(&self, set: &str) -> &Palette {
        if let Some(set) = crate::theme::scene::chosen_of(self.sets(), None, Some(set)) {
            return &set.colours;
        }
        &self.manifest.light
    }

    /// The other side of those colours, when they have one: the theme's
    /// dark side (Default, Paper, Harbour) or a Plain set's dark half.
    fn other_side(&self, set: &str) -> Option<&Palette> {
        if let Some(set) = crate::theme::scene::chosen_of(self.sets(), None, Some(set)) {
            return set.dark.as_ref();
        }
        self.manifest.dark.as_ref()
    }

    /// Whether `accent` may be applied with colour set `set`: it reads on
    /// the theme's own side, or on its other side (#478). On the side it
    /// doesn't read on, the stylesheet uses the nearest shade of it that
    /// does ([`crate::theme::look::with_accent`]), as it always has for
    /// the dark side.
    fn accent_fits(&self, accent: &str, set: &str) -> bool {
        accent_reads_on(accent, self.palette(set))
            || self
                .other_side(set)
                .is_some_and(|other| accent_reads_on(accent, other))
    }

    /// The background and surface of those colours (comma between), then
    /// of the other side if there is one (after a semicolon), for the
    /// accent check in the browser (`look.js`).
    fn grounds(&self, set: &str) -> String {
        std::iter::once(self.palette(set))
            .chain(self.other_side(set))
            .map(|palette| [palette.background.as_str(), palette.surface.as_str()].join(","))
            .collect::<Vec<_>>()
            .join(";")
    }
}

/// Every theme that may be chosen: the built-in ones, then the packages.
pub(super) async fn offers(context: &Context) -> Result<Vec<ThemeOffer>, crate::auth::AuthError> {
    let mut offers: Vec<ThemeOffer> = builtin::all()
        .iter()
        .map(|manifest| ThemeOffer {
            manifest: manifest.clone(),
            package: None,
            downloaded: None,
        })
        .collect();
    let auth = &context.site_auth();
    for downloaded in auth.downloaded_themes().await? {
        offers.push(ThemeOffer {
            manifest: downloaded.manifest.clone(),
            package: None,
            downloaded: Some(downloaded),
        });
    }
    for package in auth.packages().await? {
        if let Some(manifest) = Manifest::parse(package.manifest.as_bytes())
            .ok()
            .filter(|manifest| manifest.key == package.key)
        {
            offers.push(ThemeOffer {
                manifest,
                package: Some(package),
                downloaded: None,
            });
        }
    }
    offers.extend(auth.templates().await?.into_iter().map(|made| ThemeOffer {
        manifest: made.manifest,
        package: None,
        downloaded: None,
    }));
    Ok(offers)
}

/// `GET /admin/theme`, `/admin/look/preview` and `/admin/look/draft`: old
/// addresses of the Look page and its preview.
pub async fn old_address(_who: AdminSession) -> Response {
    redirect(ADMIN_LOOK)
}

/// The tabs at the top of Appearance: the theme, the branding, and the theme
/// template. `current` is the address of the tab being shown.
pub fn look_tabs(ui: &Ui, current: &str) -> Markup {
    let mut all = vec![(ADMIN_LOOK, Text::LookTabTheme)];
    if ui.theme_downloads {
        all.push((ADMIN_LOOK_MORE, Text::MoreThemesTab));
    }
    all.push((
        crate::web::pages::common::ADMIN_BRANDING,
        Text::BrandingTitle,
    ));
    all.push((
        crate::web::pages::common::ADMIN_LOOK_TEMPLATE,
        Text::LookTabTemplate,
    ));
    crate::web::ui::tabs(ui, Text::LookTabsLabel, &all, current)
}

/// `GET /admin/look`.
pub async fn show(_who: AdminSession, context: Context) -> Response {
    crate::web::pages::admin_look_more::ask_behind(&context);
    let message = match context.query.get("notice") {
        Some("applied") => Some((NoticeKind::Done, Text::LookAppliedNotice)),
        Some("undone") => Some((NoticeKind::Done, Text::LookUndoneNotice)),
        Some("nothing") => Some((NoticeKind::Important, Text::LookNothingToUndoNotice)),
        Some("package_added") => Some((NoticeKind::Done, Text::PackageAddedNotice)),
        Some("package_replaced") => Some((NoticeKind::Done, Text::PackageReplacedNotice)),
        Some("package_removed") => Some((NoticeKind::Done, Text::PackageRemovedNotice)),
        Some("theme_got") => Some((NoticeKind::Done, Text::MoreThemesGotNotice)),
        Some("theme_updated") => Some((NoticeKind::Done, Text::MoreThemesUpdatedNotice)),
        Some("theme_taken") => Some((NoticeKind::Important, Text::MoreThemesTakenNotice)),
        Some("css_saved") => Some((NoticeKind::Done, Text::CustomCssSavedNotice)),
        Some("css_removed") => Some((NoticeKind::Done, Text::CustomCssRemovedNotice)),
        _ => None,
    };
    render(&context, message, &[], None, None).await
}

/// The Look page. `typed` is the form as it was sent, when it had problems;
/// `suggestion` is the nearest readable accent colour, when that was the
/// problem.
pub(super) async fn render(
    context: &Context,
    message: Option<(NoticeKind, Text)>,
    problems: &[Problem],
    typed: Option<Form>,
    suggestion: Option<String>,
) -> Response {
    let auth = &context.site_auth();
    let custom = match auth.custom_css().await {
        Err(error) => return server_error(error),
        Ok(custom) => custom,
    };
    let to_edit = match auth.look().await {
        Err(error) => return server_error(error),
        Ok(look) => look,
    };
    let can_undo = match auth.has_previous_look().await {
        Err(error) => return server_error(error),
        Ok(can_undo) => can_undo,
    };
    let offers = match offers(context).await {
        Err(error) => return server_error(error),
        Ok(offers) => offers,
    };
    let form = typed.unwrap_or_else(|| Form::of(&to_edit));

    let css_prompt =
        crate::theme::ai::css_prompt(&crate::web::theme::page_theme_css(context).await);
    let ui = Ui::current();
    let main = html! {
        (problem_list(&ui, problems))
        (crate::web::ui::page_head(&ui, &ui.t(Text::LookTitle), crate::web::ui::PageHead::lead(ui.t(Text::LookIntro)).more(ui.t(Text::LookIntroMore))))
        (look_tabs(&ui, ADMIN_LOOK))
        @if let Some((kind, text)) = message {
            (notice(&ui, kind, text))
        }
        // The safety net instead of a preview: put the last look back.
        @if can_undo {
            form.undo method="post" action=(ADMIN_LOOK_UNDO) {
                p { (ui.t(Text::LookUndoIntro)) }
                (secondary_button(&ui, Text::LookUndoButton, None))
            }
        }
        @if ui.plain_look {
            (notice(&ui, NoticeKind::Important, Text::ThemeOffHereNotice))
            p { a href=(THEME_ON_PATH) { (ui.t(Text::ThemeOnLink)) } }
        }
        // The large picture is of the look in use, not of a refused form.
        @let in_use = in_use_picture(&offers, &Form::of(&to_edit), ui.shell.mode);
        (look_form(&ui, &form, to_edit.has_background, &offers, problems, suggestion.as_deref(), in_use.as_ref()))
        // Outside the look's own form; the Remove buttons in it name these.
        @for offer in offers.iter().filter(|offer| offer.downloaded.is_some()) {
            @let key = &offer.manifest.key;
            form id=(["remove-", key.as_str()].concat()) method="post" action=(ADMIN_LOOK_MORE_REMOVE) {
                (crate::web::ui::hidden_field("theme", key))
            }
        }

        p { a href=(crate::web::pages::common::ADMIN_PLUGINS) { (ui.t(Text::LookPluginsNote)) } }

        p { a href=(crate::web::pages::common::ADMIN_LOOK_TEMPLATE) { (ui.t(Text::LookMakeYourOwn)) } }

        details.look-more.look-section open[custom.is_some() || problem_for(problems, "css_file").is_some()] {
        summary { h2 { (ui.t(Text::CustomCssHeading)) } }
        p { (ui.t(Text::CustomCssIntro)) }
        @match &custom {
            Some(css) => {
                p { (ui.t(Text::CustomCssInUse { kilobytes: css.len().div_ceil(1024) })) }
                p { a href=(CUSTOM_CSS_PATH) download="custom.css" { (ui.t(Text::CustomCssDownloadLink)) } }
                form method="post" action=(ADMIN_LOOK_CSS_REMOVE) {
                    (secondary_button(&ui, Text::RemoveCustomCssButton, None))
                }
            }
            None => { p { (ui.t(Text::CustomCssNone)) } }
        }
        form method="post" action=(ADMIN_LOOK_CSS) enctype="multipart/form-data" novalidate {
            (file_field(&ui, &FileField {
                name: "css_file",
                label: Text::CustomCssFileLabel,
                hint: Some(Text::CustomCssFileHint { kilobytes: MAX_CUSTOM_CSS_BYTES / 1024 }),
                problem: problem_for(problems, "css_file"),
                accept: ".css,text/css",
            }))
            (submit_button(&ui, Text::UploadCustomCssButton))
        }
        (ai_prompt(&ui, "css-ai", Text::CssAiSummary, Text::CssAiHint, &css_prompt))
        }

        details.look-more.look-section {
            summary { h2 { (ui.t(Text::ThemeEscapeHeading)) } }
            p { (ui.t(Text::ThemeEscapeBody)) }
            p { code { (THEME_OFF_PATH) } }
            p { code { (RESET_COMMAND) } }
        }
    };
    page(&ui, Text::LookTitle, !problems.is_empty(), main)
}

fn look_form(
    ui: &Ui,
    form: &Form,
    has_background: bool,
    offers: &[ThemeOffer],
    problems: &[Problem],
    suggestion: Option<&str>,
    in_use: Option<&InUse>,
) -> Markup {
    let any_own_font = offers.iter().any(|offer| {
        offer
            .package
            .as_ref()
            .is_some_and(|package| package.has_font)
    });
    let mut fonts = vec![
        Choice {
            value: OWN,
            label: Text::LookFontTheme,
        },
        Choice {
            value: "system",
            label: Text::LookFontSystem,
        },
        Choice {
            value: "atkinson",
            label: Text::LookFontAtkinson,
        },
        Choice {
            value: "literata",
            label: Text::LookFontLiterata,
        },
        Choice {
            value: "nunito",
            label: Text::LookFontNunito,
        },
        Choice {
            value: "geist",
            label: Text::LookFontGeist,
        },
        Choice {
            value: "opendyslexic",
            label: Text::LookFontOpenDyslexic,
        },
    ];
    if any_own_font {
        fonts.push(Choice {
            value: "own",
            label: Text::LookFontOwn,
        });
    }
    let corners = [
        Choice {
            value: OWN,
            label: Text::LookCornersTheme,
        },
        Choice {
            value: "square",
            label: Text::LookCornersSquare,
        },
        Choice {
            value: "small",
            label: Text::LookCornersSmall,
        },
        Choice {
            value: "round",
            label: Text::LookCornersRound,
        },
    ];
    let motions = [
        Choice {
            value: OWN,
            label: Text::LookMotionTheme,
        },
        Choice {
            value: "none",
            label: Text::LookMotionNone,
        },
        Choice {
            value: "sharpen",
            label: Text::LookMotionSharpen,
        },
        Choice {
            value: "glide",
            label: Text::LookMotionGlide,
        },
        Choice {
            value: "drift",
            label: Text::LookMotionDrift,
        },
        Choice {
            value: "bounce",
            label: Text::LookMotionBounce,
        },
        Choice {
            value: "fade",
            label: Text::LookMotionFade,
        },
        Choice {
            value: "sweep",
            label: Text::LookMotionSweep,
        },
        Choice {
            value: "iris",
            label: Text::LookMotionIris,
        },
        Choice {
            value: "turn",
            label: Text::LookMotionTurn,
        },
        Choice {
            value: "tide",
            label: Text::LookMotionTide,
        },
        Choice {
            value: "warp",
            label: Text::LookMotionWarp,
        },
        Choice {
            value: "glitch",
            label: Text::LookMotionGlitch,
        },
        Choice {
            value: "stamp",
            label: Text::LookMotionStamp,
        },
        Choice {
            value: "melt",
            label: Text::LookMotionMelt,
        },
        Choice {
            value: "downpour",
            label: Text::LookMotionDownpour,
        },
        Choice {
            value: "crumble",
            label: Text::LookMotionCrumble,
        },
        Choice {
            value: "pixelate",
            label: Text::LookMotionPixelate,
        },
        Choice {
            value: "dissolve",
            label: Text::LookMotionDissolve,
        },
    ];
    let chip_colours = [
        Choice {
            value: "lines",
            label: Text::LookBoardChipLines,
        },
        Choice {
            value: "neon",
            label: Text::LookBoardChipNeon,
        },
        Choice {
            value: "electric",
            label: Text::LookBoardChipElectric,
        },
    ];
    let strengths = [
        (board::LINES, Text::LookBoardLinesLabel, &form.board_lines),
        (board::CHIPS, Text::LookBoardChipsLabel, &form.board_chips),
        (board::GLOWS, Text::LookBoardGlowsLabel, &form.board_glows),
        (board::RUNS, Text::LookBoardRunsLabel, &form.board_runs),
    ];
    let board_problem = strengths
        .iter()
        .any(|(strength, _, _)| problem_for(problems, strength.field).is_some())
        || problem_for(problems, "board_chip_colour").is_some();
    let icons = [
        Choice {
            value: ICONS_MANY,
            label: Text::LookIconsMany,
        },
        Choice {
            value: ICONS_ONE,
            label: Text::LookIconsOne,
        },
    ];
    let top_bar = [
        Choice {
            value: top_bar::BOTH,
            label: Text::LookTopBarBoth,
        },
        Choice {
            value: top_bar::LETTER,
            label: Text::LookTopBarLetter,
        },
        Choice {
            value: top_bar::NAME,
            label: Text::LookTopBarName,
        },
    ];
    html! {
        form method="post" action=(ADMIN_LOOK_APPLY) enctype="multipart/form-data" novalidate {
            fieldset.field {
                legend.label { (ui.t(Text::LookThemeLegend)) }
                @if offers.iter().any(|offer| !offer.sets().is_empty()) {
                    p.hint { (ui.t(Text::LookColourSetHint)) }
                }
                @if let Some(problem) = problem_for(problems, "theme").or_else(|| problem_for(problems, "colour_set")) {
                    p.field-problem { (ui.t(problem)) }
                }
                // The theme in use, sent by the Apply button at the bottom;
                // a theme's own Apply sends `apply_theme` instead (#442).
                // look.js reads its colours for the accent check.
                input #look-theme type="hidden" name="theme" value=(form.picked())
                    data-grounds=(current_grounds(offers, form));
                // The theme in use, named and large (#469).
                @if let Some(shown) = in_use {
                    (in_use_block(ui, shown))
                }
                // Every theme in its own place, whichever is in use (#442),
                // but for any held back for later (see `builtin::HELD_BACK`)
                // unless the site is on it.
                div.theme-grid {
                    @for offer in offers.iter().filter(|offer| offer.package.is_some() || builtin::listed(&offer.manifest.key, &form.theme)) {
                        (theme_card(offer, form))
                    }
                }
            }
            (text_field(ui, &TextField {
                name: "accent",
                label: Text::LookAccentLabel,
                hint: Some(Text::LookAccentHint),
                value: &form.accent,
                problem: problem_for(problems, "accent"),
                autocomplete: "off",
                input: InputKind::Code,
            }))
            @if let Some(suggestion) = suggestion {
                p { (ui.t(Text::LookAccentSuggestion)) }
                p { code { (suggestion) } }
            }
            // The browser's live check (`look.js`) reads these; without
            // scripts the check happens when the look is applied.
            // A colour picker beside the box, shown and kept in step by
            // look.js; without scripts the box alone works (#201).
            input #accent-picker type="color" hidden aria-label=(ui.t(Text::LookAccentPickerLabel))
                value=(if form.accent.starts_with('#') && form.accent.len() == 7 { form.accent.as_str() } else { "#1a4fbf" });
            // Ready-made colours (#257), shown by look.js like the picker.
            fieldset.accent-presets #accent-presets hidden {
                legend { (ui.t(Text::LookAccentPresetsLegend)) }
                div.swatches {
                    @for preset in ACCENT_PRESETS {
                        @let name = ui.t(preset.name);
                        button.swatch type="button" aria-label=(name) title=(name) aria-pressed="false"
                            data-deep=(preset.deep) data-pale=(preset.pale) {
                            (crate::web::shell::swatch(preset.deep))
                        }
                    }
                }
            }
            div #accent-words hidden
                data-good=(ui.t(Text::LookAccentLiveGood))
                data-bad=(ui.t(Text::LookAccentLiveBad)) {}
            p #accent-live aria-live="polite" {}
            script src=(crate::web::assets::LOOK_SCRIPT_PATH) defer {}
            // Font and corners side by side on a wide screen: two short
            // lists, so the page is half as long (design review 2026-11-21).
            div.look-pair {
                div {
                    (choices(ui, "font", Text::LookFontLegend, &fonts, &form.font))
                    @if let Some(problem) = problem_for(problems, "font") {
                        p.field-problem { (ui.t(problem)) }
                    }
                }
                div {
                    (choices(ui, "corners", Text::LookCornersLegend, &corners, &form.corners))
                    // How pages move (#547).
                    div.field {
                        label.label for="motion" { (ui.t(Text::LookMotionLegend)) }
                        select #motion name="motion" {
                            @for motion in &motions {
                                option value=(motion.value) selected[motion.value == form.motion] {
                                    (ui.t(motion.label))
                                }
                            }
                        }
                    }
                    p.hint { (ui.t(Text::LookMotionHint)) }
                    @if let Some(problem) = problem_for(problems, "motion") {
                        p.field-problem { (ui.t(problem)) }
                    }
                }
            }
            // Default's icons on many colours or one (2026-11-29).
            div {
                (choices(ui, "icons", Text::LookIconsLegend, &icons, &form.icons))
                p.hint { (ui.t(Text::LookIconsHint)) }
                @if let Some(problem) = problem_for(problems, "icons") {
                    p.field-problem { (ui.t(problem)) }
                }
            }
            // How the top bar's strip names its pages and subdomains (2026-12-18).
            div {
                (choices(ui, "top_bar", Text::LookTopBarLegend, &top_bar, &form.top_bar))
                p.hint { (ui.t(Text::LookTopBarHint)) }
                @if let Some(problem) = problem_for(problems, "top_bar") {
                    p.field-problem { (ui.t(problem)) }
                }
            }
            // Default's globe (2026-12-19).
            (form.globe.section(ui, &form.theme, problems))
            // Cyberpunk's board (2026-12-03), folded away unless the
            // theme in use is Cyberpunk or one of its numbers has a problem.
            // Not there at all until that theme has been downloaded.
            @if offers.iter().any(|offer| offer.manifest.key == board::THEME) {
                details.look-more open[form.theme == board::THEME || board_problem] {
                    summary { (ui.t(Text::LookBoardHeading)) }
                    p.hint { (ui.t(Text::LookBoardIntro)) }
                    div.look-pair {
                        @for (strength, label, value) in &strengths {
                            (text_field(ui, &TextField {
                                name: strength.field,
                                label: *label,
                                hint: Some(Text::LookBoardRangeHint { max: strength.max, default: strength.default }),
                                value,
                                problem: problem_for(problems, strength.field),
                                autocomplete: "off",
                                input: InputKind::Digits,
                            }))
                        }
                    }
                    (choices(ui, "board_chip_colour", Text::LookBoardChipColourLegend, &chip_colours, &form.board_chip_colour))
                    @if let Some(problem) = problem_for(problems, "board_chip_colour") {
                        p.field-problem { (ui.t(problem)) }
                    }
                }
            }
            // Folded away until wanted; open when there is a picture or a
            // problem with one, so nothing in use is hidden.
            details.look-more open[has_background || problem_for(problems, "background").is_some()] {
                summary { (ui.t(Text::LookBackgroundHeading)) }
                p.hint { (ui.t(Text::LookBackgroundIntro)) }
                p { (ui.t(if has_background { Text::LookBackgroundCurrent } else { Text::LookBackgroundNone })) }
                (file_field(ui, &FileField {
                    name: "background",
                    label: Text::LookBackgroundFileLabel,
                    hint: Some(Text::LookBackgroundFileHint { mb: MAX_BACKGROUND_BYTES / (1024 * 1024) }),
                    problem: problem_for(problems, "background"),
                    accept: ".png,.jpg,.jpeg,.webp,image/png,image/jpeg,image/webp",
                }))
                @if has_background {
                    div.choice {
                        input type="checkbox" id="remove_background" name="remove_background" value="1";
                        label for="remove_background" { (ui.t(Text::LookBackgroundRemoveLabel)) }
                    }
                }
            }
            // Stays in view while scrolling the form.
            div.look-actions { (submit_button(ui, Text::LookApplyButton)) }
        }
    }
}

/// The colours the accent is checked on for the theme in use (#442: the
/// hidden `theme` field carries them for look.js).
fn current_grounds(offers: &[ThemeOffer], form: &Form) -> String {
    offers
        .iter()
        .find(|offer| offer.manifest.key == form.theme)
        .map(|offer| {
            offer.grounds(if form.colour_set.is_empty() {
                OWN
            } else {
                &form.colour_set
            })
        })
        .unwrap_or_default()
}

/// One theme as a full-width bar (#442): its picture, name and words, its
/// own Apply (or "In use"), and Details to open for its colour sets and the
/// rest. Plain and fun themes look and work the same. Apply sends the whole
/// form with this theme, so nothing else on the page is lost, and needs no
/// script.
fn theme_card(offer: &ThemeOffer, form: &Form) -> Markup {
    let ui = Ui::current();
    let key = offer.manifest.key.as_str();
    let sets = offer.sets();
    let this_theme = form.theme == key;
    let own = form.colour_set.is_empty() || form.colour_set == OWN;
    let shown_set = sets
        .iter()
        .find(|set| this_theme && set.key == form.colour_set)
        .or_else(|| sets.first());
    let name = offer.manifest.name.as_str();
    let mode = match (&offer.manifest.dark, shown_set) {
        // A set that is a light-and-dark pair (Plain's were, #470).
        (_, Some(set)) if set.dark.is_some() => Text::LookThemeFollowsDevice,
        (_, Some(set)) => match set.mode {
            crate::theme::scene::Mode::Dark => Text::LookThemeDark,
            crate::theme::scene::Mode::Light => Text::LookThemeLight,
        },
        (Some(_), None) => Text::LookThemeFollowsDevice,
        (None, None) if crate::theme::contrast::is_dark(&offer.manifest.light) => {
            Text::LookThemeDark
        }
        (None, None) => Text::LookThemeLight,
    };
    html! {
        div.theme-card.in-use[this_theme] id=(format!("theme-{key}")) data-theme=(key) {
            div.theme-previews {
                @match shown_set {
                    // A package's own picture, when it brings one.
                    None if offer.package.as_ref().is_some_and(|package| package.has_preview) => {
                        img.theme-preview.theme-picture src=(package_picture(offer)) alt=""
                            width="500" height="300" loading="lazy" decoding="async";
                    }
                    Some(set) => {
                        (offer.picture(&set.key, &set.colours))
                        @if let Some(dark) = &set.dark {
                            (offer.picture(&[set.key.as_str(), "-dark"].concat(), dark))
                        }
                    }
                    None => {
                        (offer.picture("light", &offer.manifest.light))
                        @if let Some(dark) = &offer.manifest.dark {
                            (offer.picture("dark", dark))
                        }
                    }
                }
            }
            div.theme-words {
                p.theme-name {
                    strong { (name) }
                    @if this_theme {
                        span.theme-in-use { (ui.t(Text::LookThemeInUse)) }
                    }
                }
                @if let Some(downloaded) = &offer.downloaded {
                    p.hint { (ui.t_with(Text::MoreThemesBy, &downloaded.about.artist)) }
                }
                p.hint { (offer.manifest.description) }
            }
            div.theme-apply {
                @if !this_theme {
                    button.button.button-secondary type="submit" name="apply_theme" value=(key) {
                        (ui.t(Text::LookThemeApply))
                        (crate::web::ui::screen_reader_context(&ui, Text::ForName, name))
                    }
                }
            }
            details.theme-more open[this_theme && !sets.is_empty()] {
                summary {
                    (ui.t(Text::LookThemeDetails))
                    (crate::web::ui::screen_reader_context(&ui, Text::ForName, name))
                }
                p.hint { (ui.t(mode)) }
                @if !sets.is_empty() {
                    p.theme-sets-heading { (ui.t(Text::LookSetsSummary { count: sets.len() })) }
                    ul.set-choices role="list" {
                        @for (index, set) in sets.iter().enumerate() {
                            @let value = format!("{key}/{}", set.key);
                            @let in_use = this_theme && (form.colour_set == set.key || (own && index == 0));
                            li.set-choice.in-use[in_use] data-theme=(value) {
                                (offer.picture(&set.key, &set.colours))
                                span.set-name { (set.name) }
                                @if in_use {
                                    span.theme-in-use { (ui.t(Text::LookThemeInUse)) }
                                } @else {
                                    button.button.button-secondary type="submit" name="apply_theme" value=(value) {
                                        (ui.t(Text::LookThemeApply))
                                        (crate::web::ui::screen_reader_context(&ui, Text::ForName, &set.name))
                                        (crate::web::ui::screen_reader_context(&ui, Text::LookThemeSetFrom, name))
                                    }
                                }
                            }
                        }
                    }
                }
                @if offer.downloaded.is_some() {
                    @let hint = ["remove-hint-", key].concat();
                    p {
                        button.button.button-secondary type="submit" form=(["remove-", key].concat()) aria-describedby=(hint) {
                            (ui.t_with(Text::MoreThemesRemove, name))
                        }
                    }
                    p.hint id=(hint) { (ui.t(Text::MoreThemesRemoveHint)) }
                }
            }
        }
    }
}

/// `POST /admin/look/apply`: the form becomes the live look at once; the
/// look it replaces is kept for Undo.
pub async fn apply(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        answers,
        file,
        too_big,
    } = uploaded;
    let background = if too_big {
        Err(Text::LookBackgroundTooBig {
            mb: MAX_BACKGROUND_BYTES / (1024 * 1024),
        })
    } else {
        background_change(file, answer(&answers, "remove_background") == "1")
    };
    let offers = match offers(&context).await {
        Err(error) => return server_error(error),
        Ok(offers) => offers,
    };
    let typed = Form::typed(&answers);
    let checked = check(&typed, &offers);
    let (choice, background) = match (checked, background) {
        (Ok(choice), Ok(background)) => (choice, background),
        (checked, background) => {
            let (mut problems, suggestion) = checked.err().unwrap_or_default();
            if let Err(text) = background {
                problems.push(Problem {
                    field: "background",
                    text,
                });
            }
            return render(&context, None, &problems, Some(typed), suggestion).await;
        }
    };
    match context
        .site_auth()
        .apply_look(&who, choice, background, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&[ADMIN_LOOK, "?notice=applied"].concat()),
    }
}

/// What the form says about the background picture: a new one (checked by
/// its first bytes: PNG, JPEG or WebP, never SVG or anything else), taking
/// it away, or leaving it as it is.
fn background_change(
    file: Option<crate::web::FileUpload>,
    remove: bool,
) -> Result<BackgroundChange, Text> {
    let Some(file) = file.filter(|file| !file.bytes.is_empty()) else {
        return Ok(if remove {
            BackgroundChange::Remove
        } else {
            BackgroundChange::Keep
        });
    };
    if file.bytes.len() > MAX_BACKGROUND_BYTES {
        return Err(Text::LookBackgroundTooBig {
            mb: MAX_BACKGROUND_BYTES / (1024 * 1024),
        });
    }
    match crate::content::picture_kind(&file.bytes) {
        Some(kind @ ("image/png" | "image/jpeg" | "image/webp")) => Ok(BackgroundChange::Set {
            kind,
            bytes: file.bytes,
        }),
        _ => Err(Text::LookBackgroundNotAPicture),
    }
}

/// Checks the form against the offers. Every value is one of a fixed list
/// or a `#rrggbb` colour: nothing else ever reaches the stylesheet.
pub(super) fn check(
    form: &Form,
    offers: &[ThemeOffer],
) -> Result<LookChoice, (Vec<Problem>, Option<String>)> {
    let mut problems = Vec::new();
    let mut suggestion = None;
    let offer = offers.iter().find(|offer| offer.manifest.key == form.theme);
    if offer.is_none() {
        problems.push(Problem {
            field: "theme",
            text: Text::LookChoiceNotAnOption,
        });
    }
    let accent = if form.accent.is_empty() {
        None
    } else if !is_colour(&form.accent) {
        problems.push(Problem {
            field: "accent",
            text: Text::LookAccentNotColour,
        });
        None
    } else {
        if let Some(offer) = offer
            && !offer.accent_fits(&form.accent, &form.colour_set)
        {
            problems.push(Problem {
                field: "accent",
                text: Text::LookAccentTooFaint,
            });
            suggestion = nearest_readable(&form.accent, offer.palette(&form.colour_set));
        }
        Some(form.accent.clone())
    };
    let font = if form.font == OWN {
        None
    } else {
        match FontChoice::from_key(&form.font) {
            Some(FontChoice::Own)
                if !offer.is_some_and(|offer| {
                    offer
                        .package
                        .as_ref()
                        .is_some_and(|package| package.has_font)
                }) =>
            {
                problems.push(Problem {
                    field: "font",
                    text: Text::PackageFontMissing,
                });
                None
            }
            Some(font) => Some(font.key().to_string()),
            None => {
                problems.push(Problem {
                    field: "font",
                    text: Text::LookChoiceNotAnOption,
                });
                None
            }
        }
    };
    let corners = if form.corners == OWN {
        None
    } else {
        match Corners::from_key(&form.corners) {
            Some(corners) => Some(corners.key().to_string()),
            None => {
                problems.push(Problem {
                    field: "corners",
                    text: Text::LookChoiceNotAnOption,
                });
                None
            }
        }
    };
    // An empty answer (a form from before this choice) is the theme's own.
    let motion = match form.motion.as_str() {
        "" | OWN => None,
        key => match Motion::from_key(key) {
            Some(motion) => Some(motion.key().to_string()),
            None => {
                problems.push(Problem {
                    field: "motion",
                    text: Text::LookChoiceNotAnOption,
                });
                None
            }
        },
    };
    // A colour set must be one of the chosen theme's (step 26). An empty
    // answer (a form from before the sets) is the theme's own.
    let colour_set = match form.colour_set.as_str() {
        "" | OWN => None,
        key => {
            if offer.is_some_and(|offer| offer.sets().iter().any(|set| set.key == key)) {
                Some(key.to_string())
            } else {
                problems.push(Problem {
                    field: "colour_set",
                    text: Text::LookColourSetNotThisTheme,
                });
                None
            }
        }
    };
    // An empty answer (a form from before this choice) is many colours.
    let icons = match form.icons.as_str() {
        "" | ICONS_MANY => None,
        ICONS_ONE => Some(ICONS_ONE.to_string()),
        _ => {
            problems.push(Problem {
                field: "icons",
                text: Text::LookChoiceNotAnOption,
            });
            None
        }
    };
    let top_bar = match form.top_bar.as_str() {
        "" | top_bar::BOTH => None,
        top_bar::LETTER => Some(top_bar::LETTER.to_string()),
        top_bar::NAME => Some(top_bar::NAME.to_string()),
        _ => {
            problems.push(Problem {
                field: "top_bar",
                text: Text::LookChoiceNotAnOption,
            });
            None
        }
    };
    let board = check_board(form, &mut problems);
    let globe = form.globe.check(&mut problems);
    if problems.is_empty() {
        Ok(LookChoice {
            theme: form.theme.clone(),
            accent,
            font,
            corners,
            motion,
            colour_set,
            icons,
            top_bar,
            board: board.stored(),
            globe: globe.stored(),
        })
    } else {
        Err((problems, suggestion))
    }
}

/// Cyberpunk's board numbers and chip colour (2026-12-03). An empty
/// answer (a form from before these fields) is that part's default.
fn check_board(form: &Form, problems: &mut Vec<Problem>) -> Board {
    let defaults = Board::default();
    let mut read = |strength: Strength, typed: &str, default: u8| {
        if typed.trim().is_empty() {
            return default;
        }
        strength.read(typed).unwrap_or_else(|| {
            problems.push(Problem {
                field: strength.field,
                text: Text::LookBoardNotInRange { max: strength.max },
            });
            default
        })
    };
    let lines = read(board::LINES, &form.board_lines, defaults.lines);
    let chips = read(board::CHIPS, &form.board_chips, defaults.chips);
    let glows = read(board::GLOWS, &form.board_glows, defaults.glows);
    let runs = read(board::RUNS, &form.board_runs, defaults.runs);
    let chip_colour = match form.board_chip_colour.as_str() {
        "" => defaults.chip_colour,
        key => ChipColour::from_key(key).unwrap_or_else(|| {
            problems.push(Problem {
                field: "board_chip_colour",
                text: Text::LookChoiceNotAnOption,
            });
            defaults.chip_colour
        }),
    };
    Board {
        lines,
        chips,
        chip_colour,
        glows,
        runs,
    }
}

/// `POST /admin/look/undo`: puts back the look from before the last Apply.
pub async fn undo(who: AdminSession, posted: Posted) -> Response {
    let context = posted.context;
    match context
        .site_auth()
        .undo_look(&who, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(true) => redirect(&[ADMIN_LOOK, "?notice=undone"].concat()),
        Ok(false) => redirect(&[ADMIN_LOOK, "?notice=nothing"].concat()),
    }
}

/// `POST /admin/look/css`: the admin's own stylesheet, as a file.
pub async fn upload_css(who: AdminSession, uploaded: Uploaded) -> Response {
    let Uploaded {
        context,
        file,
        too_big,
        ..
    } = uploaded;
    let refuse = |text| {
        [Problem {
            field: "css_file",
            text,
        }]
    };
    if too_big {
        let problem = Text::CustomCssTooBig {
            kilobytes: MAX_CUSTOM_CSS_BYTES / 1024,
        };
        return render(&context, None, &refuse(problem), None, None).await;
    }
    let Some(file) = file else {
        return render(&context, None, &refuse(Text::UploadMissing), None, None).await;
    };
    let css = match check_css(file.bytes) {
        Ok(css) => css,
        Err(problem) => return render(&context, None, &refuse(problem), None, None).await,
    };
    match context
        .site_auth()
        .set_custom_css(&who, Some(css), context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&format!("{}?notice=css_saved", ADMIN_LOOK)),
    }
}

/// A stylesheet Bottleship will serve: text, not too big, and not empty.
fn check_css(bytes: Vec<u8>) -> Result<String, Text> {
    if bytes.len() > MAX_CUSTOM_CSS_BYTES {
        return Err(Text::CustomCssTooBig {
            kilobytes: MAX_CUSTOM_CSS_BYTES / 1024,
        });
    }
    let css = String::from_utf8(bytes).map_err(|_| Text::CustomCssNotText)?;
    if css.contains('\0') {
        return Err(Text::CustomCssNotText);
    }
    if css.trim().is_empty() {
        return Err(Text::UploadMissing);
    }
    Ok(css)
}

/// `POST /admin/look/css/remove`.
pub async fn remove_css(who: AdminSession, posted: Posted) -> Response {
    let Posted { context, .. } = posted;
    match context
        .site_auth()
        .set_custom_css(&who, None, context.from, now())
        .await
    {
        Err(error) => server_error(error),
        Ok(()) => redirect(&format!("{}?notice=css_removed", ADMIN_LOOK)),
    }
}

/// `GET /theme-off`: anyone, signed in or not, can switch the look off in
/// their own browser. It changes nothing for anyone else, so it needs no
/// sign-in: it is how an admin gets back in when a look hides the forms.
/// A person's own accessibility switches stay on.
pub async fn theme_off(context: Context, headers: axum::http::HeaderMap) -> Response {
    if from_another_site(&headers) {
        return redirect(HOME);
    }
    let ui = Ui {
        plain_look: true,
        ..Ui::current()
    };
    let main = html! {
        h1 { (ui.t(Text::ThemeOffTitle)) }
        p { (ui.t(Text::ThemeOffBody)) }
        p { a href=(HOME) { (ui.t(Text::ThemeOffContinueLink)) } }
        p { a href=(THEME_ON_PATH) { (ui.t(Text::ThemeOnLink)) } }
    };
    let exposure = context
        .state
        .auth
        .exposure()
        .await
        .unwrap_or(crate::auth::Exposure::HomeNetworkOnly);
    with_cookie(
        page(&ui, Text::ThemeOffTitle, false, main),
        &plain_look_cookie(true, exposure),
    )
}

/// `GET /theme-on`: undoes [`theme_off`] in this browser.
pub async fn theme_on(context: Context, headers: axum::http::HeaderMap) -> Response {
    if from_another_site(&headers) {
        return redirect(HOME);
    }
    let exposure = context
        .state
        .auth
        .exposure()
        .await
        .unwrap_or(crate::auth::Exposure::HomeNetworkOnly);
    with_cookie(redirect(HOME), &plain_look_cookie(false, exposure))
}

/// The browser says another site sent this visit (a link or a picture on
/// another site, a subdomain's page). Switching the look on or off changes
/// a cookie, so only a visit the person made themselves (typed, a bookmark,
/// Bottleship's own link) may do it (2026-11-12 build review). Over plain
/// http browsers say nothing, and the visit is allowed: the cookie only
/// changes the look in that one browser.
fn from_another_site(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get("sec-fetch-site")
        .is_some_and(|site| matches!(site.as_bytes(), b"cross-site" | b"same-site"))
}

/// A built-in theme's screenshot (#469) when it has one, otherwise the small
/// drawing in its colours (uploaded packages, and anything not photographed
/// yet). The picture is decorative: the theme's name and words are beside it.
fn picture_or_drawing(
    theme: &str,
    name: &str,
    colours: &crate::theme::manifest::Palette,
) -> Markup {
    match crate::theme::previews::find(theme, name) {
        Some(preview) => html! {
            img.theme-preview.theme-picture src=(crate::theme::previews::address(preview)) alt=""
                width="500" height="300" loading="lazy" decoding="async";
        },
        None => crate::web::shell::theme_preview(colours),
    }
}

/// The address of a package's `preview.png` or `.webp`. It carries the time
/// the package was added, so a newer one is fetched again.
fn package_picture(offer: &ThemeOffer) -> String {
    let added = offer
        .package
        .as_ref()
        .map_or(0, |package| package.installed_at);
    let (key, added) = (offer.manifest.key.as_str(), added.to_string());
    [ADMIN_LOOK_PACKAGE_PREVIEW, "?key=", key, "&v=", &added].concat()
}

/// The theme in use, as the top of the list shows it (#469).
struct InUse {
    theme: String,
    /// The colour set's name, when one is chosen.
    set: Option<String>,
    /// The picture: the light side's, for a theme with two sides.
    src: String,
    /// The dark side's picture, for a theme with two sides.
    dark: Option<String>,
    /// Whose light or dark choice picks between the two.
    mode: ViewMode,
}

/// The screenshots of the theme and colour set in `form`, for a built-in or a
/// downloaded theme; `mode` is the light or dark choice of who is looking.
fn in_use_picture(offers: &[ThemeOffer], form: &Form, mode: ViewMode) -> Option<InUse> {
    let theme = form.theme.as_str();
    let offer = offers.iter().find(|offer| offer.manifest.key == theme)?;
    let sets = offer.sets();
    let chosen = sets.iter().find(|set| set.key == form.colour_set);
    let (light, dark) = match chosen.or_else(|| sets.first()) {
        Some(set) => (
            set.key.clone(),
            (set.dark.as_ref()).map(|_| [set.key.as_str(), "-dark"].concat()),
        ),
        None => (
            "light".to_string(),
            (offer.manifest.dark.as_ref()).map(|_| "dark".to_string()),
        ),
    };
    let address = |name: &str| -> Option<String> {
        if offer.downloaded.is_some() {
            let files = crate::theme::downloaded::FILES_PATH;
            return Some(format!("{files}/{theme}/preview/{name}.webp"));
        }
        crate::theme::previews::find(theme, name).map(crate::theme::previews::address)
    };
    Some(InUse {
        theme: offer.manifest.name.clone(),
        set: chosen.map(|set| set.name.clone()),
        src: address(&light)?,
        dark: dark.and_then(|name| address(&name)),
        mode,
    })
}

/// The line that names the theme in use, and its large picture. With two
/// sides the browser takes the one that fits; static/shell.js changes `media`
/// when the light or dark switch is pressed on this page.
fn in_use_block(ui: &Ui, shown: &InUse) -> Markup {
    let line = match &shown.set {
        Some(set) => (ui.t_with(Text::LookInUseNowSet, &shown.theme)).replacen("{}", set, 1),
        None => ui.t_with(Text::LookInUseNow, &shown.theme),
    };
    html! {
        p { (line) }
        picture {
            @if let Some(dark) = &shown.dark {
                source data-dark-side media=(crate::web::ui::dark_side_media(shown.mode)) srcset=(dark);
            }
            img.theme-picture.theme-picture-large src=(shown.src) alt=""
                width="1000" height="600" decoding="async";
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::theme::{builtin, scene};

    fn offer(key: &str) -> ThemeOffer {
        ThemeOffer {
            manifest: builtin::get(key).unwrap().clone(),
            package: None,
            downloaded: None,
        }
    }

    #[test]
    fn every_ready_made_accent_fits_every_built_in_theme_and_set() {
        // Each preset is offered in its deep or pale shade: one of them
        // must be accepted with every theme and colour set. A theme with
        // two sides takes it when it reads on either (#478: Default's
        // light grey is too dark for some deep shades; there the
        // stylesheet uses the nearest readable shade).
        for manifest in builtin::all() {
            let offer = offer(&manifest.key);
            let sets = scene::sets(&manifest.key);
            let keys = std::iter::once(OWN).chain(sets.iter().map(|set| set.key.as_str()));
            for set in keys {
                for preset in ACCENT_PRESETS {
                    assert!(
                        offer.accent_fits(preset.deep, set) || offer.accent_fits(preset.pale, set),
                        "{:?}",
                        (preset.deep, &manifest.key, set)
                    );
                }
            }
        }
    }

    #[test]
    fn a_two_sided_theme_takes_an_accent_that_reads_on_either_side() {
        // #478: Sky's deep shade can't be read on Default's light grey,
        // but its pale shade reads on the dark side, so it is accepted;
        // the light side gets a readable shade of it.
        let offers = [offer("standard")];
        let sky_pale = "#00c2f2";
        assert!(!accent_reads_on(sky_pale, &offers[0].manifest.light));
        let form = Form {
            theme: "standard".to_string(),
            accent: sky_pale.to_string(),
            font: OWN.to_string(),
            corners: OWN.to_string(),
            icons: ICONS_MANY.to_string(),
            ..Form::default()
        };
        assert!(check(&form, &offers).is_ok());
        let light = crate::theme::look::with_accent(&offers[0].manifest.light, sky_pale);
        assert!(accent_reads_on(&light.link, &offers[0].manifest.light));
        // Both sides go to the browser's check.
        assert_eq!(offers[0].grounds(OWN).matches(';').count(), 1);
    }

    #[test]
    fn the_large_picture_is_the_side_the_person_sees() {
        let offers = [offer("standard")];
        let form = Form {
            theme: "standard".to_string(),
            colour_set: OWN.to_string(),
            ..Form::default()
        };
        let ui = Ui::default();
        for (mode, media) in [
            (ViewMode::Auto, "(prefers-color-scheme:"),
            (ViewMode::Light, "media=\"not"),
            (ViewMode::Dark, "media=\"all\""),
        ] {
            let shown = in_use_picture(&offers, &form, mode).unwrap();
            assert!(shown.src.ends_with("/standard/light.webp"));
            assert!((shown.dark.as_deref()).is_some_and(|dark| dark.ends_with("/dark.webp")));
            assert_eq!(shown.set, None);
            let markup = in_use_block(&ui, &shown).into_string();
            assert!(markup.contains(media), "{markup}");
            assert!(markup.contains(&ui.t_with(Text::LookInUseNow, &offers[0].manifest.name)));
        }
    }
}
