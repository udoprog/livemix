//! Serves the compiled web frontend from a directory on disk.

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
