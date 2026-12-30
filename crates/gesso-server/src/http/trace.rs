//! Request tracing. Logs method, path and status — not query strings.

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use std::borrow::Cow;
use std::time::Instant;

/// The path without the secret of a preview link, or of an address that an app
/// sends a file to.
fn shown(path: &str) -> Cow<'_, str> {
    if path.starts_with("/mcp/files/") {
        return "/mcp/files/…".into();
    }
    match path.strip_prefix("/_preview/") {
        Some(rest) => {
            let page = rest.split_once('/').map_or("", |(_, page)| page);
            format!("/_preview/…/{page}").into()
        }
        None => path.into(),
    }
}

pub async fn layer(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = shown(req.uri().path()).into_owned();
    let start = Instant::now();
    let res = next.run(req).await;
    tracing::info!(
        %method,
        path,
        status = res.status().as_u16(),
        latency_ms = start.elapsed().as_millis() as u64,
        "request"
    );
    res
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_log_does_not_take_a_file() {
        assert_eq!(super::shown("/mcp/files/secret"), "/mcp/files/…");
        assert_eq!(super::shown("/mcp/files/secret/"), "/mcp/files/…");
        assert_eq!(super::shown("/mcp"), "/mcp");
    }

    #[test]
    fn the_log_does_not_open_a_preview() {
        assert_eq!(
            super::shown("/_preview/secret/about/"),
            "/_preview/…/about/"
        );
        assert_eq!(super::shown("/_preview/secret"), "/_preview/…/");
        assert_eq!(super::shown("/about/"), "/about/");
    }
}
