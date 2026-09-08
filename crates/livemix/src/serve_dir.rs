//! Serves the compiled web frontend from a directory on disk.

use std::io;
use std::path::{Component, Path, PathBuf};

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

/// Serve the file at `uri` from `root`, or `index.html` for any path with no
/// file of its own — the fallback that makes the frontend's own routes resolve,
/// exactly as the embedded handler does it.
///
/// A file that is *there* and cannot be read is not that case and is not served
/// as `index.html`: the caller asked for a script or a wasm bundle and would be
/// handed a page of HTML under its own content type, which fails later, further
/// away, and saying nothing about the file that could not be read.
pub(crate) async fn handler(root: PathBuf, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');

    if let Some(file) = resolve(&root, path) {
        match tokio::fs::read(&file).await {
            Ok(content) => {
                let mime = mime_guess::from_path(&file).first_or_octet_stream();
                return ([(header::CONTENT_TYPE, mime.as_ref())], content).into_response();
            }
            Err(error) if is_absent(&error) => {}
            Err(error) => {
                tracing::error!(path = %file.display(), ?error, "Refusing to serve a file that could not be read");
                return unreadable();
            }
        }
    }

    match tokio::fs::read(root.join("index.html")).await {
        Ok(content) => (
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            content,
        )
            .into_response(),
        Err(error) if !is_absent(&error) => {
            tracing::error!(
                ?error,
                "Refusing to serve an index.html that could not be read"
            );
            unreadable()
        }
        Err(_) => (StatusCode::NOT_FOUND, "404 Not Found").into_response(),
    }
}

/// Whether the error says there is nothing at that path to serve, which is what
/// the frontend's own routes rely on. A directory counts: it is as much "no file
/// of its own" as a name nothing sits at.
fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::IsADirectory
    )
}

/// What a file that is there and could not be read answers.
fn unreadable() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "500 Internal Server Error",
    )
        .into_response()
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
            _ => return None,
        }
    }

    Some(file)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use axum::http::{StatusCode, Uri, header};

    use super::{handler, resolve};

    /// A root holding an index.html and one script, which is the shape the
    /// frontend is served in.
    fn dist() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        fs::write(dir.path().join("index.html"), "<!DOCTYPE html>").expect("an index");
        fs::write(dir.path().join("app.js"), "console.log(1)").expect("a script");
        dir
    }

    /// Take the status and content type off a response.
    fn answered(response: &axum::response::Response) -> (StatusCode, String) {
        let kind = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();

        (response.status(), kind)
    }

    /// Make `file` unreadable, reporting whether that took - it does not when
    /// the tests are run as a user that ignores the mode, and then there is
    /// nothing here to assert against.
    fn make_unreadable(file: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;

        fs::set_permissions(file, fs::Permissions::from_mode(0o000)).expect("setting the mode");
        fs::read(file).is_err()
    }

    #[tokio::test]
    async fn a_file_that_is_there_is_served_as_itself() {
        let dir = dist();

        let response = handler(dir.path().to_owned(), Uri::from_static("/app.js")).await;

        let (status, kind) = answered(&response);
        assert_eq!(status, StatusCode::OK);
        assert!(kind.starts_with("text/javascript"), "got {kind}");
    }

    #[tokio::test]
    async fn a_path_with_no_file_of_its_own_falls_back_to_the_index() {
        let dir = dist();

        let response = handler(dir.path().to_owned(), Uri::from_static("/mixer")).await;

        let (status, kind) = answered(&response);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(kind, "text/html; charset=utf-8");
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_not_served_as_the_index() {
        let dir = dist();

        if !make_unreadable(&dir.path().join("app.js")) {
            return;
        }

        let response = handler(dir.path().to_owned(), Uri::from_static("/app.js")).await;

        let (status, kind) = answered(&response);
        assert_eq!(
            status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "a wasm bundle or a script that cannot be read must not arrive as a page of HTML"
        );
        assert!(!kind.starts_with("text/html"), "got {kind}");
    }

    #[tokio::test]
    async fn an_index_that_cannot_be_read_is_not_a_missing_one() {
        let dir = dist();

        if !make_unreadable(&dir.path().join("index.html")) {
            return;
        }

        let response = handler(dir.path().to_owned(), Uri::from_static("/mixer")).await;

        let (status, _) = answered(&response);
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn a_root_with_no_index_at_all_is_still_a_404() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        let response = handler(dir.path().to_owned(), Uri::from_static("/mixer")).await;

        let (status, _) = answered(&response);
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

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
