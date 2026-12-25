//! A theme template's background picture.
//!
//! What is sent is **decoded and drawn again** as a JPEG before it is kept,
//! so hidden details (where a photo was taken, who made it) are gone before
//! it is stored or exported. Its size in pixels is read from the header
//! first, so a huge picture is refused before any of it is decoded.
//! Decoding is slow: callers run [`draw`] on a thread of its own, behind
//! [`crate::reports::images::PictureGate`].

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage};

use crate::theme::contrast::{self, WORDS_AA};
use crate::theme::look::MAX_BACKGROUND_BYTES;
use crate::theme::manifest::Palette;

/// Refused above this many pixels, before decoding.
pub const MAX_PIXELS: u64 = 40_000_000;
/// The long side is shrunk to this when larger.
pub const MAX_SIDE: u32 = 2560;
/// What every drawn picture is.
pub const KIND: &str = "image/jpeg";

/// The picture is judged in patches, this many along its long side: about
/// the thickness of a letter on a full screen, so one bright dot doesn't
/// darken the whole picture.
const PATCHES: u32 = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a PNG, JPEG or WebP picture (whatever its name says).
    NotAPicture,
    /// Over 4 MB as sent.
    TooBig,
    /// More pixels than anyone needs.
    TooLarge,
}

/// A picture ready to be kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    pub jpeg: Vec<u8>,
    pub shades: Shades,
}

/// The least and the most red, green and blue in any patch. Every patch lies
/// between the two, also after dimming, so words that read on both read
/// everywhere on the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shades {
    pub darkest: [u8; 3],
    pub brightest: [u8; 3],
}

impl Shades {
    /// As kept: the darkest, then the brightest, in hex.
    #[must_use]
    pub fn stored(self) -> String {
        self.darkest
            .iter()
            .chain(&self.brightest)
            .map(|part| format!("{part:02x}"))
            .collect()
    }

    /// Back from [`Self::stored`].
    #[must_use]
    pub fn read(stored: &str) -> Option<Self> {
        let (darkest, brightest) = stored.split_at_checked(6)?;
        Some(Self {
            darkest: parts(&["#", darkest].concat())?,
            brightest: parts(&["#", brightest].concat())?,
        })
    }
}

/// Checks and redraws a picture. See-through parts are filled with `ground`,
/// the template's background colour.
pub fn draw(bytes: &[u8], ground: [u8; 3]) -> Result<Drawn, Refused> {
    if bytes.len() > MAX_BACKGROUND_BYTES {
        return Err(Refused::TooBig);
    }
    let format = match crate::content::picture_kind(bytes) {
        Some("image/png") => ImageFormat::Png,
        Some("image/jpeg") => ImageFormat::Jpeg,
        Some("image/webp") => ImageFormat::WebP,
        _ => return Err(Refused::NotAPicture),
    };
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| Refused::NotAPicture)?;
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(Refused::TooLarge);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(256 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| Refused::NotAPicture)?;
    // A phone photo says which way is up in the details that are dropped.
    let turned = decoder.orientation().map_err(|_| Refused::NotAPicture)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| Refused::NotAPicture)?;
    picture.apply_orientation(turned);
    if picture.width().max(picture.height()) > MAX_SIDE {
        picture = picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    let flat = flattened(&picture, ground);
    let shades = shades(&flat);
    let jpeg = encoded(&flat)?;
    Ok(Drawn { jpeg, shades })
}

fn flattened(picture: &DynamicImage, ground: [u8; 3]) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.to_rgb8();
    }
    let with_alpha = picture.to_rgba8();
    RgbImage::from_fn(with_alpha.width(), with_alpha.height(), |x, y| {
        let [red, green, blue, alpha] = with_alpha.get_pixel(x, y).0;
        let part = f64::from(alpha) / 255.0;
        Rgb(blend([red, green, blue], ground, 1.0 - part))
    })
}

/// As a JPEG no bigger than a theme package may hold.
fn encoded(picture: &RgbImage) -> Result<Vec<u8>, Refused> {
    for quality in [88, 75, 60, 40] {
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, quality)
            .encode_image(picture)
            .map_err(|_| Refused::NotAPicture)?;
        if out.len() <= MAX_BACKGROUND_BYTES {
            return Ok(out);
        }
    }
    Err(Refused::TooBig)
}

