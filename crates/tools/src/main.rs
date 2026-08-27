use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};

mod generate;
mod icon;

// 3rdparty submodules and the path probed to confirm each is initialized.
const FLAG_ICONS_DIR: &str = "3rdparty/flag-icons/flags/4x3";
const HEROICONS_DIR: &str = "3rdparty/heroicons/optimized/24/solid";

// Bundled ISO datasets (committed inputs).
const ISO639_TAB: &str = "crates/iso639/data/iso-639-3.tab";
const ISO639_TO_3166: &str = "crates/iso639/data/to-3166.csv";
const ISO3166_CSV: &str = "crates/iso3166/data/all.csv";
const LOCALES_JSON: &str = "crates/locales/data/locales.json";

// Generated, committed source files (formerly produced by each crate's build.rs).
const ISO639_GENERATED: &str = "crates/iso639/src/generated.rs";
const ISO3166_GENERATED: &str = "crates/iso3166/src/generated.rs";
const LOCALES_GENERATED: &str = "crates/locales/src/generated.rs";

// livemix's own glyphs, as opposed to the two vendored sets above: one per
// point a meter can tap a strip at. Not heroicons, and not going to be (they
// draw livemix's own signal flow), so they are a directory of their own with a
// class of their own rather than something dropped into the icon set.
const TAPS_DIR: &str = "crates/web/taps";

// Generated, committed Sass name lists.
const FLAGS_SCSS: &str = "crates/web/style/_flags_generated.scss";
const ICONS_SCSS: &str = "crates/web/style/_icons_generated.scss";
const TAPS_SCSS: &str = "crates/web/style/_taps_generated.scss";

// The four renderings of livemix's icon: markup for the frontend's favicon, PNG
// for the tray, embedded into the binary by the module beside it, the same
// markup again for the desktop entry `livemix --install` writes, and one per
// level for the GNOME extension, which draws its own panel icon rather than
// being handed pixmaps over the bus.
//
// The desktop copy is written beside the tray's rather than shared with the
// frontend's because it is embedded into a different binary: the server reaches
// for `crates/livemix/assets`, and a crate reaching across the tree into another
// crate's assets for a file at a fixed relative path is a build that breaks the
// day either of them moves.
const FAVICON_SVG: &str = "crates/web/assets/favicon.svg";
const DESKTOP_SVG: &str = "crates/livemix/assets/livemix.svg";
// The same drawing as a Windows icon file, which `crates/livemix/build.rs` turns
// into the resource the shell draws the executable with.
const WINDOWS_ICO: &str = "crates/livemix/assets/livemix.ico";
const TRAY_ICON_DIR: &str = "crates/livemix/assets/tray";
const TRAY_ICONS_RS: &str = "crates/livemix/src/tray_icons.rs";
const GNOME_ICON_DIR: &str = "crates/livemix/assets/gnome-extension/icons";

/// Refresh the bundled datasets and the source/style files generated from them. With no
/// subcommand it regenerates everything from the committed inputs.
#[derive(Parser)]
#[command(about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[arg(long)]
    mapping_path: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Regenerate the flag/icon Sass name lists (the Trunk pre_build entry point).
    Scss,
    /// Regenerate the `iso639` source modules from the committed datasets.
    Iso639,
    /// Regenerate the `iso3166` source module from the committed dataset.
    Iso3166,
    /// Regenerate the `locales` source module from the committed dataset.
    Locales,
    /// Redraw livemix's icon: the tray pixmaps and the frontend's favicon.
    Icons,
    /// Download the ISO 639-3 dataset into the bundled data file.
    DownloadLanguages,
    /// Download the ISO 3166-1 dataset into the bundled data file.
    DownloadCountries,
    /// Download the SimpleLocalize locales dataset into the bundled data file.
    DownloadLocales,
    /// Download every dataset into its bundled data file.
    DownloadAll,
}

