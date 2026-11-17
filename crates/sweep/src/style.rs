//! The stylesheets the sweeps read: every `.scss` file under the style
//! directory, comments taken out, so that what a sweep finds in one is code.

use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};

use crate::sources;

/// The stylesheets, each as `(file name, text with comments stripped)`.
pub(crate) fn stylesheets(dir: &Path) -> Result<Vec<(String, String)>> {
    let mut all = Vec::new();

    for (path, text) in sources::files(dir, "scss", false)? {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();

        let text = strip_comments(&text)
            .with_context(|| anyhow!("Reading the selectors in {}", path.display()))?;

        all.push((name, text));
    }

    if all.len() <= 20 {
        bail!(
            "the sweep read {} stylesheets, which means it stopped working \
             rather than that the application stopped having any",
            all.len(),
        );
    }

    Ok(all)
}

fn strip_comments(style: &str) -> Result<String> {
    let mut out = String::with_capacity(style.len());
    let mut rest = style;

    loop {
        let line = rest.find("//");
        let block = rest.find("/*");

        let at = match (line, block) {
            (None, None) => {
                out.push_str(rest);
                return Ok(out);
            }
            (Some(i), None) => i,
            (None, Some(i)) => i,
            (Some(a), Some(b)) => a.min(b),
        };

        out.push_str(&rest[..at]);
        rest = &rest[at..];

        if rest.starts_with("//") {
            let end = rest.find('\n').unwrap_or(rest.len());
            rest = &rest[end..];
        } else {
            let Some(end) = rest.find("*/") else {
                bail!("a block comment is opened and never closed");
            };

            rest = &rest[end + 2..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::strip_comments;

    #[test]
    fn comments_are_taken_out_whole() {
        let stripped = strip_comments(".a { /* .b */ color: red; } // .c\n").expect("a stripping");

        assert!(!stripped.contains(".b"));
        assert!(!stripped.contains(".c"));
        assert!(stripped.contains(".a"));
    }

    /// **An unclosed comment is an error, not a panic**, since this crate is
    /// read by a binary with somewhere to print one.
    #[test]
    fn an_unclosed_comment_is_reported() {
        assert!(strip_comments(".a { /* never closed").is_err());
    }
}
