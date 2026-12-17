//! Logos that are too dark for a dark page (GitHub's black mark, Radarr's
//! dark ring). Homarr leaves them as they are and they vanish; Bottleship
//! draws a light copy of those, and only those, for dark pages: their black
//! and grey parts change places with white, and their colours stay.
//!
//! Which kept icons are too dark is worked out when Bottleship starts and
//! when an icon is kept, and held in memory ([`is_dark`]), so a page needs no
//! picture read to be drawn. The light copy is made when it is asked for.

use std::collections::HashSet;
use std::io::Cursor;
use std::sync::{LazyLock, RwLock};

use image::{DynamicImage, ImageReader, Limits, RgbaImage};

use super::Icons;

/// The widest and tallest icon read.
const MOST_PIXELS: u32 = 2048;
/// A part this dark (relative luminance) can't be seen on a dark card.
const TOO_DARK: f32 = 0.05;

/// The icon words (`selfhst:github`, `upload:4`) of the kept icons that are
/// too dark. Only ever names a picture: nothing is shown or allowed by it.
static DARK: LazyLock<RwLock<HashSet<String>>> = LazyLock::new(RwLock::default);

/// Whether the kept icon `word` needs its light copy on a dark page.
pub fn is_dark(word: &str) -> bool {
    DARK.read().is_ok_and(|dark| dark.contains(word))
}

/// Looks at a kept icon and remembers whether it is too dark. CPU work: call
/// it off the request threads.
pub fn look_at(word: &str, picture: &[u8]) {
    let too_dark = read(picture).is_some_and(|pixels| too_dark(&pixels));
    if let Ok(mut dark) = DARK.write() {
        if too_dark {
            dark.insert(word.to_string());
        } else {
            dark.remove(word);
        }
    }
}

fn read(picture: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(picture))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MOST_PIXELS);
    limits.max_image_height = Some(MOST_PIXELS);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.to_rgba8())
}

/// How bright a colour looks, 0 to 1.
fn brightness(pixel: [u8; 4]) -> f32 {
    let line = |part: u8| (f32::from(part) / 255.0).powf(2.2);
    0.2126 * line(pixel[0]) + 0.7152 * line(pixel[1]) + 0.0722 * line(pixel[2])
}

/// More than half of what is seen is too dark, and it is a shape on nothing:
/// a picture that fills its square brings its own background.
fn too_dark(pixels: &RgbaImage) -> bool {
    let (mut seen, mut dark) = (0_u64, 0_u64);
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, pixel) in pixels.enumerate_pixels() {
        if pixel.0[3] < 128 {
            continue;
        }
        seen += 1;
        dark += u64::from(brightness(pixel.0) < TOO_DARK);
        (left, top) = (left.min(x), top.min(y));
        (right, bottom) = (right.max(x), bottom.max(y));
    }
    if seen == 0 {
        return false;
    }
    let room = u64::from(right - left + 1) * u64::from(bottom - top + 1);
    dark * 2 > seen && seen * 10 < room * 9
}

