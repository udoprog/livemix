//! Which browser the suite drives, and the WebDriver server that drives it.
//!
//! **The suite is written against WebDriver, not against Firefox.** Everything
//! a test says goes over the wire as a WebDriver command, and `thirtyfour`
//! speaks it to whatever is listening — so the engine is a fact about how the
//! run was started rather than something the tests know. What differs between
//! two of them is small and lives here: which binary serves WebDriver, how it is
//! told which port to serve on, how it says it is ready, and what capabilities
//! ask for a window nobody has to watch.
//!
//! # Why two engines rather than one
//!
//! A UI tested on one engine is a UI tested on one engine, and the two do not
//! lay text out identically — so a suite that reads rendered geometry is
//! measuring one browser's opinion of it. That is worth knowing about.
//!
//! The immediate reason is smaller and more practical: the machine livemix's
//! Windows backend is developed on has Chrome and no Firefox, so every change to
//! the frontend made there was shipped unseen. A suite that cannot run is a
//! suite that is not testing anything.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::{Context, Result, anyhow, bail};
use thirtyfour::prelude::*;

/// A browser this suite knows how to drive.
///
/// Not a list of browsers that *work* — that is a fact about the machine, and
/// [`Engine::found`] is what asks it. This is the list of ones the suite has
/// been told the two or three things about that differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Firefox,
    Chrome,
}

impl Engine {
    /// Every engine, in the order a run with no preference tries them.
    ///
    /// Firefox first because it is what the suite was written against and what
    /// CI has, so a machine with both keeps behaving the way it did.
    pub const ALL: [Engine; 2] = [Engine::Firefox, Engine::Chrome];

    /// The WebDriver server that drives this engine.
    ///
    /// Neither ships with the browser and neither can be conjured: `geckodriver`
    /// is a Mozilla release and `chromedriver` is published per Chrome major
    /// version by Chrome for Testing. A machine has to have been given one.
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
    ///
    /// **Two spellings of one request.** Firefox has taken `--headless` since it
    /// had a headless mode at all. Chrome's old headless was a separate binary
    /// with its own bugs, and `--headless=new` is the one that is the browser
    /// with the window left undrawn — which is what a UI suite has to be
    /// testing, since the old one differed in exactly the layout and paint
    /// behaviour a test looks at.
    pub fn capabilities(self, headed: bool) -> Result<Capabilities> {
        match self {
            Engine::Firefox => {
                let mut caps = DesiredCapabilities::firefox();

                if !headed {
                    caps.add_arg("--headless")?;
                }

                Ok(caps.into())
            }
            Engine::Chrome => {
                let mut caps = DesiredCapabilities::chrome();

                if !headed {
                    caps.add_arg("--headless=new")?;
                }

                Ok(caps.into())
            }
        }
    }

    /// Where this engine's driver already is, or `None` for a machine that has
    /// not got one.
    ///
    /// **`PATH` first, and a fetched copy second.** Somebody who installed a
    /// driver deliberately has answered the question, and a cached download that
    /// won out over it would be the suite quietly ignoring what it was given —
    /// which is also the escape hatch when a Chrome is newer than the index (see
    /// [`crate::fetch`]).
    pub(crate) fn installed(self) -> Option<PathBuf> {
        if let Some(path) = on_path(self.driver()) {
            return Some(path);
        }

        // A workspace we cannot locate is reported here as "no driver cached",
        // which is a worse sentence than the truth. It is deliberate and it is
        // narrow: `installed` answers `Option` because the ordinary answer is
        // "not installed", and the only way to reach this is a binary run
        // outside cargo from outside the workspace — where `on_path` above has
        // already had its say. If that ever stops being unreachable, this wants
        // to become a `Result` rather than a quieter `None`.
        let cached = crate::fetch::cached(self).ok()?;
        cached.is_file().then_some(cached)
    }

    /// Whether this engine can be driven without fetching anything.
    ///
    /// Asked rather than assumed so that a run with no `--browser` works on
    /// either machine without being told which one it is on. See
    /// [`Engine::detect`].
    pub fn available(self) -> bool {
        self.installed().is_some()
    }

    /// Whether this engine's browser is here, whether or not its driver is.
    ///
    /// The question [`Engine::detect`] falls back on: a machine with Chrome and
    /// no chromedriver can be *made* to work, and one with neither cannot, so
    /// they are different answers and only the second is worth refusing over.
    pub fn browser_present(self) -> bool {
        match self {
            // Fetching is Chrome's alone; see `crate::fetch`. Firefox is not
            // looked for, because finding it would not change what happens.
            Engine::Firefox => false,
            Engine::Chrome => crate::fetch::chrome_present(),
        }
    }

    /// The first engine whose driver this machine has — failing that, the first
    /// whose *browser* it has, which a fetch can finish.
    ///
    /// `None` is not an error here: the run has not started, and the message
    /// worth printing names every engine rather than the one that was tried
    /// first. See [`Engine::require`].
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
    ///
    /// **The one place the suite explains itself to somebody who cannot run
    /// it.** "No such file or directory: geckodriver" is what this used to say,
    /// from inside a spawn, on a machine that had Chrome sitting right there.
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
    ///
    /// Called once at the start of a run rather than per browser, so a machine
    /// that has to download one does it while nothing is waiting on it and says
    /// so once.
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

