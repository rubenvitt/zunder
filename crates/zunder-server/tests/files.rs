//! Pasted images: `POST /api/files` (raw bytes) and `GET /api/files/{id}`.

mod common;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use zunder_server::files::MAX_FILE_BYTES;

use common::{authorize, Auth, TestResponse, TestServer, BOOTSTRAP};

/// A 1×1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

async fn upload(s: &TestServer, auth: Auth<'_>, body: Vec<u8>, mime: &str) -> TestResponse {
    let req = authorize(
        Request::builder()
            .method(Method::POST)
            .uri("/api/files")
            .header(header::CONTENT_TYPE, mime),
        auth,
    )
    .body(Body::from(body))
    .unwrap();
    s.send(req).await
}

#[tokio::test]
async fn uploaded_images_are_served_by_their_hash() {
    let s = TestServer::new().await;
    let session = s.session().await;

    let r = upload(&s, Auth::Web(&session), PNG.to_vec(), "image/png").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let info = r.json();
    let id = info["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 64);
    assert_eq!(info["url"], format!("/api/files/{id}"));
    assert_eq!(info["mime"], "image/png");
    assert_eq!(info["size"], PNG.len());

    // The same bytes again: same answer, stored once.
    let again = upload(
        &s,
        Auth::Bearer(BOOTSTRAP),
        PNG.to_vec(),
        "application/octet-stream",
    )
    .await;
    assert_eq!(again.status, StatusCode::CREATED, "{}", again.text());
    assert_eq!(again.json(), info);

    // Served to the browser (cookie) and to the app (bearer), cacheable for good.
    for auth in [Auth::Cookie(&session), Auth::Bearer(BOOTSTRAP)] {
        let r = s.get(&format!("/api/files/{id}"), auth).await;
        assert_eq!(r.status, StatusCode::OK);
        assert_eq!(r.body, PNG);
        assert_eq!(r.header("content-type"), Some("image/png"));
        assert_eq!(
            r.header("cache-control"),
            Some("private, max-age=31536000, immutable")
        );
    }

    // Kept across a restart.
    let s = s.restart().await;
    let r = s
        .get(&format!("/api/files/{id}"), Auth::Bearer(BOOTSTRAP))
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body, PNG);
}

#[tokio::test]
async fn files_need_auth_and_the_csrf_header() {
    let s = TestServer::new().await;
    let session = s.session().await;
    let r = upload(&s, Auth::None, PNG.to_vec(), "image/png").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = upload(&s, Auth::Cookie(&session), PNG.to_vec(), "image/png").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.text());

    let r = upload(&s, Auth::Web(&session), PNG.to_vec(), "image/png").await;
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let r = s.get(&format!("/api/files/{id}"), Auth::None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn only_images_within_the_limit_are_accepted() {
    let s = TestServer::new().await;
    let session = s.session().await;

    let r = upload(&s, Auth::Web(&session), b"<svg/>".to_vec(), "image/svg+xml").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.error_code(), "invalid_value");

    let r = upload(&s, Auth::Web(&session), Vec::new(), "image/png").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let mut big = PNG.to_vec();
    big.resize(MAX_FILE_BYTES + 1, 0);
    let r = upload(&s, Auth::Web(&session), big, "image/png").await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", r.text());
    assert_eq!(r.error_code(), "payload_too_large");
}

#[tokio::test]
async fn unknown_or_malformed_ids_are_not_found() {
    let s = TestServer::new().await;
    for path in [
        format!("/api/files/{}", "0".repeat(64)),
        "/api/files/abc".to_owned(),
        format!("/api/files/{}", "A".repeat(64)),
    ] {
        let r = s.get(&path, Auth::Bearer(BOOTSTRAP)).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{path}");
    }
}