/// The light copy of a picture, as a PNG. CPU work, as [`look_at`].
pub fn light_copy(picture: &[u8]) -> Option<Vec<u8>> {
    let mut pixels = read(picture)?;
    for pixel in pixels.pixels_mut() {
        let [red, green, blue, _] = pixel.0.map(i32::from);
        let (high, low) = (red.max(green).max(blue), red.min(green).min(blue));
        // Full change for a grey, none for a strong colour, in between for
        // what is in between (the soft edge where the two meet).
        let keep = (high - low - 64).clamp(0, 64);
        let change = (255 - high - low) * (64 - keep) / 64;
        for part in &mut pixel.0[..3] {
            *part = u8::try_from((i32::from(*part) + change).clamp(0, 255)).unwrap_or(255);
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(pixels)
        .write_to(&mut out, image::ImageFormat::Png)
        .ok()?;
    Some(out.into_inner())
}

/// The light copy of a kept icon, ready to be served. `None` if it can't be
/// made.
pub async fn lightened(icon: super::Stored) -> Option<super::Stored> {
    let data = tokio::task::spawn_blocking(move || light_copy(&icon.data))
        .await
        .ok()??;
    Some(super::Stored {
        content_type: "image/png".to_string(),
        data,
    })
}

impl Icons {
    /// Looks at every kept icon once, when Bottleship starts. Until it is
    /// done a dark logo is drawn as it is.
    pub async fn look_at_all(self) {
        let words = match self.kept().await {
            Ok(kept) => kept,
            Err(error) => {
                eprintln!("bottleship: the kept icons couldn't be read: {error}");
                return;
            }
        };
        for (word, _) in words {
            let Some((source, key)) = word.split_once(':') else {
                continue;
            };
            if let Ok(Some(icon)) = self.stored(source, key).await {
                let _ = tokio::task::spawn_blocking(move || look_at(&word, &icon.data)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// A disc of `outer` with a smaller disc of `inner` in it, on nothing.
    fn disc(outer: [u8; 3], inner: [u8; 3]) -> Vec<u8> {
        let picture = RgbaImage::from_fn(64, 64, |x, y| {
            let (x, y) = (x as f32 - 31.5, y as f32 - 31.5);
            match (x * x + y * y).sqrt() {
                far if far > 30.0 => image::Rgba([0; 4]),
                far if far > 14.0 => image::Rgba([outer[0], outer[1], outer[2], 255]),
                _ => image::Rgba([inner[0], inner[1], inner[2], 255]),
            }
        });
        png(picture)
    }

    fn png(picture: RgbaImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn only_a_dark_shape_on_nothing_is_too_dark() {
        let dark = |picture: &[u8]| too_dark(&read(picture).unwrap());
        assert!(dark(&disc([24, 23, 23], [24, 23, 23])), "a black mark");
        assert!(dark(&disc([36, 41, 46], [255, 194, 48])), "a dark ring");
        assert!(!dark(&disc([40, 120, 230], [10, 10, 10])), "a blue one");
        let filled = RgbaImage::from_pixel(32, 32, image::Rgba([10, 10, 10, 255]));
        assert!(!dark(&png(filled)), "its own black background");
        assert!(!dark(&png(RgbaImage::new(8, 8))), "nothing in it");
    }

    #[test]
    fn the_light_copy_turns_black_to_white_and_keeps_colours_and_gaps() {
        let copy = read(&light_copy(&disc([20, 20, 20], [255, 194, 48])).unwrap()).unwrap();
        assert_eq!(copy.get_pixel(32, 10).0, [235, 235, 235, 255]);
        assert_eq!(copy.get_pixel(32, 32).0, [255, 194, 48, 255]);
        assert_eq!(copy.get_pixel(0, 0).0[3], 0);
        // White on black changes places, so neither is lost.
        let copy = read(&light_copy(&disc([0, 0, 0], [255, 255, 255])).unwrap()).unwrap();
        assert_eq!(copy.get_pixel(32, 10).0, [255, 255, 255, 255]);
        assert_eq!(copy.get_pixel(32, 32).0, [0, 0, 0, 255]);
        assert_eq!(light_copy(b"not a picture"), None);
    }

    #[tokio::test]
    async fn a_kept_icon_is_looked_at_when_kept_and_at_start() {
        let (icons, _dir) = super::super::tests::icons_with(|_| None).await;
        let admin = super::super::tests::admin_of(&icons).await;
        // A number no other test's store reaches.
        icons
            .db
            .call(|db| {
                db.execute(
                    "INSERT INTO icons (id, source, content_type, data, added_at)
                     VALUES (770000, 'upload', 'image/png', x'00', 1)",
                    [],
                )
            })
            .await
            .unwrap();
        let id = icons
            .upload(&admin, disc([0, 0, 0], [0, 0, 0]), 5)
            .await
            .unwrap()
            .unwrap();
        let word = format!("upload:{id}");
        assert!(is_dark(&word));
        DARK.write().unwrap().remove(&word);
        icons.clone().look_at_all().await;
        assert!(is_dark(&word));
        assert!(!is_dark("upload:770000"));
    }
}
