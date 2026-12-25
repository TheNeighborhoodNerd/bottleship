//! The Look page's part for Default's globe (2026-12-19): what the form
//! asks, checked, and how it is drawn. `crate::theme::globe` keeps it.

use maud::{Markup, html};

use crate::theme::globe::{
    self, Colour, Globe, Placing, SIZE, SPEED, STRENGTH, Slider, Style, on_off, on_off_word,
};
use crate::web::form::FormAnswers;
use crate::web::pages::common::{answer, problem_for};
use crate::web::text::Text;
use crate::web::ui::{Choice, Problem, Ui, choices};

/// The colour the picker starts on before the owner has one of their own.
const PICKER_START: &str = "#8b7cf6";

/// The form's answers for the globe, as typed.
#[derive(Debug, Clone, Default)]
pub(super) struct GlobeForm {
    show: String,
    style: String,
    placing: String,
    /// A ready-made colour's word, or `own`.
    colour: String,
    own: String,
    size: String,
    strength: String,
    turn: String,
    speed: String,
}

impl GlobeForm {
    pub(super) fn of(globe: Globe) -> Self {
        Self {
            show: on_off_word(globe.show).to_string(),
            style: globe.style.key().to_string(),
            placing: globe.placing.key().to_string(),
            colour: globe.colour.key().to_string(),
            own: match globe.colour {
                Colour::Own(_) => globe.colour.hex(),
                _ => None,
            }
            .unwrap_or_else(|| PICKER_START.to_string()),
            size: globe.size.to_string(),
            strength: globe.strength.to_string(),
            turn: on_off_word(globe.turn).to_string(),
            speed: globe.speed.to_string(),
        }
    }

    pub(super) fn typed(answers: &FormAnswers) -> Self {
        let typed = |name: &str| answer(answers, name).to_string();
        Self {
            show: typed("globe_show"),
            style: typed("globe_style"),
            placing: typed("globe_placing"),
            colour: typed("globe_colour"),
            own: typed("globe_own").to_lowercase(),
            size: typed(SIZE.field),
            strength: typed(STRENGTH.field),
            turn: typed("globe_turn"),
            speed: typed(SPEED.field),
        }
    }

    /// The choices to store. An empty answer (a form from before these
    /// fields) is that part's default; anything else wrong is a problem.
    pub(super) fn check(&self, problems: &mut Vec<Problem>) -> Globe {
        let defaults = Globe::default();
        let mut refuse = |field, text| problems.push(Problem { field, text });
        let word = |typed: &str| (!typed.is_empty()).then(|| typed.to_string());
        let not_an_option = Text::LookChoiceNotAnOption;
        let mut switch = |field: &'static str, typed: &str, default: bool| match word(typed) {
            None => default,
            Some(typed) => on_off(&typed).unwrap_or_else(|| {
                refuse(field, not_an_option);
                default
            }),
        };
        let show = switch("globe_show", &self.show, defaults.show);
        let turn = switch("globe_turn", &self.turn, defaults.turn);
        let style = word(&self.style);
        let placing = word(&self.placing);
        let colour = word(&self.colour);

