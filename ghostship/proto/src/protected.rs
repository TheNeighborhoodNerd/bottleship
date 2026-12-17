//! The images Bottleship never stops, restarts or writes stacks for:
//! Ghostship, Bottleship and Caddy. Shared by Ghostship's actions and the
//! stack checks both sides run (C3).

/// Images Bottleship can never stop or restart (step 44): Ghostship,
/// Bottleship (also built from source as `siab`) and Caddy. Names that start
/// with one of these count too (caddy-cloudflare, caddy-docker-proxy,
/// bottleship-bottleship from a compose build): protecting too much is the
/// safe side.
pub const PROTECTED_IMAGES: [&str; 4] = ["ghostship", "bottleship", "caddy", "siab"];

/// `registry/owner/name:tag@sha256:…` → `name`.
pub fn image_name(image: &str) -> &str {
    let without_digest = image.split('@').next().unwrap_or(image);
    let last = without_digest.rsplit('/').next().unwrap_or(without_digest);
    last.split(':').next().unwrap_or(last)
}

pub fn is_protected_image(image: &str) -> bool {
    let name = image_name(image).to_ascii_lowercase();
    PROTECTED_IMAGES.iter().any(|protected| {
        name == *protected
            || name.starts_with(&[protected, "-"].concat())
            || name.starts_with(&[protected, "_"].concat())
    })
}