fn shades(picture: &RgbImage) -> Shades {
    let long = picture.width().max(picture.height()).max(1);
    let small = if long > PATCHES {
        let side = |length: u32| (length * PATCHES / long).max(1);
        image::imageops::thumbnail(picture, side(picture.width()), side(picture.height()))
    } else {
        picture.clone()
    };
    let mut found = Shades {
        darkest: [255; 3],
        brightest: [0; 3],
    };
    for pixel in small.pixels() {
        for (part, value) in pixel.0.into_iter().enumerate() {
            found.darkest[part] = found.darkest[part].min(value);
            found.brightest[part] = found.brightest[part].max(value);
        }
    }
    found
}

/// `colour` moved `part` (0 to 1) of the way to `to`.
fn blend(colour: [u8; 3], to: [u8; 3], part: f64) -> [u8; 3] {
    std::array::from_fn(|at| {
        let mixed = f64::from(colour[at]) * (1.0 - part) + f64::from(to[at]) * part;
        // Between two bytes, so it fits one.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let byte = mixed.round().clamp(0.0, 255.0) as u8;
        byte
    })
}

/// `#rrggbb` as its three parts.
#[must_use]
pub fn parts(colour: &str) -> Option<[u8; 3]> {
    if !crate::theme::manifest::is_colour(colour) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(colour.get(at..at + 2)?, 16).ok();
    Some([part(1)?, part(3)?, part(5)?])
}

/// The least dimming, in percent, at which every word colour of `palette`
/// reads on the picture: dimming lays the background colour over it. At 100
/// only the background is left, and the palette was checked on that.
#[must_use]
pub fn least_dimming(palette: &Palette, shades: Shades) -> u8 {
    (0..100)
        .find(|percent| reads(palette, shades, *percent))
        .unwrap_or(100)
}

