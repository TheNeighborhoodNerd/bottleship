//! Default's globe: a real Earth behind the top of every page with the menu,
//! in the theme's colour and turning slowly
//! (2026-12-19). Set on the Look page; `static/globe.js` draws it.
//!
//! Stored as one short word (`site_looks.globe`), eight parts:
//! `on,lines,horizon,theme,100,100,on,100` for shown, style, placing,
//! colour, size, strength, turning and speed. NULL is the default. Only known words and numbers in range are taken.

/// The theme these choices belong to.
pub const THEME: &str = crate::theme::builtin::STANDARD;

/// A choice between a few words: the word stored and sent by the form.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $($variant:ident => $word:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub fn key(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|choice| choice.key() == key)
            }
        }
    };
}

words!(
    /// How the Earth is drawn.
    Style {
        Lines => "lines",
        Solid => "solid",
        Countries => "countries",
        Dots => "dots",
    }
);

words!(
    /// Where the globe sits.
    Placing {
        Horizon => "horizon",
        Rising => "rising",
        Whole => "whole",
    }
);

/// The globe's colour. Anything but the theme's own also tints the light
/// round the top of the dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colour {
    Theme,
    Blue,
    Teal,
    Green,
    Amber,
    Pink,
    Red,
    White,
    /// The owner's own `#rrggbb`.
    Own(u32),
}

impl Colour {
    /// The ready-made ones, the theme's own first.
    pub const READY: [Self; 8] = [
        Self::Theme,
        Self::Blue,
        Self::Teal,
        Self::Green,
        Self::Amber,
        Self::Pink,
        Self::Red,
        Self::White,
    ];

    /// The form's word for a ready-made colour; `own` for the owner's.
    pub fn key(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Blue => "blue",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Pink => "pink",
            Self::Red => "red",
            Self::White => "white",
            Self::Own(_) => "own",
        }
    }

    /// `#rrggbb`, or `None` for the theme's own.
    pub fn hex(self) -> Option<String> {
        let value = match self {
            Self::Theme => return None,
            Self::Blue => 0x4f_8cff,
            Self::Teal => 0x27_c5b8,
            Self::Green => 0x4c_c76a,
            Self::Amber => 0xf0_a63a,
            Self::Pink => 0xf0_6fb4,
            Self::Red => 0xf2_665c,
            Self::White => 0xcf_d6e6,
            Self::Own(value) => value,
        };
        Some(format!("#{value:06x}"))
    }

    /// A ready-made word, or the owner's own `#rrggbb`.
    pub fn parse(word: &str) -> Option<Self> {
        if let Some(ready) = Self::READY.into_iter().find(|colour| colour.key() == word) {
            return Some(ready);
        }
        let digits = word.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok().map(Self::Own)
    }

    fn stored(self) -> String {
        match self {
            Self::Own(value) => format!("#{value:06x}"),
            ready => ready.key().to_string(),
        }
    }
}

/// One slider, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slider {
    /// The form's field name.
    pub field: &'static str,
    pub min: u16,
    pub max: u16,
    pub default: u16,
}

pub const SIZE: Slider = Slider {
    field: "globe_size",
    min: 60,
    max: 150,
    default: 100,
};
pub const STRENGTH: Slider = Slider {
    field: "globe_strength",
    min: 40,
    max: 180,
    default: 100,
};
/// 100% moves the horizon's edge about 37 px a second.
pub const SPEED: Slider = Slider {
    field: "globe_speed",
    min: 25,
    max: 300,
    default: 100,
};

impl Slider {
    /// A typed or stored number, when it is whole digits within range.
    pub fn read(self, text: &str) -> Option<u16> {
        let text = text.trim();
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());
        if text.is_empty() || text.len() > 3 || !digits {
            return None;
        }
        text.parse::<u16>()
            .ok()
            .filter(|value| (self.min..=self.max).contains(value))
    }
}

