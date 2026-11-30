//! Images pasted into Markdown (descriptions, plans, comments) and quick
//! capture: `POST /api/files` stores the bytes, `GET /api/files/{id}` serves
//! them. Content-addressed (SHA-256 hex), so the Markdown reference
//! `/api/files/<id>` never changes meaning and the same screenshot is stored
//! once.
//!
//! Only raster images are accepted, recognized by their leading bytes (not by
//! the client's `Content-Type`): PNG, JPEG, GIF and WebP. SVG stays out, since
//! it can carry scripts.

use sha2::{Digest, Sha256};

use crate::error::AppError;

/// Largest accepted file (a Retina screenshot as PNG stays well below).
pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;

/// Length of a file ID (SHA-256 as lowercase hex).
const ID_LEN: usize = 64;

/// The media type of a supported image, from its leading bytes.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The ID of a file: SHA-256 of its bytes, lowercase hex.
pub fn file_id(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether `id` has the form of a file ID (64 lowercase hex digits).
pub fn is_file_id(id: &str) -> bool {
    id.len() == ID_LEN && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The path under which a file is served (and referenced in Markdown).
pub fn file_url(id: &str) -> String {
    format!("/api/files/{id}")
}

/// Checks an upload and returns its media type and ID.
pub fn check_upload(bytes: &[u8]) -> Result<(&'static str, String), AppError> {
    if bytes.is_empty() {
        return Err(AppError::bad_request("Die Datei ist leer."));
    }
    if bytes.len() > MAX_FILE_BYTES {
        return Err(AppError::PayloadTooLarge(format!(
            "Das Bild ist zu groß (höchstens {} MB).",
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    let mime = sniff_image(bytes).ok_or_else(|| AppError::BadRequest {
        code: "invalid_value",
        message: "Nur Bilder (PNG, JPEG, GIF, WebP) lassen sich hochladen.".into(),
    })?;
    Ok((mime, file_id(bytes)))
}

/// A stored file's metadata (answer of the upload).
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct FileInfo {
    pub id: String,
    pub url: String,
    pub mime: String,
    pub size: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_supported_images_only() {
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff_image(b"GIF89a..."), Some("image/gif"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(
            sniff_image(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
            None
        );
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(sniff_image(b""), None);
    }

    #[test]
    fn ids_are_sha256_hex() {
        let id = file_id(b"abc");
        assert_eq!(
            id,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(is_file_id(&id));
        assert!(!is_file_id(&id.to_uppercase()));
        assert!(!is_file_id(&id[1..]));
        assert!(!is_file_id("../etc/passwd"));
    }

    #[test]
    fn uploads_are_checked() {
        assert!(check_upload(b"").is_err());
        assert_eq!(
            check_upload(b"plain text").unwrap_err().code(),
            "invalid_value"
        );
        let (mime, id) = check_upload(b"\x89PNG\r\n\x1a\n").unwrap();
        assert_eq!(mime, "image/png");
        assert!(is_file_id(&id));
    }
}
