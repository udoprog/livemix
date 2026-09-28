use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::thread;
use std::time::SystemTime;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};

mod generate;
mod icon;
mod vendor;

const FLAGS_DIR: &str = "crates/web/flags";
const ICONS_DIR: &str = "crates/web/icons";

const ISO639_TAB: &str = "crates/iso639/data/iso-639-3.tab";
const ISO639_TO_3166: &str = "crates/iso639/data/to-3166.csv";
const ISO3166_CSV: &str = "crates/iso3166/data/all.csv";
const LOCALES_JSON: &str = "crates/locales/data/locales.json";

const ISO639_GENERATED: &str = "crates/iso639/src/generated.rs";
const ISO3166_GENERATED: &str = "crates/iso3166/src/generated.rs";
const LOCALES_GENERATED: &str = "crates/locales/src/generated.rs";

const TAPS_DIR: &str = "crates/web/taps";

const WEB_SRC_DIR: &str = "crates/web/src";
const WEB_STYLE_DIR: &str = "crates/web/style";
const WEB_LOCALE: &str = "crates/web/locales/en-US.ftl";

const FLAGS_SCSS: &str = "crates/web/style/_flags_generated.scss";
const ICONS_SCSS: &str = "crates/web/style/_icons_generated.scss";
const TAPS_SCSS: &str = "crates/web/style/_taps_generated.scss";

const FAVICON_SVG: &str = "crates/web/assets/favicon.svg";
const DESKTOP_SVG: &str = "crates/livemix/assets/livemix.svg";
const WINDOWS_ICO: &str = "crates/livemix/assets/livemix.ico";
const TRAY_ICON_DIR: &str = "crates/livemix/assets/tray";
const TRAY_ICONS_RS: &str = "crates/livemix/src/tray_icons.rs";
const GNOME_ICON_DIR: &str = "crates/livemix/assets/gnome-extension/icons";

/// Refresh the bundled datasets and the source/style files generated from them. With no
/// subcommand it regenerates everything from the committed inputs.
///
/// The `check-` subcommands write nothing. They run the sweeps `cargo test -p web` gates
/// on, and print what those find instead of asserting it.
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
    Scss,
    Iso639,
    Iso3166,
    Locales,
    /// Redraw livemix's own icon: the tray, the favicon and the desktop entry.
    Icons,
    DownloadLanguages,
    DownloadCountries,
    DownloadLocales,
    /// Refresh the vendored SVG sets from the revisions `vendor.rs` pins, and
    /// rewrite the attribution manifest beside their licences.
    DownloadIcons,
    DownloadAll,
    /// Report every class the markup writes that no rule, generated name or
    /// allowance accounts for.
    CheckClasses,
    /// Report every localized key the code asks for and the catalog has not
    /// got, and every key the catalog has that nothing asks for.
    CheckL10n,
    /// Report every test id two different files write that the allowance
    /// list does not answer for, and every allowance nothing shares any more.
    CheckTestIds,
}

fn main() -> Result<()> {
    let root = workspace_root()?;
    let cli = Cli::parse();

    match &cli.command {
        None => {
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
        Some(Command::DownloadIcons) => download_icons(&root)?,
        Some(Command::DownloadAll) => {
            download_languages(&root)?;
            download_countries(&root)?;
            download_locales(&root)?;
            download_icons(&root)?;
        }
        Some(Command::CheckClasses) => check_classes(&root)?,
        Some(Command::CheckL10n) => check_l10n(&root)?,
        Some(Command::CheckTestIds) => check_test_ids(&root)?,
    }

    Ok(())
}

/// The workspace root, derived from this crate's manifest dir (`<root>/crates/tools`).
fn workspace_root() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        if let Some(root) = Path::new(&dir).ancestors().nth(2) {
            return Ok(root.to_path_buf());
        }
    }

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
fn search(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|dir| is_root(dir))
        .map(Path::to_path_buf)
}

/// Whether this directory is the workspace root: the workspace manifest *beside the crates
/// it names*.
fn is_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("crates").is_dir()
}

/// A vendored SVG set, which is committed and so is only ever missing because somebody
/// deleted it. Re-fetching is a command rather than a repair, since it goes to the network.
fn vendored(root: &Path, relative: &str) -> Result<PathBuf> {
    let path = root.join(relative);

    if !path.is_dir() {
        bail!(
            "The vendored SVGs are missing ({}).\n\
             Run: cargo run -p tools -- download-icons",
            path.display()
        );
    }

    Ok(path)
}

