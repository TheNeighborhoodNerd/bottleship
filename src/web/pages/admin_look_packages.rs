//! Installed themes (roadmap step 24, task 9): the words for a refused theme,
//! and each theme's preview picture. Themes are added and removed as plugins
//! since step 27 ([`super::admin_plugins`]); a theme package `.zip` is read
//! there as a plugin with one theme.

use axum::response::{IntoResponse, Response};

use crate::auth::AdminSession;
use crate::theme::manifest::ManifestRefused;
use crate::theme::package::{
    MAX_PACKAGE_BYTES, MAX_PACKAGE_FILES, MAX_UNPACKED_BYTES, PackageRefused,
};
use crate::web::pages::common::server_error;
use crate::web::text::Text;

const MB: usize = 1024 * 1024;

/// The words for a refused package. A contrast failure names the first
/// failing pair ("Links on boxes are 3.1 to 1; they need 4.5 to 1").
pub(crate) fn refusal_text(refused: &PackageRefused) -> Text {
    match refused {
        PackageRefused::TooBig => Text::PackageTooBig {
            mb: MAX_PACKAGE_BYTES / MB,
        },
        PackageRefused::NotAZip => Text::PackageNotAZip,
        PackageRefused::Damaged => Text::PackageDamaged,
        PackageRefused::TooManyFiles => Text::PackageTooManyFiles {
            files: MAX_PACKAGE_FILES,
        },
        PackageRefused::UnpackedTooBig => Text::PackageUnpackedTooBig {
            mb: usize::try_from(MAX_UNPACKED_BYTES).unwrap_or(usize::MAX) / MB,
        },
        PackageRefused::BadFileName => Text::PackageBadFileName,
        PackageRefused::UnknownFile => Text::PackageUnknownFile,
        PackageRefused::NoThemeJson => Text::PackageNoThemeJson,
        PackageRefused::KeyReserved => Text::PackageKeyReserved,
        PackageRefused::FontNotWoff2 => Text::PackageFontNotWoff2,
        PackageRefused::FontTooBig => Text::PackageFontTooBig,
        PackageRefused::FontNotUsed => Text::PackageFontNotUsed,
        PackageRefused::FontMissing => Text::PackageFontMissing,
        PackageRefused::PictureBad => Text::PackagePictureBad,
        PackageRefused::PictureTooBig => Text::PackagePictureTooBig,
        PackageRefused::PictureTooLarge => Text::TemplatePictureTooLarge,
        PackageRefused::Busy => Text::TemplateBusyNotice,
        PackageRefused::Manifest(refused) => match refused {
            ManifestRefused::NotUnderstood => Text::PackageManifestNotUnderstood,
            ManifestRefused::WrongFormat => Text::PackageManifestWrongFormat,
            ManifestRefused::BadKey => Text::PackageBadKey,
            ManifestRefused::BadName => Text::PackageBadName,
            ManifestRefused::BadDescription => Text::PackageBadDescription,
            ManifestRefused::BadColour => Text::PackageBadColour,
            ManifestRefused::TooFaint(failures) => match failures.first() {
                Some(failure) => {
                    let (got_tenths, needed_tenths) = failure.tenths();
                    Text::PackageContrast {
                        part: failure.part,
                        ground: failure.ground,
                        got_tenths,
                        needed_tenths,
                    }
                }
                None => Text::PackageBadColour,
            },
        },
    }
}

/// `GET /admin/look/package-preview?key=…`: a package's preview picture,
/// for the list. Checked by its first bytes when the package was added.
pub async fn preview(_who: AdminSession, context: crate::web::Context) -> Response {
    let key = context.query.get("key").unwrap_or("").to_string();
    match context.state.auth.package_preview(&key).await {
        Err(error) => server_error(error),
        Ok(None) => axum::http::StatusCode::NOT_FOUND.into_response(),
        Ok(Some(picture)) => {
            let kind = match picture.content_type.as_str() {
                "image/png" => "image/png",
                "image/webp" => "image/webp",
                _ => "application/octet-stream",
            };
            ([(axum::http::header::CONTENT_TYPE, kind)], picture.data).into_response()
        }
    }
}