fn main() -> Result<()> {
    let root = workspace_root()?;
    let cli = Cli::parse();

    match &cli.command {
        None => {
            // Default: bring every generated artifact up to date.
            generate_iso639(&root, cli.mapping_path.as_deref())?;
            generate_iso3166(&root)?;
            generate_locales(&root)?;
            generate_scss(&root)?;
            generate_icons(&root)?;
        }
        Some(Command::Scss) => generate_scss(&root)?,
        Some(Command::Iso639) => generate_iso639(&root, cli.mapping_path.as_deref())?,
        Some(Command::Iso3166) => generate_iso3166(&root)?,
        Some(Command::Locales) => generate_locales(&root)?,
        Some(Command::Icons) => generate_icons(&root)?,
        Some(Command::DownloadLanguages) => download_languages(&root)?,
        Some(Command::DownloadCountries) => download_countries(&root)?,
        Some(Command::DownloadLocales) => download_locales(&root)?,
        Some(Command::DownloadAll) => {
            download_languages(&root)?;
            download_countries(&root)?;
            download_locales(&root)?;
        }
    }

    Ok(())
}

/// The workspace root, derived from this crate's manifest dir (`<root>/crates/tools`).
///
/// **Read at runtime rather than baked in with `env!`.** A compiled-in path is the path
/// this crate had when the binary was last *built*, and cargo does not rebuild a binary
/// whose sources have not changed — so after a worktree is renamed, a cached `tools`
/// resolves everything against a directory that no longer exists. That surfaced as
/// [`ensure_submodule`] reporting a submodule missing from a path nobody recognised, and
/// prescribing a `git submodule update` that fixed nothing.
fn workspace_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        if let Some(root) = Path::new(&dir).ancestors().nth(2) {
            return Ok(root.to_path_buf());
        }
    }

    // Run directly rather than through cargo, so there is no manifest dir to work back
    // from.
    let from = std::env::current_dir().context("Locating the current directory")?;

    search(&from).with_context(|| {
        format!(
            "Could not locate the workspace root from {}.\n\
             Run through cargo (`cargo run -p tools -- ...`), or from inside the workspace.",
            from.display()
        )
    })
}

/// The fallback itself: the nearest enclosing directory that looks like the root, starting
/// at `from` and walking upwards.
///
/// **Split out from [`workspace_root`] so that it can be tested at all.** What is left up
/// there is two lines of environment; everything with an answer worth checking is here,
/// and here it takes its starting point as an argument rather than reading the process's.
/// The alternative — a test that removes `CARGO_MANIFEST_DIR` and calls the whole thing —
/// mutates process-wide state in a threaded runner, which makes it a test that has to be
/// the only one of its kind and goes quietly wrong when somebody adds a second.
///
/// `from` itself counts, since [`Path::ancestors`] begins there: a tool run from the root
/// is at the root.
fn search(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|dir| is_root(dir))
        .map(Path::to_path_buf)
}

/// Whether this directory is the workspace root: the workspace manifest *beside the crates
/// it names*.
///
/// Neither half alone, because each is something the walk meets on the way up by accident
/// — every crate in the tree has a `Cargo.toml`, and `crates` is a common enough name to
/// belong to somebody else.
fn is_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("crates").is_dir()
}

/// Confirm a 3rdparty submodule is initialized by probing a path that only exists once it
/// has been checked out.
fn ensure_submodule(root: &Path, probe: &str) -> Result<PathBuf> {
    let path = root.join(probe);

    if !path.is_dir() {
        bail!(
            "3rdparty submodule is not initialized (missing {}).\n\
             Run: git submodule update --init --recursive",
            path.display()
        );
    }

    Ok(path)
}