/// `on` or `off`.
pub fn on_off(word: &str) -> Option<bool> {
    match word {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub fn on_off_word(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The owner's choices for the globe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Globe {
    pub show: bool,
    pub style: Style,
    pub placing: Placing,
    pub colour: Colour,
    pub size: u16,
    pub strength: u16,
    pub turn: bool,
    pub speed: u16,
}

impl Default for Globe {
    fn default() -> Self {
        Self {
            show: true,
            style: Style::Lines,
            placing: Placing::Horizon,
            colour: Colour::Theme,
            size: SIZE.default,
            strength: STRENGTH.default,
            turn: true,
            speed: SPEED.default,
        }
    }
}

impl Globe {
    /// The stored word, or `None` when any part of it is wrong.
    pub fn parse(stored: &str) -> Option<Self> {
        let mut parts = stored.split(',');
        let globe = Self {
            show: on_off(parts.next()?)?,
            style: Style::from_key(parts.next()?)?,
            placing: Placing::from_key(parts.next()?)?,
            colour: Colour::parse(parts.next()?)?,
            size: SIZE.read(parts.next()?)?,
            strength: STRENGTH.read(parts.next()?)?,
            turn: on_off(parts.next()?)?,
            speed: SPEED.read(parts.next()?)?,
        };
        // Looks saved before 2026-12-19 end in a ninth word (the old arc).
        if !matches!(parts.next(), None | Some("on" | "off")) {
            return None;
        }
        parts.next().is_none().then_some(globe)
    }

    /// The word to store: `None` for the defaults, so the column stays empty.
    pub fn stored(self) -> Option<String> {
        (self != Self::default()).then(|| {
            [
                on_off_word(self.show),
                self.style.key(),
                self.placing.key(),
                &self.colour.stored(),
                &self.size.to_string(),
                &self.strength.to_string(),
                on_off_word(self.turn),
                &self.speed.to_string(),
            ]
            .join(",")
        })
    }

    /// What `globe.js` reads from the page's body, or `None` when the
    /// owner turned the globe off: style, placing, colour, size, strength,
    /// turning, speed.
    pub fn for_page(self) -> Option<String> {
        self.show.then(|| {
            [
                self.style.key(),
                self.placing.key(),
                &self.colour.hex().unwrap_or_else(|| "theme".to_string()),
                &self.size.to_string(),
                &self.strength.to_string(),
                on_off_word(self.turn),
                &self.speed.to_string(),
            ]
            .join(",")
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_defaults_store_nothing_and_show_the_globe() {
        assert_eq!(Globe::default().stored(), None);
        assert_eq!(
            Globe::default().for_page().unwrap(),
            "lines,horizon,theme,100,100,on,100"
        );
    }

    #[test]
    fn a_stored_globe_reads_back_as_it_was() {
        let globe = Globe {
            show: false,
            style: Style::Dots,
            placing: Placing::Whole,
            colour: Colour::Own(0x00_0a0f),
            size: 60,
            strength: 180,
            turn: false,
            speed: 300,
        };
        let stored = globe.stored().unwrap();
        assert_eq!(stored, "off,dots,whole,#000a0f,60,180,off,300");
        assert_eq!(Globe::parse(&stored), Some(globe));
        // A look saved while the arc could be kept still reads.
        assert_eq!(Globe::parse(&format!("{stored},on")), Some(globe));
        assert_eq!(globe.for_page(), None);
        assert_eq!(Colour::parse("teal").unwrap().hex().unwrap(), "#27c5b8");
    }

    #[test]
    fn anything_out_of_range_or_odd_is_nothing() {
        for stored in [
            "",
            "on,lines,horizon,theme,100,100,on",
            "on,lines,horizon,theme,100,100,on,100,maybe",
            "on,lines,horizon,theme,100,100,on,100,off,1",
            "yes,lines,horizon,theme,100,100,on,100",
            "on,cubes,horizon,theme,100,100,on,100",
            "on,lines,horizon,#12345,100,100,on,100",
            "on,lines,horizon,#12345g,100,100,on,100",
            "on,lines,horizon,theme,59,100,on,100",
            "on,lines,horizon,theme,100,181,on,100",
            "on,lines,horizon,theme,100,100,on,3.5",
        ] {
            assert_eq!(Globe::parse(stored), None, "{stored}");
        }
    }
}
