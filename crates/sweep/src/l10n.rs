//! The string sweep, which is a closed pair rather than one check: every key the
//! code asks for is in the catalog, and every key in the catalog is one
//! something asks for. Half a rename fails one of the two, which is the whole
//! point of running both.
//!
//! The catalog's ids are read through phrasebook, as Fluent reads them; web's
//! `l10n::tests::the_catalog_is_sound` holds that every id formats.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use phrasebook::{Catalog, Lang, Source, check};

use crate::sources;

/// Suffixes reaching a key from a stem the code does ask for: a hint and a
/// detail are the rest of a line, and a device is the same reading said about
/// hardware.
const SUFFIXES: [&str; 3] = ["-hint", "-detail", "-device"];

/// Prefixes whose keys nothing in the swept sources spells. A backend's reading
/// is built from its name rather than written out; the rest are spelled in
/// `crates/api`, where an enum names itself with a message key and the caller
/// resolves it. This sweep reads one crate's sources, so those spellings are out
/// of its reach, and `l10n::tests::every_key_the_wire_contract_names_resolves`
/// is what stands in for it.
const FAMILIES: [&str; 6] = [
    "clock-backend-",
    "direction-",
    "fx-kind-",
    "fx-tag-",
    "insertion-",
    "routing-void-",
];

/// The calls that name a key as a literal.
const CALLS: [&str; 2] = ["l10n.text(\"", "l10n.msg(\""];

/// What the string sweep found.
pub struct Strings {
    /// How many keys the catalog defines.
    pub defined: usize,
    /// How many literal asks the sources make, the same key counted once per
    /// place it is asked.
    pub asked: usize,
    /// Keys asked for that the catalog does not define, with where they were
    /// asked.
    pub missing: Vec<(String, String)>,
    /// Keys the catalog defines that nothing asks for.
    pub dangling: Vec<String>,
}

impl Strings {
    /// Whether the sweep found nothing to answer for, in either direction.
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.dangling.is_empty()
    }
}

/// Sweep the catalog at `ftl` against the sources under `src_dir`, both ways.
pub fn check_l10n(ftl: &Path, src_dir: &Path) -> Result<Strings> {
    let names = ids(ftl)?;

    if names.len() <= 100 {
        bail!(
            "the sweep found {} keys, which means it stopped working rather \
             than that the application stopped having any",
            names.len(),
        );
    }

    let files = sources::files(src_dir, "rs", true)?;
    let asked = asked_in(&files, src_dir, &CALLS);

    if asked.len() <= 100 {
        bail!(
            "the sweep found {} asks, which means it stopped working rather \
             than that the application stopped asking for any",
            asked.len(),
        );
    }

    let defined = names.iter().collect::<BTreeSet<_>>();

    let missing = asked
        .iter()
        .filter(|(key, _)| !defined.contains(key))
        .cloned()
        .collect::<Vec<_>>();

    let spelled = |key: &str| {
        let literal = format!("\"{key}\"");
        files.iter().any(|(_, text)| {
            text.match_indices(&literal)
                .any(|(index, _)| !text[..index].ends_with("data-test="))
        })
    };

    let dangling = names
        .iter()
        .filter(|key| {
            if spelled(key) || FAMILIES.iter().any(|family| key.starts_with(family)) {
                return false;
            }

            !SUFFIXES.iter().any(|suffix| {
                key.strip_suffix(suffix)
                    .is_some_and(|stem| spelled(stem) || spelled(&format!("{stem}-hint")))
            })
        })
        .cloned()
        .collect::<Vec<_>>();

    Ok(Strings {
        defined: names.len(),
        asked: asked.len(),
        missing,
        dangling,
    })
}

/// The message ids defined in the `.ftl` source at `ftl`, in file order. The
/// source is leaked into a catalog of its own, which a sweep run once can afford.
fn ids(ftl: &Path) -> Result<Vec<String>> {
    let text =
        std::fs::read_to_string(ftl).with_context(|| anyhow!("Reading {}", ftl.display()))?;
    let sources = Box::leak(Box::new([Source::new(Lang::EN_US, text.leak())]));
    Ok(check::ids(&Catalog::new("sweep", sources), Lang::EN_US))
}

/// Every key passed as a literal to one of `calls`, with the file it was asked
/// in. Public because a caller with a bundle to hand asks the same question of
/// its own calls - the clock page names its backends this way.
pub fn asked_for(src_dir: &Path, calls: &[&str]) -> Result<Vec<(String, String)>> {
    let files = sources::files(src_dir, "rs", true)?;
    Ok(asked_in(&files, src_dir, calls))
}

fn asked_in(files: &[(PathBuf, String)], src_dir: &Path, calls: &[&str]) -> Vec<(String, String)> {
    let mut asked = Vec::new();

    for (path, source) in files {
        let at = sources::at(path, src_dir);

        for call in calls {
            for (index, _) in source.match_indices(call) {
                let rest = &source[index + call.len()..];

                let Some(end) = rest.find('"') else {
                    continue;
                };

                asked.push((rest[..end].to_owned(), at.clone()));
            }
        }
    }

    asked
}