/// **The one generator on a hot path.** It is Trunk's pre-build hook, so it runs
/// before every frontend build the browser suite makes and every one a
/// `trunk serve` makes while a stylesheet is being worked on — where the rest of
/// these are run by hand, once, when an input changes.
///
/// So it asks first. `write_file` already declines to *write* an unchanged file
/// (which is what keeps Trunk's own watcher from looping), but the three
/// directories are read and the three lists built either way, and none of that
/// is work anybody asked for.
fn generate_scss(root: &Path) -> Result<()> {
    let flags_dir = ensure_submodule(root, FLAG_ICONS_DIR)?;
    let icons_dir = ensure_submodule(root, HEROICONS_DIR)?;
    // Ours rather than a submodule, so a missing directory is a mistake in this
    // checkout rather than a submodule nobody initialized, and says so.
    let taps_dir = root.join(TAPS_DIR);

    if !taps_dir.is_dir() {
        bail!("Tap glyph directory is missing: {}", taps_dir.display());
    }

    let inputs = [flags_dir.as_path(), icons_dir.as_path(), taps_dir.as_path()];

    let outputs = [
        root.join(FLAGS_SCSS),
        root.join(ICONS_SCSS),
        root.join(TAPS_SCSS),
    ];

    if !stale(&inputs, &outputs)? {
        return Ok(());
    }

    write_file(
        &root.join(FLAGS_SCSS),
        &generate::svg_names_scss(&flags_dir, true)?,
    )?;

    write_file(
        &root.join(ICONS_SCSS),
        &generate::svg_names_scss(&icons_dir, false)?,
    )?;

    write_file(
        &root.join(TAPS_SCSS),
        &generate::svg_names_scss(&taps_dir, false)?,
    )?;

    Ok(())
}

fn generate_iso639(root: &Path, mapping_path: Option<&Path>) -> Result<()> {
    let flags_dir = ensure_submodule(root, FLAG_ICONS_DIR)?;

    let tab = read_input(root, ISO639_TAB)?;
    let to_3166 = read_input(root, ISO639_TO_3166)?;

    let (iso639_generated, mapping) = generate::iso639_module(&tab, &to_3166, &flags_dir)?;

    write_file(&root.join(ISO639_GENERATED), &iso639_generated)?;

    if let Some(path) = mapping_path {
        let mut o = csv::Writer::from_writer(File::create(path)?);

        for m in mapping {
            o.serialize(m)?;
        }
    }

    Ok(())
}

fn generate_iso3166(root: &Path) -> Result<()> {
    let flags_dir = ensure_submodule(root, FLAG_ICONS_DIR)?;

    let csv = read_input(root, ISO3166_CSV)?;
    write_file(
        &root.join(ISO3166_GENERATED),
        &generate::iso3166_module(&csv, &flags_dir)?,
    )?;
    Ok(())
}

fn generate_locales(root: &Path) -> Result<()> {
    let tab = read_input(root, ISO639_TAB)?;
    let csv = read_input(root, ISO3166_CSV)?;
    let json = read_input(root, LOCALES_JSON)?;

    let valid_languages = generate::language_ids(&tab)?;
    let valid_countries = generate::country_codes(&csv)?;

    write_file(
        &root.join(LOCALES_GENERATED),
        &generate::locales_module(&json, &valid_languages, &valid_countries)?,
    )?;
    Ok(())
}

/// Redraw livemix's icon everywhere it is used.
///
/// One drawing, several renderings. The tray gets a PNG per level per size, since
/// a host wants a choice of sizes and the icon carries the level; Windows gets an
/// `.ico` of the same picture at the sizes its shell picks between; everything
/// else gets markup, which scales itself.
///
/// The favicon is drawn at `Level::Clear` rather than at whatever the DSP is
/// doing. A tray icon is tinted because it is the only thing on screen saying
/// so; a tab is not, and a tab going red while the page behind it already said
/// as much would only be shouting. `Level::Clear` is the mixer's own colour, and
/// matches `$success-color` in the stylesheet.
///
/// The GNOME extension is the tray, so it gets the whole set: its panel icon
/// *is* the thing on screen saying how the DSP is doing.
fn generate_icons(root: &Path) -> Result<()> {
    let svg = icon::svg(systray::Level::Clear);
    write_file(&root.join(FAVICON_SVG), &svg)?;
    write_file(&root.join(DESKTOP_SVG), &svg)?;
    write_bytes(&root.join(WINDOWS_ICO), &icon::ico(systray::Level::Clear)?)?;

    let dir = root.join(TRAY_ICON_DIR);
    let gnome = root.join(GNOME_ICON_DIR);

    for level in systray::Level::ALL {
        for (size, png) in icon::pngs(level)? {
            write_bytes(&dir.join(tray_icon_file(level, size)), &png)?;
        }

        write_file(&gnome.join(gnome_icon_file(level)), &icon::svg(level))?;
    }

    write_file(&root.join(TRAY_ICONS_RS), &tray_icons_module())?;
    Ok(())
}

