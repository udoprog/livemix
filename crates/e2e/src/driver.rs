//! Which browser the suite drives, and the WebDriver server that drives it.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{Context, Result, anyhow, bail};
use thirtyfour::common::capabilities::firefox::FirefoxPreferences;
use thirtyfour::prelude::*;

/// A browser this suite knows how to drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Firefox,
    Chrome,
}

/// Which desk `E2E_THEME` asks the browser to report, or `None` where it says
/// nothing and the machine answers for itself. Nothing in the suite presses the
/// theme setting, so without this every run is read in daylight and the dark
/// desk is never looked at.
fn forced_dark() -> Option<bool> {
    match std::env::var("E2E_THEME").ok()?.as_str() {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

fn motion_preference(value: &str) -> Result<bool> {
    match value {
        "reduce" => Ok(true),
        "normal" => Ok(false),
        _ => bail!("E2E_MOTION must be reduce or normal, got {value:?}"),
    }
}

fn forced_motion() -> Result<Option<bool>> {
    match std::env::var("E2E_MOTION") {
        Ok(value) => motion_preference(&value).map(Some),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error).context("reading E2E_MOTION"),
    }
}

impl Engine {
    /// Every engine, in the order a run with no preference tries them.
    pub const ALL: [Engine; 2] = [Engine::Firefox, Engine::Chrome];

    /// The WebDriver server that drives this engine.
    pub fn driver(self) -> &'static str {
        match self {
            Engine::Firefox => "geckodriver",
            Engine::Chrome => "chromedriver",
        }
    }

    /// What to call this engine where somebody reads it.
    pub fn name(self) -> &'static str {
        match self {
            Engine::Firefox => "firefox",
            Engine::Chrome => "chrome",
        }
    }

    /// The capabilities a session is opened with, headless unless asked
    /// otherwise.
    pub fn capabilities(self, headed: bool) -> Result<Capabilities> {
        self.with_preferences(headed, forced_dark(), forced_motion()?)
    }

    fn with_preferences(
        self,
        headed: bool,
        dark: Option<bool>,
        reduced_motion: Option<bool>,
    ) -> Result<Capabilities> {
        match self {
            Engine::Firefox => {
                let mut caps = DesiredCapabilities::firefox();

                if !headed {
                    caps.add_arg("--headless")?;
                }

                if dark.is_some() || reduced_motion.is_some() {
                    let mut prefs = FirefoxPreferences::new();
                    if let Some(dark) = dark {
                        prefs.set("ui.systemUsesDarkTheme", i64::from(dark))?;
                    }
                    if let Some(reduced) = reduced_motion {
                        prefs.set("ui.prefersReducedMotion", i64::from(reduced))?;
                    }
                    caps.set_preferences(prefs)?;
                }

                Ok(caps.into())
            }
            Engine::Chrome => {
                let mut caps = DesiredCapabilities::chrome();

                if !headed {
                    caps.add_arg("--headless=new")?;
                }

                if dark.is_some() {
                    bail!("E2E_THEME is a Firefox preference and chrome has no answer for it");
                }
                if reduced_motion.is_some() {
                    bail!("E2E_MOTION is a Firefox preference and chrome has no answer for it");
                }

                Ok(caps.into())
            }
        }
    }

    /// Where this engine's driver already is, or `None` for a machine that has
    /// not got one.
    pub(crate) fn installed(self) -> Option<PathBuf> {
        if let Some(path) = on_path(self.driver()) {
            return Some(path);
        }

        let cached = crate::fetch::cached(self).ok()?;
        cached.is_file().then_some(cached)
    }

    /// Whether this engine can be driven without fetching anything.
    pub fn available(self) -> bool {
        self.installed().is_some()
    }

    /// Whether this engine's browser is here, whether or not its driver is.
    pub fn browser_present(self) -> bool {
        match self {
            Engine::Firefox => false,
            Engine::Chrome => crate::fetch::chrome_present(),
        }
    }

    /// The first engine whose driver this machine has — failing that, the first
    /// whose *browser* it has, which a fetch can finish.
    pub fn detect() -> Option<Engine> {
        Engine::ALL
            .into_iter()
            .find(|engine| engine.available())
            .or_else(|| {
                Engine::ALL
                    .into_iter()
                    .find(|engine| engine.browser_present())
            })
    }

    /// [`Engine::detect`], or an error naming what would have satisfied it.
    pub fn require() -> Result<Engine> {
        if let Some(engine) = Engine::detect() {
            return Ok(engine);
        }

        let drivers = Engine::ALL
            .map(|engine| format!("{} (for {})", engine.driver(), engine.name()))
            .join(", ");

        bail!(
            "No browser this suite can drive. It needs either a WebDriver server \
             on PATH — one of: {drivers} — or a Chrome it can fetch a matching \
             chromedriver for, which it does by itself into target/e2e."
        )
    }

    /// Where this engine's driver is, fetching one if that is the only way.
    pub(crate) fn provision(self) -> Result<PathBuf> {
        if let Some(path) = self.installed() {
            return Ok(path);
        }

        crate::fetch::fetch(self)
    }
}

