//! Serves the compiled web frontend from a directory on disk.
//!
//! The other half of [`crate::bundle`], and deliberately not a replacement for
//! it: an installed livemix ships as one file and embeds what it serves, which
//! is what `--features bundle` is. This is for the cases where the thing being
//! served is not the thing that was compiled — a browser test run against a
//! frontend built a moment ago, and a developer who would rather not relink the
//! server to see a stylesheet change.
//!
//! It is why `crates/e2e` can run `trunk build --dist <somewhere of its own>`
//! and point a server at it: the embedded route reads one fixed path
//! (`crates/web/dist`, named in `rust-embed`'s attribute), so every run that
//! used it shared one directory and a release build baked whatever was in it
//! into the binary.
//!
//! Written here rather than reached for as `tower-http`'s `ServeDir` because
//! what is wanted is exactly [`crate::bundle`]'s behaviour against a different
//! source — the same `index.html` fallback, the same `mime_guess` — and half of
//! that would have to be written anyway.

use std::path::{Component, Path, PathBuf};

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

/// Serve the file at `uri` from `root`, or `index.html` for any path with no
/// file of its own — the fallback that makes the frontend's own routes resolve,
/// exactly as the embedded handler does it.
pub(crate) async fn handler(root: PathBuf, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');

    if let Some(file) = resolve(&root, path)
        && let Ok(content) = tokio::fs::read(&file).await
    {
        let mime = mime_guess::from_path(&file).first_or_octet_stream();
        return ([(header::CONTENT_TYPE, mime.as_ref())], content).into_response();
    }

    match tokio::fs::read(root.join("index.html")).await {
        Ok(content) => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            content,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "404 Not Found").into_response(),
    }
}

/// Where a requested path lands under `root`, if it lands under it at all.
///
/// The embedded handler gets this for free — `rust-embed` answers a key that
/// either names a file it holds or does not exist. Reading from disk is the
/// case where a request can *escape*, so `..` and an absolute path are refused
/// outright rather than normalized: livemix has no authentication, and the
/// directory it is pointed at sits inside a checkout.
fn resolve(root: &Path, path: &str) -> Option<PathBuf> {
    if path.is_empty() {
        return None;
    }

    let mut file = root.to_path_buf();

    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => file.push(part),
            // Nothing else is a way of naming a file below here, so there is no
            // reading of one that could be right.
            _ => return None,
        }
    }

    Some(file)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::resolve;

    #[test]
    fn a_path_below_the_root_resolves() {
        let root = Path::new("/dist");

        assert_eq!(
            resolve(root, "index.html").as_deref(),
            Some(Path::new("/dist/index.html"))
        );

        assert_eq!(
            resolve(root, "snippets/web-abc.js").as_deref(),
            Some(Path::new("/dist/snippets/web-abc.js"))
        );
    }

    #[test]
    fn a_path_leaving_the_root_is_refused() {
        let root = Path::new("/dist");

        assert_eq!(resolve(root, "../../etc/passwd"), None);
        assert_eq!(resolve(root, "a/../../etc/passwd"), None);
        assert_eq!(resolve(root, "/etc/passwd"), None);
        assert_eq!(resolve(root, ""), None);
    }
}
