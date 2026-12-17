#![allow(clippy::unwrap_used)]
use axum::http::{HeaderMap, HeaderValue, header};

use super::*;

fn sized(length: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(length).unwrap(),
    );
    headers
}

#[test]
fn import_over_the_cap_is_refused_before_sending() {
    // Decided from the request's size alone, before any of it is read.
    let over = (MAX_IMPORT_BYTES + 1).to_string();
    assert_eq!(upload_size(&sized(&over)), Err(words::IMAGE_UPLOAD_TOO_BIG));
    assert_eq!(upload_size(&sized("0")), Err(words::IMAGE_UPLOAD_TOO_BIG));
    assert_eq!(
        upload_size(&HeaderMap::new()),
        Err(words::IMAGE_UPLOAD_NO_SIZE)
    );
    assert_eq!(upload_size(&sized("4096")), Ok(4096));
    // The route itself takes no more than the cap and the form around it.
    assert!(upload_bytes() as u64 > MAX_IMPORT_BYTES);
    assert!((upload_bytes() as u64) < MAX_IMPORT_BYTES + 2 * 1024 * 1024);
}