/// Where one icon lands, relative to [`TRAY_ICON_DIR`].
fn tray_icon_file(level: systray::Level, size: i32) -> String {
    format!("{}-{size}.png", icon::name(level))
}

/// Where one icon lands, relative to [`GNOME_ICON_DIR`]. `extension.js` builds
/// the same name from the level it is handed over the bus, which is why the stem
/// is `systray`'s word for the level and not one invented here.
fn gnome_icon_file(level: systray::Level) -> String {
    format!("livemix-{}.svg", icon::name(level))
}

/// The module which embeds those PNGs and hands them to `systray`.
///
/// It carries no width or height: a PNG states its own size, and `from_png`
/// reads it, so there is nothing here that could come to disagree with the file
/// beside it.
fn tray_icons_module() -> String {
    use std::fmt::Write;

    let mut o = String::new();

    _ = writeln!(
        o,
        "//! livemix's tray icons, drawn by `cargo run -p tools -- icons`."
    );
    _ = writeln!(o, "//!");
    _ = writeln!(
        o,
        "//! Generated; do not edit. The drawing is `crates/tools/src/icon.rs`,"
    );
    _ = writeln!(
        o,
        "//! which renders the same faders to the frontend's favicon in the same"
    );
    _ = writeln!(
        o,
        "//! pass. `systray` holds no opinion about what an icon looks like, so"
    );
    _ = writeln!(o, "//! this is where livemix states its own.");
    _ = writeln!(o);
    _ = writeln!(o, "use systray::{{Icons, Level, Pixmap}};");
    _ = writeln!(o);
    _ = writeln!(
        o,
        "/// The icon set to hand [`systray::Systray::with_icons`]."
    );
    _ = writeln!(o, "pub fn icons() -> Icons {{");
    _ = writeln!(o, "    Icons::new()");

    for level in systray::Level::ALL {
        let name = icon::name(level);
        _ = writeln!(
            o,
            "        .with(Level::{level:?}, decode(\"{name}\", &{}))",
            name.to_uppercase()
        );
    }

    _ = writeln!(o, "}}");
    _ = writeln!(o);
    _ = writeln!(
        o,
        "/// A PNG which does not decode is logged and left out rather than fatal."
    );
    _ = writeln!(
        o,
        "/// These are compiled in, so a failure is a mistake made at build time"
    );
    _ = writeln!(
        o,
        "/// and not a condition to handle; and a mixer which refused to start"
    );
    _ = writeln!(
        o,
        "/// over a picture would be the worst answer available to it."
    );
    _ = writeln!(
        o,
        "fn decode(level: &str, pngs: &[&'static [u8]]) -> Vec<Pixmap> {{"
    );
    _ = writeln!(o, "    pngs.iter()");
    _ = writeln!(
        o,
        "        .filter_map(|png| match Pixmap::from_png(png) {{"
    );
    _ = writeln!(o, "            Ok(pixmap) => Some(pixmap),");
    _ = writeln!(o, "            Err(error) => {{");
    _ = writeln!(
        o,
        "                tracing::warn!(\"Tray icon for {{level}} did not decode: {{error}}\");"
    );
    _ = writeln!(o, "                None");
    _ = writeln!(o, "            }}");
    _ = writeln!(o, "        }})");
    _ = writeln!(o, "        .collect()");
    _ = writeln!(o, "}}");

    for level in systray::Level::ALL {
        _ = writeln!(o);
        _ = writeln!(
            o,
            "static {}: [&[u8]; {}] = [",
            icon::name(level).to_uppercase(),
            icon::SIZES.len()
        );

        for size in icon::SIZES {
            _ = writeln!(
                o,
                "    include_bytes!(\"../assets/tray/{}\"),",
                tray_icon_file(level, size)
            );
        }

        _ = writeln!(o, "];");
    }

    o
}

fn download_languages(root: &Path) -> Result<()> {
    write_file(&root.join(ISO639_TAB), &generate::download_table()?)
}

fn download_countries(root: &Path) -> Result<()> {
    write_file(&root.join(ISO3166_CSV), &generate::download_countries()?)
}

fn download_locales(root: &Path) -> Result<()> {
    write_file(&root.join(LOCALES_JSON), &generate::download_locales()?)
}