/// Whether every word colour reads on the picture dimmed by `percent`.
#[must_use]
pub fn reads(palette: &Palette, shades: Shades, percent: u8) -> bool {
    let Some(ground) = parts(&palette.background) else {
        return false;
    };
    let part = f64::from(percent.min(100)) / 100.0;
    let shown = |colour: [u8; 3]| {
        let [red, green, blue] = blend(colour, ground, part);
        format!("#{red:02x}{green:02x}{blue:02x}")
    };
    let (dark, bright) = (shown(shades.darkest), shown(shades.brightest));
    let light = |colour: &str| contrast::luminance(colour).unwrap_or(0.0);
    let far = |word: &str, from: &str| {
        contrast::contrast(word, from).is_some_and(|ratio| ratio >= WORDS_AA)
    };
    [
        &palette.text,
        &palette.muted,
        &palette.link,
        &palette.problem,
        &palette.done,
        &palette.important,
    ]
    .into_iter()
    .all(|word| {
        // Brighter than the brightest patch or darker than the darkest: a
        // word in between would vanish somewhere on the picture.
        let outside = light(word) > light(&bright) || light(word) < light(&dark);
        outside && far(word, &dark) && far(word, &bright)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::theme::template::colours::{Picks, palette};

    const DARK: [u8; 3] = [11, 12, 20];

    fn png(picture: DynamicImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn plain(width: u32, height: u32, colour: [u8; 3]) -> DynamicImage {
        RgbImage::from_pixel(width, height, Rgb(colour)).into()
    }

    fn dark_set() -> Palette {
        palette(Picks {
            background: "#0b0c14",
            surface: "#13151f",
            accent: "#9aa1f2",
        })
        .unwrap()
    }

    fn light_set() -> Palette {
        palette(Picks {
            background: "#f4f5f9",
            surface: "#ffffff",
            accent: "#0b5c8a",
        })
        .unwrap()
    }

    #[test]
    fn white_black_and_a_checkerboard_are_dimmed_just_enough() {
        let white = Shades {
            darkest: [255; 3],
            brightest: [255; 3],
        };
        let black = Shades {
            darkest: [0; 3],
            brightest: [0; 3],
        };
        let both = Shades {
            darkest: [0; 3],
            brightest: [255; 3],
        };
        // Already on the right side: nothing to do.
        assert_eq!(least_dimming(&light_set(), white), 0);
        assert_eq!(least_dimming(&dark_set(), black), 0);
        for (set, shades) in [
            (dark_set(), white),
            (light_set(), black),
            (dark_set(), both),
            (light_set(), both),
        ] {
            let least = least_dimming(&set, shades);
            assert!(least > 0 && least < 100, "{least}");
            assert!(reads(&set, shades, least) && !reads(&set, shades, least - 1));
            // More dimming never makes it worse.
            assert!((least..=100).all(|percent| reads(&set, shades, percent)));
        }
    }

    #[test]
    fn the_shades_are_those_of_the_picture() {
        let mut picture = RgbImage::from_pixel(400, 200, Rgb([40, 50, 60]));
        for y in 0..200 {
            for x in 200..400 {
                picture.put_pixel(x, y, Rgb([200, 180, 20]));
            }
        }
        let drawn = draw(&png(picture.into()), DARK).unwrap();
        assert_eq!(drawn.shades.darkest, [40, 50, 20]);
        assert_eq!(drawn.shades.brightest, [200, 180, 60]);
        assert_eq!(crate::content::picture_kind(&drawn.jpeg), Some(KIND));
    }

    #[test]
    fn shades_are_kept_as_text_and_read_back() {
        let shades = Shades {
            darkest: [0, 1, 255],
            brightest: [16, 32, 64],
        };
        assert_eq!(shades.stored(), "0001ff102040");
        assert_eq!(Shades::read("0001ff102040"), Some(shades));
        for bad in ["", "0001ff", "0001ff10204", "0001ff10204g", "0001ff1020400"] {
            assert_eq!(Shades::read(bad), None, "{bad}");
        }
    }

    #[test]
    fn see_through_parts_take_the_background_colour() {
        let clear: DynamicImage =
            image::RgbaImage::from_pixel(20, 20, image::Rgba([255, 255, 255, 0])).into();
        let drawn = draw(&png(clear), DARK).unwrap();
        assert_eq!((drawn.shades.darkest, drawn.shades.brightest), (DARK, DARK));
    }

    #[test]
    fn a_large_picture_is_made_smaller() {
        let drawn = draw(&png(plain(4000, 100, [9, 9, 9])), DARK).unwrap();
        let kept = image::load_from_memory(&drawn.jpeg).unwrap();
        assert_eq!((kept.width(), kept.height()), (MAX_SIDE, 64));
    }

    /// A JPEG with an Exif part: turned a quarter, and a note to find again.
    fn photo() -> Vec<u8> {
        let mut plain_jpeg = Cursor::new(Vec::new());
        plain(40, 20, [90, 90, 90])
            .write_to(&mut plain_jpeg, ImageFormat::Jpeg)
            .unwrap();
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x02".to_vec();
        // Which way is up: 6, a quarter turn.
        exif.extend_from_slice(b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0");
        // Who made it, written after the list.
        exif.extend_from_slice(b"\x01\x3b\0\x02\0\0\0\x0c\0\0\0\x26");
        exif.extend_from_slice(b"\0\0\0\0SECRETPLACE\0");
        let length = u16::try_from(exif.len() + 2).unwrap().to_be_bytes();
        let jpeg = plain_jpeg.into_inner();
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&length);
        out.extend_from_slice(&exif);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn a_photos_hidden_details_are_gone_and_it_is_the_right_way_up() {
        let sent = photo();
        let holds = |bytes: &[u8], word: &[u8]| bytes.windows(word.len()).any(|at| at == word);
        assert!(holds(&sent, b"SECRETPLACE"));
        let drawn = draw(&sent, DARK).unwrap();
        assert!(!holds(&drawn.jpeg, b"SECRETPLACE") && !holds(&drawn.jpeg, b"Exif"));
        let kept = image::load_from_memory(&drawn.jpeg).unwrap();
        assert_eq!((kept.width(), kept.height()), (20, 40));
    }

    #[test]
    fn what_is_not_a_picture_or_is_too_large_is_refused() {
        assert_eq!(draw(b"", DARK), Err(Refused::NotAPicture));
        assert_eq!(
            draw(b"<svg xmlns='http://www.w3.org/2000/svg'/>", DARK),
            Err(Refused::NotAPicture)
        );
        assert_eq!(
            draw(b"\x89PNG\r\n\x1a\nnot really", DARK),
            Err(Refused::NotAPicture)
        );
        assert_eq!(
            draw(&vec![0; MAX_BACKGROUND_BYTES + 1], DARK),
            Err(Refused::TooBig)
        );
        // Cut short: refused, not kept half grey.
        let whole = png(plain(60, 60, [1, 2, 3]));
        assert_eq!(
            draw(&whole[..whole.len() / 2], DARK),
            Err(Refused::NotAPicture)
        );
        // A header that claims 100,000 by 100,000 is refused unread.
        let mut huge = whole;
        huge[16..20].copy_from_slice(&100_000_u32.to_be_bytes());
        huge[20..24].copy_from_slice(&100_000_u32.to_be_bytes());
        let refused = draw(&huge, DARK).unwrap_err();
        assert!(matches!(refused, Refused::TooLarge | Refused::NotAPicture));
    }
}
