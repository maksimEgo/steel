#![cfg(feature = "axum")]

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, header},
    routing::get,
};
use std::{io::Read, num::NonZeroUsize};
use steel_template_async::{Fragment, Page};
use tower::ServiceExt;
use tower_http::compression::CompressionLayer;

#[tokio::test]
async fn compressed_page_has_a_complete_gzip_trailer() {
    let app = Router::new()
        .route(
            "/",
            get(async || {
                Page::<std::io::Error>::new(NonZeroUsize::MIN)
                    .ready(Fragment::html("<head></head>"))
                    .component(async {
                        tokio::task::yield_now().await;
                        Ok(Fragment::text(&"A&B".repeat(1024)))
                    })
                    .literal("</html>")
            }),
        )
        .layer(CompressionLayer::new());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/")
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
    let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
    let mut html = String::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_string(&mut html)
        .unwrap();
    assert_eq!(
        html,
        format!("<head></head>{}</html>", "A&amp;B".repeat(1024))
    );
}