fn read_input(root: &Path, relative: &str) -> Result<String> {
    let path = root.join(relative);
    fs::read_to_string(&path).with_context(|| anyhow!("Reading {}", path.display()))
}

/// Whether anything under `inputs` has moved since `outputs` were written.
///
/// mtimes rather than content, which is the one thing that would be *certain*:
/// hashing a few hundred SVGs to decide whether to read a few hundred SVGs is
/// the work this is here to skip. A missing output, or a clock that cannot be
/// read, answers yes — the safe way round to be wrong is the one that
/// regenerates.
///
/// **Directories are stamped as well as the files in them**, which is what makes
/// a *removed* icon count: deleting one leaves every surviving file older than
/// the generated list, and only the directory says otherwise.
fn stale(inputs: &[&Path], outputs: &[PathBuf]) -> Result<bool> {
    let mut written = None::<SystemTime>;

    for output in outputs {
        let Ok(at) = fs::metadata(output).and_then(|meta| meta.modified()) else {
            return Ok(true);
        };

        written = Some(match written {
            // The *oldest* of them: one list left behind by an interrupted run
            // is one list that has to be built again.
            Some(oldest) => oldest.min(at),
            None => at,
        });
    }

    let Some(written) = written else {
        return Ok(true);
    };

    for input in inputs {
        if newer_than(input, written)? {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Whether `path`, or anything under it, was touched after `written`.
///
/// Answers as soon as it finds one, so the ordinary case — something changed —
/// is not a walk of every icon in the tree, and the skipping case is the only
/// one that pays for the whole walk.
fn newer_than(path: &Path, written: SystemTime) -> Result<bool> {
    let Ok(meta) = fs::metadata(path) else {
        // An input that is not there is not a reason to regenerate: the
        // generators say so themselves, with a better error than this could.
        return Ok(false);
    };

    if meta.modified().is_ok_and(|at| at > written) {
        return Ok(true);
    }

    if !meta.is_dir() {
        return Ok(false);
    }

    for entry in fs::read_dir(path).with_context(|| anyhow!("Reading {}", path.display()))? {
        if newer_than(&entry?.path(), written)? {
            return Ok(true);
        }
    }

    Ok(false)
}

fn write_file(output: &Path, body: &str) -> Result<()> {
    write_bytes(output, body.as_bytes())
}

fn write_bytes(output: &Path, body: &[u8]) -> Result<()> {
    // Skip rewriting unchanged content so we don't bump the mtime (which would retrigger
    // Trunk's file watcher into a rebuild loop) or create needless git churn.
    if fs::read(output).is_ok_and(|existing| existing == body) {
        return Ok(());
    }

    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }

    fs::write(output, body).with_context(|| anyhow!("Writing {}", output.display()))?;
    println!("Wrote {}", output.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::time::{Duration, SystemTime};

    use super::stale;

    /// Written times set by hand rather than taken from the clock: a test that
    /// waits for the filesystem's own granularity is a test that is sometimes
    /// slower than the thing it is checking and sometimes wrong about it.
    fn stamp(path: &std::path::Path, at: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .expect("the file")
            .set_modified(at)
            .expect("a settable time");
    }

    /// The same, for a *directory*, which is what says an icon has been removed.
    ///
    /// **A directory is not opened the way a file is on Windows.** `CreateFile`
    /// refuses one outright unless it is told to expect it — that is what
    /// `FILE_FLAG_BACKUP_SEMANTICS` says, despite its name having nothing to do
    /// with backups — and asking for write access to a directory is refused as
    /// well, so what is asked for is the one right the call actually needs.
    ///
    /// Opening it as an ordinary file is what this did, which meant the whole of
    /// `cargo test -p tools` failed on Windows with "Access is denied" while the
    /// code under test was fine: `stale` reads these times through `metadata`,
    /// which has never needed a handle.
    #[cfg(windows)]
    fn stamp_dir(path: &std::path::Path, at: SystemTime) {
        use std::os::windows::fs::OpenOptionsExt;

        /// `FILE_WRITE_ATTRIBUTES`, which is what setting a time needs and all
        /// that it needs.
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;

        /// `FILE_FLAG_BACKUP_SEMANTICS`: the caller knows this may be a
        /// directory.
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

        File::options()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .expect("the directory")
            .set_modified(at)
            .expect("a settable time");
    }

    /// Everywhere else a directory is a file like any other.
    #[cfg(not(windows))]
    fn stamp_dir(path: &std::path::Path, at: SystemTime) {
        File::open(path)
            .expect("the directory")
            .set_modified(at)
            .expect("a settable time");
    }

    #[test]
    fn nothing_is_regenerated_until_something_moves() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let input = dir.path().join("icons");
        let output = dir.path().join("icons.scss");

        fs::create_dir(&input).expect("the input directory");
        fs::write(input.join("one.svg"), "<svg/>").expect("an icon");
        fs::write(&output, "// generated").expect("the generated list");

        let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        stamp(&input.join("one.svg"), then);
        stamp(&output, then + Duration::from_secs(1));

        // The directory itself is stamped as well as what is in it, since that
        // is what says an icon has been *removed*.
        stamp_dir(&input, then);

        let inputs = [input.as_path()];
        let outputs = [output.clone()];

        assert!(!stale(&inputs, &outputs).expect("an answer"));

        // An icon that has been edited.
        stamp(&input.join("one.svg"), then + Duration::from_secs(2));
        assert!(stale(&inputs, &outputs).expect("an answer"));

        // And a list that is simply not there, which is a fresh checkout.
        stamp(&input.join("one.svg"), then);
        fs::remove_file(&output).expect("the generated list");
        assert!(stale(&inputs, &outputs).expect("an answer"));
    }

    /// **The fallback finds the root from inside the tree**, which is the whole
    /// of what it is for: `tools` run as a binary rather than through cargo has
    /// no manifest dir to work back from, and where it was started is the only
    /// clue left.
    ///
    /// The deep case is the one worth pinning: the `CARGO_MANIFEST_DIR` branch
    /// above goes up exactly twice, and is right about every member today only
    /// because every member sits at `crates/<name>`. The walk does not have to
    /// know that, and this says so.
    #[test]
    fn the_root_is_found_by_walking_up_to_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        fs::write(at.join("Cargo.toml"), "[workspace]").expect("writing the manifest");
        fs::create_dir_all(at.join("crates/tools/src")).expect("making the crates");

        assert_eq!(
            super::search(&at.join("crates/tools/src")).as_deref(),
            Some(at)
        );

        let deep = at.join("crates/pod/macros/src");
        fs::create_dir_all(&deep).expect("making a nested crate");
        assert_eq!(super::search(&deep).as_deref(), Some(at));

        // Standing at the root is not failing to find it.
        assert_eq!(super::search(at).as_deref(), Some(at));
    }

    /// **Nothing found is an answer rather than a panic**, because
    /// [`super::workspace_root`] has a sentence to say about it — the one naming
    /// where it looked and what to run instead.
    #[test]
    fn somewhere_outside_a_workspace_finds_nothing() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        fs::create_dir_all(at.join("elsewhere")).expect("making a directory");

        assert_eq!(super::search(&at.join("elsewhere")), None);
    }

    /// **Both halves of the marker are required**, since either alone is met on
    /// the way up by accident: every crate has a `Cargo.toml`, so a crate would
    /// answer for the workspace, and `crates` is a common enough name to be
    /// somebody else's. A `Cargo.toml` that is a directory is not a manifest
    /// either, which an `exists` call would miss.
    #[test]
    fn one_half_of_the_marker_is_not_the_root() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let at = dir.path();

        let manifest_only = at.join("manifest-only");
        fs::create_dir_all(&manifest_only).expect("making a directory");
        fs::write(manifest_only.join("Cargo.toml"), "[package]").expect("writing a manifest");
        assert!(!super::is_root(&manifest_only));

        let crates_only = at.join("crates-only");
        fs::create_dir_all(crates_only.join("crates")).expect("making a directory");
        assert!(!super::is_root(&crates_only));

        let reversed = at.join("reversed");
        fs::create_dir_all(reversed.join("Cargo.toml")).expect("making a directory");
        fs::write(reversed.join("crates"), "not a directory").expect("writing a file");
        assert!(!super::is_root(&reversed));
    }
}