        // `gecko` and `chromium` are what a hand types often enough to be worth
        // taking, and neither is ambiguous.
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
///
/// Hand-rolled rather than a crate: it is one directory walk, and what it is
/// used for is a question the suite asks twice at startup and never again.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;

    // `PATHEXT` is the list Windows uses to turn `chromedriver` into
    // `chromedriver.exe`; an empty first entry so a name given with its own
    // extension is still tried as written.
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
    ///
    /// **The driver picks its own port and says which**, which is what keeps
    /// this race-free with several browsers starting at once: nothing here binds
    /// a socket and lets it go in the hope that it is still free by the time the
    /// driver gets to it. Both take a zero and both announce the result; what
    /// differs is how the flag is spelled and what the announcement reads like.
    /// See [`Engine::port_args`] and [`Engine::address_of`].
    pub(crate) async fn new(engine: Engine, buf: &mut String) -> Result<Self> {
        use std::process::Stdio;

        use tokio::io::{AsyncBufReadExt, BufReader};
        use tokio::process::Command;

        let driver = engine.driver();

        // **Looked up, never fetched.** This runs inside the runtime, and
        // fetching is `reqwest::blocking`, which panics rather than works when
        // it is called from inside one. `harness` provisions before the runtime
        // exists and this is the same path handed back, so the only way to reach
        // the error below is to have skipped that.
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

        // **Read until it says it is listening, rather than reading one line.**
        // geckodriver's first line is its announcement; chromedriver's is a
        // banner, followed by a note about local connections and a link, and the
        // announcement is fourth. Reading one line and looking in it was right
        // for exactly one of them.
        //
        // Everything read on the way is kept, because the case worth debugging
        // is a driver that said something *else* — a usage message from a flag
        // it did not like, a version mismatch with the browser — and reporting
        // "it stopped" while holding the reason is the least useful thing this
        // could do with it.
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

            // A driver that is going to announce itself does so in its first few
            // lines. Bounded so a driver that never does is a failure with
            // something to read rather than a suite that hangs.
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
    ///
    /// **Both take a zero and pick one**, which is what makes this race-free:
    /// nothing here binds a socket and lets it go in the hope that it is still
    /// free a moment later, and two drivers started at once cannot be handed the
    /// same number.
    ///
    /// The two spellings are not interchangeable. geckodriver uses a
    /// conventional parser and takes the value as the next argument;
    /// chromedriver rolls its own, wants `--port=N` joined, and answers a
    /// separated one by printing its usage and exiting — which reaches this
    /// suite as a driver that stopped before it said anything.
    fn port_args(self) -> &'static [&'static str] {
        match self {
            Engine::Firefox => &["--port", "0"],
            Engine::Chrome => &["--port=0"],
        }
    }

    /// The address a line of the driver's greeting announces, if it is the line
    /// that announces one.
    ///
    /// **One function rather than "is it ready" and "where is it", because the
    /// two cannot be allowed to disagree.** chromedriver says `on port` twice:
    /// once in its banner, where the number is the *zero it was given*, and
    /// again at the end with the port it actually took. A readiness test that
    /// matched the banner would hand back port zero and be right about the
    /// readiness.
    fn address_of(self, line: &str) -> Option<SocketAddr> {
        match self {
            // `1730000000\tgeckodriver\tINFO\tListening on 127.0.0.1:51234`
            Engine::Firefox => {
                let at = line.find("Listening on ")? + "Listening on ".len();
                line[at..].trim().parse().ok()
            }
            // `ChromeDriver was started successfully on port 52725.`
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
    use super::Engine;

    /// **Every engine is named, parses back, and has a driver of its own.** The
    /// list is short enough that this looks like ceremony and is not: a third
    /// entry added with a copied `name` would make `--browser` reach the wrong
    /// one, silently, and the suite would report the engine it was not running.
    #[test]
    fn every_engine_round_trips_through_its_name() {
        for engine in Engine::ALL {
            assert_eq!(engine.name().parse::<Engine>().unwrap(), engine);

            // Spelled as somebody would type it, which is not always as it is
            // written.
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
    ///
    /// The trap this is here for is chromedriver's banner. Started with
    /// `--port=0` it writes `on port 0` first — the number it was *given* — and
    /// the port it actually took only in its last line. Anything that treated
    /// the banner as the announcement would be right about the driver being up
    /// and would then talk to port zero.
    #[test]
    fn each_driver_is_read_for_the_port_it_took() {
        use std::net::SocketAddr;

        let gecko = "1730000000\tgeckodriver\tINFO\tListening on 127.0.0.1:51234";

        // chromedriver's own greeting under `--port=0`, in the order it writes
        // it and with the two numbers it really does print.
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

        // **The banner is not the announcement**, which is the whole of this
        // test: it says `on port 0`, and taking it would be talking to nothing.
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
            // This machine has one, so the message cannot be produced. The
            // wording is covered by the refusal test above; what is left here is
            // that detection and the requirement agree.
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