impl fmt::Display for Engine {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Engine {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        for engine in Engine::ALL {
            if input.eq_ignore_ascii_case(engine.name()) {
                return Ok(engine);
            }
        }

        match input.to_ascii_lowercase().as_str() {
            "gecko" => Ok(Engine::Firefox),
            "chromium" => Ok(Engine::Chrome),
            _ => {
                let names = Engine::ALL.map(Engine::name).join(", ");
                Err(anyhow!(
                    "{input:?} is not a browser this suite drives: {names}"
                ))
            }
        }
    }
}

/// Where `name` is on `PATH`, taking the platform's executable suffix into
/// account.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;

    let suffixes: Vec<String> = match cfg!(windows) {
        true => std::env::var("PATHEXT")
            .unwrap_or_else(|_| String::from(".EXE"))
            .split(';')
            .map(str::to_ascii_lowercase)
            .chain([String::new()])
            .collect(),
        false => vec![String::new()],
    };

    for dir in std::env::split_paths(&path) {
        for suffix in &suffixes {
            let candidate = dir.join(format!("{name}{suffix}"));

            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// A running WebDriver server, and the address it answers on.
pub(crate) struct Driver {
    engine: Engine,
    process: tokio::process::Child,
    stdout: tokio::io::BufReader<tokio::process::ChildStdout>,
    stderr: tokio::io::BufReader<tokio::process::ChildStderr>,
    pub(crate) address: SocketAddr,
}

impl Driver {
    /// Start one, and do not return until it says where it is answering.
    pub(crate) async fn new(engine: Engine, buf: &mut String) -> Result<Self> {
        use std::process::Stdio;

        use tokio::io::{AsyncBufReadExt, BufReader};
        use tokio::process::Command;

        let driver = engine.driver();

        let binary = engine.installed().with_context(|| {
            anyhow!(
                "No {} to drive {engine} with. It is provisioned once before the \
                 run starts; see `harness::choose`.",
                engine.driver()
            )
        })?;

        let mut process = Command::new(&binary)
            .args(engine.port_args())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .with_context(|| anyhow!("Failed to spawn {} to drive {engine}", binary.display()))?;

        let mut stdout = BufReader::new(process.stdout.take().context("missing stdout")?);
        let stderr = BufReader::new(process.stderr.take().context("missing stderr")?);

        let mut said = String::new();

        let address = loop {
            buf.clear();

            if stdout.read_line(buf).await? == 0 {
                bail!(
                    "{driver} stopped before it said where it was listening.{}",
                    quoted(&said)
                );
            }

            said.push_str(buf);

            if let Some(address) = engine.address_of(buf) {
                break address;
            }

            if said.lines().count() > READY_LINES {
                bail!(
                    "{driver} did not say where it was listening in its first \
                     {READY_LINES} lines.{}",
                    quoted(&said)
                );
            }
        };

        Ok(Self {
            engine,
            process,
            stdout,
            stderr,
            address,
        })
    }

    /// Which engine this is driving, for whatever reads it back.
    #[inline]
    pub(crate) fn engine(&self) -> Engine {
        self.engine
    }

    #[inline]
    pub(crate) async fn io(
        &mut self,
        stdout: &mut String,
        stderr: &mut String,
    ) -> Result<(usize, usize)> {
        use tokio::io::AsyncBufReadExt;

        stdout.clear();
        stderr.clear();

        tokio::select! {
            n = self.stdout.read_line(stdout) => {
                let n = n?;
                Ok((n, 0))
            }
            n = self.stderr.read_line(stderr) => {
                let n = n?;
                Ok((0, n))
            }
        }
    }

    #[inline]
    pub(crate) async fn kill(&mut self) -> Result<()> {
        self.process.kill().await?;
        Ok(())
    }

    #[inline]
    pub(crate) async fn wait(&mut self) -> Result<std::process::ExitStatus> {
        Ok(self.process.wait().await?)
    }
}

/// How many lines of a driver's greeting are read while waiting for it to say it
/// is listening. chromedriver takes four; the rest is headroom for a version
/// that says more.
const READY_LINES: usize = 16;

impl Engine {
    /// How this engine's driver is told to serve on a port of its own choosing.
    fn port_args(self) -> &'static [&'static str] {
        match self {
            Engine::Firefox => &["--port", "0"],
            Engine::Chrome => &["--port=0"],
        }
    }

    /// The address a line of the driver's greeting announces, if it is the line
    /// that announces one.
    fn address_of(self, line: &str) -> Option<SocketAddr> {
        match self {
            Engine::Firefox => {
                let at = line.find("Listening on ")? + "Listening on ".len();
                line[at..].trim().parse().ok()
            }
            Engine::Chrome => {
                const SAID: &str = "started successfully on port ";

                let at = line.find(SAID)? + SAID.len();
                let port: u16 = line[at..].trim().trim_end_matches('.').parse().ok()?;

                Some(SocketAddr::from(([127, 0, 0, 1], port)))
            }
        }
    }
}

/// Whatever the driver managed to say, set off so it reads as its words rather
/// than as this suite's.
fn quoted(said: &str) -> String {
    match said.trim() {
        "" => String::from(" It printed nothing."),
        said => format!(" It said:\n{said}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Engine, motion_preference};

    #[test]
    fn motion_preferences_are_explicit_and_do_not_replace_theme_preferences() {
        assert!(motion_preference("reduce").unwrap());
        assert!(!motion_preference("normal").unwrap());
        for invalid in ["", "false", "off", "reduced"] {
            assert!(motion_preference(invalid).is_err());
        }
        for reduced in [false, true] {
            let caps = Engine::Firefox
                .with_preferences(false, Some(true), Some(reduced))
                .unwrap();
            let prefs = &caps["moz:firefoxOptions"]["prefs"];
            assert_eq!(prefs["ui.systemUsesDarkTheme"], 1);
            assert_eq!(prefs["ui.prefersReducedMotion"], i64::from(reduced));
            let error = Engine::Chrome
                .with_preferences(false, None, Some(reduced))
                .unwrap_err();
            assert!(error.to_string().contains("E2E_MOTION"));
        }
        let caps = Engine::Firefox.with_preferences(false, None, None).unwrap();
        assert!(caps["moz:firefoxOptions"].get("prefs").is_none());
        assert!(Engine::Chrome.with_preferences(false, None, None).is_ok());
    }

    /// **Every engine is named, parses back, and has a driver of its own.** The
    /// list is short enough that this looks like ceremony and is not: a third
    /// entry added with a copied `name` would make `--browser` reach the wrong
    /// one, silently, and the suite would report the engine it was not running.
    #[test]
    fn every_engine_round_trips_through_its_name() {
        for engine in Engine::ALL {
            assert_eq!(engine.name().parse::<Engine>().unwrap(), engine);

            assert_eq!(
                engine.name().to_uppercase().parse::<Engine>().unwrap(),
                engine
            );
        }

        for pair in Engine::ALL.windows(2) {
            assert_ne!(pair[0].name(), pair[1].name());
            assert_ne!(pair[0].driver(), pair[1].driver());
        }
    }

    /// A name nothing answers to says what would have worked, rather than
    /// failing somewhere further in with a spawn error naming one binary.
    #[test]
    fn a_browser_nothing_drives_is_refused_with_the_list() {
        let error = "safari".parse::<Engine>().unwrap_err().to_string();

        for engine in Engine::ALL {
            assert!(
                error.contains(engine.name()),
                "{error} does not offer {engine}"
            );
        }
    }

    /// **Each driver's greeting is read for the port it took, and only the line
    /// that carries one counts.**
    #[test]
    fn each_driver_is_read_for_the_port_it_took() {
        use std::net::SocketAddr;

        let gecko = "1730000000\tgeckodriver\tINFO\tListening on 127.0.0.1:51234";

        let chrome = [
            "Starting ChromeDriver 151.0.7922.138 (abcdef) on port 0",
            "Only local connections are allowed.",
            "Please see https://chromedriver.chromium.org/security-considerations \
             for suggestions on keeping ChromeDriver safe.",
            "ChromeDriver was started successfully on port 52725.",
        ];

        let expect = |port| Some(SocketAddr::from(([127, 0, 0, 1], port)));

        assert_eq!(Engine::Firefox.address_of(gecko), expect(51234));
        assert_eq!(Engine::Chrome.address_of(gecko), None);

        assert_eq!(Engine::Chrome.address_of(chrome[3]), expect(52725));

        for line in &chrome[..3] {
            assert_eq!(
                Engine::Chrome.address_of(line),
                None,
                "{line:?} is not where the port is"
            );
            assert_eq!(Engine::Firefox.address_of(line), None);
        }
    }

    /// **Both are told to pick a port, which is what makes starting several at
    /// once safe** — and the two spellings are not interchangeable.
    /// chromedriver answers a separated `--port 0` with its usage and an exit.
    #[test]
    fn each_driver_is_told_to_pick_its_own_port() {
        for engine in Engine::ALL {
            let args = engine.port_args();

            assert!(
                args.iter().any(|arg| arg.contains('0')),
                "{engine} is not asking for a port of the driver's choosing"
            );
        }

        assert_eq!(Engine::Firefox.port_args(), ["--port", "0"]);
        assert_eq!(Engine::Chrome.port_args(), ["--port=0"]);
    }

    /// The suite asks the machine what it can drive before it tries to drive
    /// anything, so a machine with neither driver is told what to install
    /// instead of being handed a spawn error naming one binary.
    #[test]
    fn a_machine_with_no_driver_is_told_what_would_have_worked() {
        if Engine::detect().is_some() {
            assert!(Engine::require().is_ok());
            return;
        }

        let error = Engine::require().unwrap_err().to_string();

        for engine in Engine::ALL {
            assert!(
                error.contains(engine.driver()),
                "{error} does not name a driver"
            );
        }
    }
}