        let style = style.map_or(defaults.style, |typed| {
            Style::from_key(&typed).unwrap_or_else(|| {
                refuse("globe_style", not_an_option);
                defaults.style
            })
        });
        let placing = placing.map_or(defaults.placing, |typed| {
            Placing::from_key(&typed).unwrap_or_else(|| {
                refuse("globe_placing", not_an_option);
                defaults.placing
            })
        });
        let colour = colour.map_or(defaults.colour, |typed| {
            let picked = if typed == "own" {
                self.own
                    .starts_with('#')
                    .then(|| Colour::parse(&self.own))
                    .flatten()
            } else {
                Colour::parse(&typed).filter(|colour| !matches!(colour, Colour::Own(_)))
            };
            picked.unwrap_or_else(|| {
                refuse("globe_colour", not_an_option);
                defaults.colour
            })
        });
        let mut number = |slider: Slider, typed: &str| {
            if typed.trim().is_empty() {
                return slider.default;
            }
            slider.read(typed).unwrap_or_else(|| {
                refuse(
                    slider.field,
                    Text::LookGlobeNotInRange {
                        min: slider.min,
                        max: slider.max,
                    },
                );
                slider.default
            })
        };
        Globe {
            show,
            style,
            placing,
            colour,
            size: number(SIZE, &self.size),
            strength: number(STRENGTH, &self.strength),
            turn,
            speed: number(SPEED, &self.speed),
        }
    }

    /// The folded part of the Look form, open when Default is in use or
    /// something here has a problem.
    pub(super) fn section(&self, ui: &Ui, theme: &str, problems: &[Problem]) -> Markup {
        let on = |label| Choice { value: "on", label };
        let off = |label| Choice {
            value: "off",
            label,
        };
        let shows = [on(Text::LookGlobeShown), off(Text::LookGlobeNotShown)];
        let turns = [on(Text::LookGlobeTurns), off(Text::LookGlobeStill)];
        let styles = Style::ALL.iter().map(|style| Choice {
            value: style.key(),
            label: match style {
                Style::Lines => Text::LookGlobeLines,
                Style::Solid => Text::LookGlobeSolid,
                Style::Countries => Text::LookGlobeCountries,
                Style::Dots => Text::LookGlobeDots,
            },
        });
        let placings = Placing::ALL.iter().map(|placing| Choice {
            value: placing.key(),
            label: match placing {
                Placing::Horizon => Text::LookGlobeHorizon,
                Placing::Rising => Text::LookGlobeRising,
                Placing::Whole => Text::LookGlobeWhole,
            },
        });
        let colours: Vec<Choice> = Colour::READY
            .into_iter()
            .chain([Colour::Own(0)])
            .map(|colour| Choice {
                value: colour.key(),
                label: match colour {
                    Colour::Theme => Text::LookGlobeThemeColour,
                    Colour::Blue => Text::AccentColourBlue,
                    Colour::Teal => Text::AccentColourTeal,
                    Colour::Green => Text::AccentColourGreen,
                    Colour::Amber => Text::LookGlobeAmber,
                    Colour::Pink => Text::AccentColourPink,
                    Colour::Red => Text::AccentColourRed,
                    Colour::White => Text::LookGlobeWhite,
                    Colour::Own(_) => Text::LookGlobeOwnColour,
                },
            })
            .collect();
        let fields = [
            "globe_show",
            "globe_style",
            "globe_placing",
            "globe_colour",
            "globe_turn",
            SIZE.field,
            STRENGTH.field,
            SPEED.field,
        ];
        let open = theme == globe::THEME
            || fields
                .iter()
                .any(|field| problem_for(problems, field).is_some());
        let group = |name, legend, options: &[Choice], picked: &str| {
            html! {
                div {
                    (choices(ui, name, legend, options, picked))
                    @if let Some(problem) = problem_for(problems, name) {
                        p.field-problem { (ui.t(problem)) }
                    }
                }
            }
        };
        let slider = |slider: Slider, label: Text, value: &str| {
            let hint = format!("{}-hint", slider.field);
            html! {
                div.field.look-range {
                    label.label for=(slider.field) { (ui.t(label)) }
                    input type="range" id=(slider.field) name=(slider.field) min=(slider.min)
                        max=(slider.max) step="5" value=(value) aria-describedby=(hint);
                    output for=(slider.field) { (value) "%" }
                    p.hint id=(hint) {
                        (ui.t(Text::LookGlobeRangeHint { min: slider.min, max: slider.max, default: slider.default }))
                    }
                    @if let Some(problem) = problem_for(problems, slider.field) {
                        p.field-problem { (ui.t(problem)) }
                    }
                }
            }
        };
        html! {
            details.look-more open[open] {
                summary { (ui.t(Text::LookGlobeHeading)) }
                p.hint { (ui.t(Text::LookGlobeIntro)) }
                (group("globe_show", Text::LookGlobeShowLegend, &shows, &self.show))
                // Everything below is hidden while the globe is not shown (bottleship.css).
                div.globe-detail {
                    div.look-pair {
                        (group("globe_style", Text::LookGlobeStyleLegend, &styles.collect::<Vec<_>>(), &self.style))
                        (group("globe_placing", Text::LookGlobePlacingLegend, &placings.collect::<Vec<_>>(), &self.placing))
                    }
                    (group("globe_colour", Text::LookGlobeColourLegend, &colours, &self.colour))
                    // The colour picker is for "My own" only.
                    div.field.globe-own {
                        label.label for="globe_own" { (ui.t(Text::LookGlobeOwnLabel)) }
                        input type="color" id="globe_own" name="globe_own" value=(self.own);
                    }
                    (slider(SIZE, Text::LookGlobeSizeLabel, &self.size))
                    (slider(STRENGTH, Text::LookGlobeStrengthLabel, &self.strength))
                    (slider(SPEED, Text::LookGlobeSpeedLabel, &self.speed))
                    (group("globe_turn", Text::LookGlobeTurnLegend, &turns, &self.turn))
                }
            }
        }
    }
}