/// **The one generator on a hot path.** It is Trunk's pre-build hook, so it runs
/// before every frontend build the browser suite makes and every one a
/// `trunk serve` makes while a stylesheet is being worked on — where the rest of
/// these are run by hand, once, when an input changes.
fn generate_scss(root: &Path) -> Result<()> {
    let flags_dir = vendored(root, FLAGS_DIR)?;
    let icons_dir = vendored(root, ICONS_DIR)?;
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
    let flags_dir = vendored(root, FLAGS_DIR)?;

    let tab = read_input(root, ISO639_TAB)?;
    let to_3166 = read_input(root, ISO639_TO_3166)?;

    let (iso639_generated, mapping) = generate::iso639_module(&tab, &to_3166, &flags_dir)?;

    write_rust_file(&root.join(ISO639_GENERATED), &iso639_generated)?;

    if let Some(path) = mapping_path {
        let mut o = csv::Writer::from_writer(File::create(path)?);

        for m in mapping {
            o.serialize(m)?;
        }
    }

    Ok(())
}

fn generate_iso3166(root: &Path) -> Result<()> {
    let flags_dir = vendored(root, FLAGS_DIR)?;

    let csv = read_input(root, ISO3166_CSV)?;
    write_rust_file(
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

    write_rust_file(
        &root.join(LOCALES_GENERATED),
        &generate::locales_module(&json, &valid_languages, &valid_countries)?,
    )?;
    Ok(())
}

/// Redraw livemix's icon everywhere it is used. The frontend references the
/// copied asset after its base URL, preserving mounted paths without Trunk
/// hashing a second icon copy.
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

    write_rust_file(&root.join(TRAY_ICONS_RS), &tray_icons_module())?;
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

/// The class sweep with somewhere to print. The verdict is the one
/// `web::classes` asserts; what this adds is the list, and a file per finding.
fn check_classes(root: &Path) -> Result<()> {
    let style = root.join(WEB_STYLE_DIR);
    let report = sweep::check_classes(&style, &root.join(WEB_SRC_DIR))?;
    let colours = sweep::check_colours(&style)?;
    let importance = sweep::check_importance(&style)?;
    let duplicates = sweep::check_duplicates(&style)?;

    println!(
        "{} classes written, {} names accounted for by a rule or a generated list.",
        report.written, report.styled
    );

    println!(
        "{} colours stand for a custom property, and no legacy call may be handed one.",
        colours.var_backed
    );

    for (class, at) in &report.unaccounted {
        println!("{at}: {class} is written and nothing styles it");
    }

    for (selector, at) in &report.dead {
        println!("{at}: {selector} is a rule and nothing writes it");
    }

    for class in &report.unneeded {
        println!("{class} is on the allowance list and nothing writes it");
    }

    for class in &report.unstyled {
        println!("{class} is on the STYLED_ONLY list and no rule names it any more");
    }

    for class in &report.now_written {
        println!("{class} is on the STYLED_ONLY list and the sweep now sees it written directly");
    }

    for (call, at) in &colours.legacy {
        println!("{at}: {call} hands a custom property to a legacy call; use theme.alpha()");
    }

    for (declaration, at) in &importance.forced {
        println!("{at}: {declaration} is !important outside the reduced-motion block");
    }

    for (selector, at, count) in &duplicates.repeated {
        println!("{at}: {selector} is ruled by {count} top-level rules");
    }

    if !report.is_clean() || !colours.is_clean() || !importance.is_clean() || !duplicates.is_clean()
    {
        bail!(
            "{} classes nothing accounts for, {} rules nothing writes, {} allowances \
             nothing needs, {} STYLED_ONLY entries no rule names, {} STYLED_ONLY entries \
             now written directly, {} legacy colour calls, {} !important declarations and {} selectors \
             ruled twice in one file. Give one a rule or a \
             writer, an entry on the allowance list with a reason, or delete it.",
            report.unaccounted.len(),
            report.dead.len(),
            report.unneeded.len(),
            report.unstyled.len(),
            report.now_written.len(),
            colours.legacy.len(),
            importance.forced.len(),
            duplicates.repeated.len()
        );
    }

    println!("Nothing dangling.");
    Ok(())
}

/// The test id sweep with somewhere to print. The verdict is the one
/// `web::test_ids` asserts; what this adds is the files behind each finding.
fn check_test_ids(root: &Path) -> Result<()> {
    let report = sweep::check_test_ids(&root.join(WEB_SRC_DIR))?;

    println!(
        "{} test ids written, in {} places.",
        report.written, report.writes
    );

    for (id, files) in &report.shared {
        println!("{id} is written by {}", files.join(", "));
    }

    for id in &report.unneeded {
        println!("{id} is on the allowance list and no two files write it any more");
    }

    if !report.is_clean() {
        bail!(
            "{} test ids more than one file writes, and {} allowances nothing needs. \
             Rename one side, give the id an entry on the allowance list with a \
             reason, or take the entry off.",
            report.shared.len(),
            report.unneeded.len(),
        );
    }

    println!("No test id is shared.");
    Ok(())
}

/// The string sweep, both directions at once: half a rename leaves a finding on
/// one side and none on the other, so printing them together says which half.
fn check_l10n(root: &Path) -> Result<()> {
    let report = sweep::check_l10n(&root.join(WEB_LOCALE), &root.join(WEB_SRC_DIR))?;

    println!(
        "{} keys defined, asked for in {} places.",
        report.defined, report.asked
    );

    for (key, at) in &report.missing {
        println!("{at}: {key} is asked for and the catalog has not got it");
    }

    for key in &report.dangling {
        println!("{WEB_LOCALE}: {key} is defined and nothing asks for it");
    }

    if !report.is_clean() {
        bail!(
            "{} keys missing and {} with nothing asking for them.",
            report.missing.len(),
            report.dangling.len()
        );
    }

    println!("Nothing dangling.");
    Ok(())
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

/// Refresh the vendored SVGs. The heroicons set is taken whole; the flags are
/// taken per defined language, which is why this reads the ISO 639 mapping
/// before it fetches anything.
fn download_icons(root: &Path) -> Result<()> {
    let to_3166 = read_input(root, ISO639_TO_3166)?;
    let flags = generate::flag_codes(&to_3166, vendor::FALLBACK_FLAG)?;
    vendor::sync(root, &flags)
}

fn read_input(root: &Path, relative: &str) -> Result<String> {
    let path = root.join(relative);
    fs::read_to_string(&path).with_context(|| anyhow!("Reading {}", path.display()))
}

/// Whether anything under `inputs` has moved since `outputs` were written.
fn stale(inputs: &[&Path], outputs: &[PathBuf]) -> Result<bool> {
    let mut written = None::<SystemTime>;

    for output in outputs {
        let Ok(at) = fs::metadata(output).and_then(|meta| meta.modified()) else {
            return Ok(true);
        };

        written = Some(match written {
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
fn newer_than(path: &Path, written: SystemTime) -> Result<bool> {
    let Ok(meta) = fs::metadata(path) else {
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

/// Format generated Rust to avoid regeneration-only diffs. The Trunk pre-build
/// hook generates Sass and does not reach this function.
fn write_rust_file(output: &Path, body: &str) -> Result<()> {
    write_file(output, &rustfmt(output, body)?)
}

/// **A missing or unhappy rustfmt yields the text unformatted rather than an
/// error**, so a generator never stops working over how its output is spaced.
/// It says so on stdout, because the diff is how you would otherwise find out.
fn rustfmt(output: &Path, body: &str) -> Result<String> {
    let mut child = match process::Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout", "--quiet"])
        .stdin(process::Stdio::piped())
        .stdout(process::Stdio::piped())
        .stderr(process::Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            println!(
                "rustfmt is not on the PATH; writing {} unformatted",
                output.display()
            );

            return Ok(body.to_owned());
        }
        Err(e) => {
            return Err(e).with_context(|| anyhow!("Running rustfmt for {}", output.display()));
        }
    };

    // On its own thread because these inputs run to six figures of lines: a
    // write big enough to fill the pipe blocks until rustfmt reads, and rustfmt
    // blocks writing a stdout nobody is draining yet.
    let stdin = child.stdin.take().context("rustfmt took no stdin")?;
    let owned = body.to_owned();

    let writer = thread::spawn(move || {
        let mut stdin = stdin;
        stdin.write_all(owned.as_bytes())
    });

    let out = child
        .wait_with_output()
        .with_context(|| anyhow!("Waiting for rustfmt on {}", output.display()))?;

    let wrote = writer
        .join()
        .map_err(|_| anyhow!("rustfmt writer panicked"))?;

    if !out.status.success() || wrote.is_err() {
        println!(
            "rustfmt refused {}; writing it unformatted:\n{}",
            output.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );

        return Ok(body.to_owned());
    }

    String::from_utf8(out.stdout)
        .with_context(|| anyhow!("rustfmt returned non-UTF-8 for {}", output.display()))
}

fn write_bytes(output: &Path, body: &[u8]) -> Result<()> {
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

        stamp_dir(&input, then);

        let inputs = [input.as_path()];
        let outputs = [output.clone()];

        assert!(!stale(&inputs, &outputs).expect("an answer"));

        stamp(&input.join("one.svg"), then + Duration::from_secs(2));
        assert!(stale(&inputs, &outputs).expect("an answer"));

        stamp(&input.join("one.svg"), then);
        fs::remove_file(&output).expect("the generated list");
        assert!(stale(&inputs, &outputs).expect("an answer"));
    }

    /// **The fallback finds the root from inside the tree**, which is the whole
    /// of what it is for: `tools` run as a binary rather than through cargo has
    /// no manifest dir to work back from, and where it was started is the only
    /// clue left.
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
