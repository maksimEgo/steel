//! Compare a buffered response with streaming over loopback HTTP.
use axum::{Router, response::Html, routing::get};
use std::{io, num::NonZeroUsize, time::Duration};
use steel_template_async::{Fragment, Page, deadline};
use steel_template_derive::AsyncTemplate;

#[derive(AsyncTemplate)]
#[template(source = "<p>{{ self.title().await }}</p>")]
struct News<'a> {
    label: &'a str,
}

impl News<'_> {
    async fn title(&self) -> &str {
        // Stand in for a remote operation.
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.label
    }
}

fn page() -> Page<'static, io::Error> {
    Page::new(NonZeroUsize::new(2).unwrap())
        .literal("<!doctype html><html><head><title>News</title></head><body>")
        .component(async {
            let news = News {
                label: "Steel & Rust",
            };
            let block = deadline(Duration::from_millis(250), news.render_async())
                .await
                .map(Fragment::html)
                .unwrap_or_else(|_| Fragment::text("News unavailable"));
            Ok(block)
        })
        .literal("</body></html>")
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let app = Router::new().route("/stream", get(async || page())).route(
        "/buffer",
        get(async || Html(page().render_async().await.unwrap())),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8177").await?;
    axum::serve(listener, app).await
}
