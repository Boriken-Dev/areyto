//! The web app's files: a build is several megabytes, so its answers are compressed and a browser keeps them, asking
//! each time whether they changed. The names of a build's files stay the same from one to the next, so none is kept
//! without asking.

use std::path::Path;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse as _, Response};
use tower::{Layer as _, ServiceExt as _};
use tower_http::compression::CompressionLayer;
use tower_http::services::ServeDir;

use super::Node;

/// The page a build's `index.html` holds until it is told where it is mounted.
const ROOT: &str = r#"<base href="/">"#;

/// The file of `folder` a request names, or its page for a path it lacks, so a web app's own routes load it.
pub(super) async fn answer(node: &Node, folder: &Path, request: Request) -> Response {
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    let mut response = if reads && matches!(request.uri().path(), "/" | "/index.html") {
        page(node, folder).await
    } else {
        let files = ServeDir::new(folder).append_index_html_on_directories(false);
        let found = match CompressionLayer::new().layer(files).oneshot(request).await {
            Ok(found) => found.map(Body::new),
            Err(never) => match never {},
        };
        if reads && found.status() == StatusCode::NOT_FOUND {
            page(node, folder).await
        } else {
            found
        }
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// The build's `index.html`, its base the path of `[server] public_url`.
async fn page(node: &Node, folder: &Path) -> Response {
    match tokio::fs::read_to_string(folder.join("index.html")).await {
        Ok(text) => Html(mounted(text, node.public_base())).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `text` with its base under the path of `url`; as it is when that is the root, or holds what an attribute cannot.
fn mounted(text: String, url: &str) -> String {
    let Ok(url) = url.parse::<Uri>() else {
        return text;
    };
    let prefix = url.path().trim_end_matches('/');
    if prefix.is_empty() || prefix.contains(['"', '\'', '<', '>', '&']) {
        return text;
    }
    text.replacen(ROOT, &format!(r#"<base href="{prefix}/">"#), 1)
}

#[cfg(test)]
mod tests {
    use super::{ROOT, mounted};

    #[test]
    fn the_page_s_base_is_the_public_url_s_path() {
        let page = || format!("<head>{ROOT}</head>");
        for (url, base) in [
            ("https://media.example.org/areyto", "/areyto/"),
            ("https://media.example.org/a/b/", "/a/b/"),
            ("https://media.example.org", "/"),
            ("http://127.0.0.1:8650", "/"),
            ("https://media.example.org/a'b", "/"),
        ] {
            assert_eq!(
                mounted(page(), url),
                format!(r#"<head><base href="{base}"></head>"#),
                "{url}"
            );
        }
    }
}
