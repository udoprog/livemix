use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[path = "manual.rs"]
mod manual;

include!("style.rs");

fn main() -> Result<(), Box<dyn Error>> {
    style().compile();

    let root = Path::new(manual::SOURCE);
    println!("cargo::rerun-if-changed={}", root.display());

    let mut files = Vec::new();
    collect(root, root, &mut files)?;
    files.sort();

    let mut sources = Vec::new();
    let mut images = BTreeSet::new();

    for (path, bytes) in files {
        if !path.ends_with(".md") {
            images.insert(path);
            continue;
        }

        let text = String::from_utf8(bytes)?;
        let source = manual::parse(&text).ok_or_else(|| format!("{path}: no valid header"))?;
        sources.push((path, source));
    }

    let pages = sources
        .iter()
        .map(|(_, s)| s.id.clone())
        .collect::<BTreeSet<_>>();

    let mut out = String::new();
    writeln!(out, "pub static PAGES: &[Page] = &[")?;

    for (file, source) in &sources {
        let (html, broken) = manual::render(&source.id, &source.body, &pages, &images);

        if let Some(dest) = broken.first() {
            return Err(
                format!("{}: links to {dest}, which is not in the manual", source.id).into(),
            );
        }

        writeln!(
            out,
            "    Page {{ id: {:?}, title: {:?}, kind: {:?}, file: {file:?}, html: {html:?} }},",
            source.id, source.title, source.kind
        )?;
    }

    writeln!(out, "];")?;
    writeln!(
        out,
        "pub static KINDS: &[(&str, &str)] = &{:?};",
        manual::KINDS
    )?;

    let out_dir = std::env::var("OUT_DIR")?;
    fs::write(Path::new(&out_dir).join("manual.rs"), out)?;
    Ok(())
}

/// Every file under `dir`, by its path relative to `root`.
fn collect(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        println!("cargo::rerun-if-changed={}", path.display());

        if path.is_dir() {
            collect(root, &path, out)?;
            continue;
        }

        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        out.push((relative, fs::read(&path)?));
    }

    Ok(())
}
