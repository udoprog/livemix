//! The suite's own runner, in place of libtest.
//!
//! # Why not `#[tokio::test]`
//!
//! libtest compiles every `tests/*.rs` into a binary of its own and runs the
//! functions in each on a thread pool, one thread per test. That shape decided
//! three things this suite cannot afford to have decided for it:
//!
//! - **How many browsers are alive at once.** Every test here starts a
//!   WebDriver server, a browser and a livemix server, so libtest's "one thread
//!   per core" is "sixteen browsers" on a workstation. The suite's timeouts had
//!   already been stretched twice to cover a machine loaded by its own test
//!   run, and the failures that remained were the ones that happen to whichever
//!   test was unlucky. Here it is one number, [`Options::parallel`].
//! - **Whether the work is spread over threads at all.** Nothing in a test does
//!   any computing: it drives a browser over HTTP and waits. So the whole run
//!   is one thread and a scheduler, and what a test is *waiting* for stops being
//!   confused with what the machine is *doing*.
//! - **What "the suite" is.** Eleven binaries is eleven frontend builds behind
//!   eleven `OnceCell`s, eleven summaries, and no order anything could be
//!   declared in. One entrypoint declares what runs; see the `harness!` macro.
//!
//! # What it is
//!
//! A queue, a bounded set of futures, and a report. `FuturesUnordered` rather
//! than tasks, because a spawned task must be `Send` and nothing here needs to
//! be: the runtime is `new_current_thread`, and the only thing crossing a thread
//! boundary is a subprocess's output.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use anyhow::Result;
use clap::Parser;
use futures_util::stream::{FuturesUnordered, StreamExt};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::driver::Engine;

/// One test's own future, borrowing the browser and the server it was handed.
///
/// Boxed because a `fn` pointer cannot name an `async fn`'s opaque return type,
/// and a suite is a list of them.
pub type TestFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + 'a>>;

/// How the runner starts one test.
///
/// A function taking the environment rather than a test that builds its own:
/// **the browser is the expensive thing here and it is the harness's**, kept
/// across the tests one worker runs and reset between them. A test that started
/// its own could not be handed one that already exists.
pub type Start = for<'a> fn(&'a mut crate::TestDriver, &'a mut crate::Session) -> TestFuture<'a>;

/// What one test wants of the livemix started for it.
///
/// **Everything is off here, and a test says what it needs.** A default is the
/// state the assertions in a test are written against, so a suite whose default
/// grew a strip would be a suite where a selector that used to find one thing
/// silently finds two. Each field is named in the `harness!` list beside the
/// test that asks for it, so what is different about that test is stated where
/// the test is declared rather than inside it.
#[derive(Default, Clone, Copy)]
pub struct Setup {
    /// Start from the desk livemix ships — four channels routed into `main` —
    /// rather than from the bare default of one session and one bus. See
    /// `livemix::Db::without_default_desk`.
    pub desk: bool,
    /// Start with livemix's introduction still to read, so it is drawn over the
    /// workspace. See `livemix::Db::without_tutorial`; every other test starts
    /// with it answered, because nothing underneath it can be pressed.
    pub tutorial: bool,
    /// Start with an hour of DSP windows already measured, seeded through the
    /// cache row the *last run's* history comes back in through.
    ///
    /// **The one fixture the suite cannot produce by pressing anything.** Every
    /// window on the DSP chart is written by the audio thread, and a session
    /// here runs `without_audio` — so a test about that panel is a test about a
    /// chart with nothing on it unless the history is put there. See
    /// `Session::timings`.
    pub timings: bool,
    /// Start with a graph to look at: the shape a MIDI keyboard actually
    /// arrives in, which is a bridge node carrying several devices.
    ///
    /// **The other fixture the suite cannot produce by pressing anything.** The
    /// graph model is written only by a backend walking a registry, and a
    /// session here runs `without_audio` — so the patchbay, the rules window,
    /// the inspector and the list of MIDI devices are each a reading of an empty
    /// map unless something is put there. See `Session::graph`.
    pub graph: bool,
    /// Start with two controllers already made.
    ///
    /// **A controller owns its ports**, so seeding one is not a stored row on
    /// its own any more: the desk makes it a MIDI input, and that input is a
    /// strip like every other. So this is a flag rather than something every
    /// session gets — a default that grew two strips is a suite where a
    /// selector that used to find one thing silently finds three.
    ///
    /// Implied by [`Self::midi`] and [`Self::mapped`], which both need one:
    /// traffic is read by the controller whose port it arrived on, and a
    /// mapping names a controller. See `Session::controllers`.
    pub controllers: bool,
    /// Start with two controllers having already sent something.
    ///
    /// The third fixture nothing in the browser can produce: a MIDI message
    /// arrives on an ear a graph backend stands up, and a session here runs
    /// `without_audio`. Without it the traffic window is a reading of an empty
    /// record however wrong it is. See `Session::midi`.
    pub midi: bool,
    /// Start with a control already mapped to a knob.
    ///
    /// **The fourth fixture nothing in the browser can produce, and the one
    /// that cost the most.** A mapping is made by arming a control and then
    /// *touching* the knob, and the second half is a real message through a
    /// real transport — which a session running `without_audio` has none of. So
    /// the mapping window could only ever be tested in the state where nothing
    /// is mapped, and everything a mapping *does* was unreachable from a
    /// browser: what it listens for, the mode it reads a message in, the
    /// takeover rule, the re-attachment of an orphan.
    ///
    /// Implies [`Self::graph`], because a mapping names a device and a device
    /// that is not in the graph is an orphan rather than a mapping. See
    /// [`Session::mappings`].
    pub mapped: bool,
    /// Start a *second* livemix beside this one, so the test can join the two.
    ///
    /// **A whole server rather than a stub**, because what is being tested is
    /// two of them agreeing: a stub would be this suite's idea of what livemix
    /// answers, which is the one thing a test of a protocol must not be written
    /// against. See [`Session::peer`].
    ///
    /// Its own database, its own port and its own key, exactly as the first
    /// one's are — two installs on one machine is the shape a link is actually
    /// made in.
    pub peer: bool,
}

/// Whether the browser is drawn where somebody can watch it.
///
/// A process-wide answer because it *is* one: the flag is on the run, not on any
/// test, and threading it into a session would be threading it through every
/// test body in the suite to reach the one place that asks. Read by
/// `Session::new`.
static HEADED: OnceLock<bool> = OnceLock::new();

/// Which browser this run drives, decided once for the same reason.
///
/// Set by [`Suite::try_run`] before anything is started, so that a machine with
/// neither driver is told so once rather than per test.
static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Whether this run shows the browser.
///
/// `E2E_HEADED` is the same switch for somebody who is running the binary
/// through something that eats its arguments; the flag wins if both are given,
/// since it is the more deliberate of the two.
pub(crate) fn headed() -> bool {
    if let Some(&headed) = HEADED.get() {
        return headed;
    }

    std::env::var_os("E2E_HEADED").is_some_and(|value| value != "0" && value != "false")
}

/// Which browser this run drives.
///
/// Falls back to detection for a caller that reached here without going through
/// [`Suite::run`], which is nothing today and is one line rather than a panic.
pub(crate) fn engine() -> Engine {
    match ENGINE.get() {
        Some(&engine) => engine,
        None => Engine::detect().unwrap_or(Engine::Firefox),
    }
}

/// What `--browser` and `E2E_BROWSER` between them say, or detection where
/// neither does.
///
/// **A named engine is taken at its word, and a missing driver for it is an
/// error rather than a fallback.** Somebody who says `--browser chrome` on a
/// machine with only geckodriver has asked a question, and quietly answering it
/// with the other browser is how a suite comes to report a pass for an engine it
/// never ran.
fn choose(named: Option<Engine>) -> Result<Engine> {
    let named = match named {
        Some(engine) => Some(engine),
        None => match std::env::var("E2E_BROWSER") {
            Ok(value) => Some(value.parse::<Engine>()?),
            Err(_) => None,
        },
    };

    let Some(engine) = named else {
        return Engine::require();
    };

    if !engine.available() && !engine.browser_present() {
        anyhow::bail!(
            "--browser {engine} needs {driver}, and neither it nor a {engine} to \
             fetch one for is on this machine.",
            driver = engine.driver()
        );
    }

    Ok(engine)
}

/// The tests this run may choose from, in the order they were declared.
pub struct Suite {
    tests: Vec<Test>,
}

struct Test {
    name: String,
    start: Start,
    setup: Setup,
}

impl Default for Suite {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Suite {
    #[inline]
    pub fn new() -> Self {
        Self { tests: Vec::new() }
    }

    /// Declare one test.
    pub fn add(&mut self, name: impl Into<String>, start: Start, setup: Setup) {
        self.tests.push(Test {
            name: name.into(),
            start,
            setup,
        });
    }

    /// Read the arguments, run what they name, and report.
    ///
    /// Never returns: the exit code *is* the result, and a runner that returned
    /// an error for cargo to print would report a failing suite as a failing
    /// program with a message attached.
    pub fn run(self) -> ! {
        let code = match self.try_run() {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(error) => {
                eprintln!("error: {error:?}");
                2
            }
        };

        std::process::exit(code)
    }

    fn try_run(self) -> Result<bool> {
        let options = Options::parse();

        let chosen = self
            .tests
            .into_iter()
            .filter(|test| options.wants(&test.name))
            .collect::<Vec<_>>();

        if options.list {
            for test in &chosen {
                println!("{}: test", test.name);
            }

            return Ok(true);
        }

        // Before anything is started, so a machine with no driver at all is told
        // what to install once — rather than every test in the run failing on a
        // spawn error naming one binary.
        let engine = choose(options.browser)?;

        _ = HEADED.set(options.headed);
        _ = ENGINE.set(engine);
        // The suite's own subscriber, plus the ring the log window reads. A
        // livemix started in-process logs through whatever this process
        // installed, so without the layer the window under test would be
        // looking at a log nothing had written to — and a test that asserted
        // "there are no lines" would pass for the wrong reason.
        //
        // The filter comes with it, and in the same order livemix installs them:
        // it is the thing the level picker *moves*, so a suite that left it out
        // would be driving a control with nothing on the end of it. That is also
        // why the formatter is told `TRACE` — not to print everything, but to
        // stop clamping at `INFO` before the filter has been asked, which is
        // exactly the clamp that made the picker do nothing in the first place.
        // What the suite prints is unchanged: the filter still starts at `INFO`.
        _ = tracing_subscriber::fmt()
            .with_max_level(LevelFilter::TRACE)
            .finish()
            .with(livemix::logging::collector())
            .with(livemix::logging::filter())
            .try_init();

        // And the driver itself once, for the reason the frontend is built once:
        // a download the first test tripped over would look like that test being
        // slow, and every other test would trip over it concurrently. After the
        // subscriber, so that it can say what it is doing.
        let driver = engine.provision()?;
        tracing::info!("Driving {engine} with {}", driver.display());

        // One thread, because nothing here computes: every test is a browser
        // being driven over a socket. See this module's own documentation.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;

        runtime.block_on(async move {
            // Once, and before anything is started: every session is served the
            // same directory, and a build the first test tripped over would look
            // like that test being slow. See [`crate::dist`].
            crate::dist::build().await?;
            drive(chosen, &options).await
        })
    }
}

/// Run `tests`, at most [`Options::parallel`] of them at once, reporting each as
/// it finishes.
///
/// Reported as they *finish* rather than in the order declared: a suite that
/// held a result back to print it in order would be silent for as long as its
/// slowest test, which is exactly when somebody is watching it.
async fn drive(tests: Vec<Test>, options: &Options) -> Result<bool> {
    let started = Instant::now();
    let total = tests.len();

    println!("running {total} test{}", if total == 1 { "" } else { "s" });

    // One queue, taken from by however many workers were asked for. A worker is
    // a browser and the tests it happens to get, which is why the work is pulled
    // rather than dealt out: a run of tests is not evenly sized, and a share
    // handed out up front leaves one worker holding the slow half.
    let queue = Rc::new(RefCell::new(VecDeque::from(tests)));
    let report = Rc::new(RefCell::new(Report::default()));

    let workers = (0..usize::from(options.parallel).min(total.max(1)))
        .map(|_| worker(queue.clone(), report.clone()))
        .collect::<FuturesUnordered<_>>();

    let mut workers = workers;

    while let Some(result) = workers.next().await {
        // A worker that could not start a browser at all is the run failing, not
        // a test failing: there is nothing to attribute it to.
        result?;
    }

    let Report { passed, failures } = Rc::try_unwrap(report)
        .map_err(|_| anyhow::anyhow!("a worker outlived the run"))?
        .into_inner();

    let elapsed = started.elapsed();

    if !failures.is_empty() {
        println!("\nfailures:\n");

        for (name, error) in &failures {
            let mut report = String::new();
            _ = write!(report, "{error:?}");

            println!("---- {name} ----");

            for line in report.lines() {
                println!("    {line}");
            }

            println!();
        }

        println!("failures:");

        for (name, _) in &failures {
            println!("    {name}");
        }
    }

    let ok = failures.is_empty();

    println!(
        "\ntest result: {}. {passed} passed; {} failed; finished in {:.2}s",
        if ok { "ok" } else { "FAILED" },
        failures.len(),
        elapsed.as_secs_f64()
    );

    Ok(ok)
}

/// What the run has seen so far.
///
/// Shared rather than returned, because the workers finish in whatever order
/// they finish in and a result is worth printing the moment it exists — a suite
/// that held one back to report it in declaration order would be silent for as
/// long as its slowest test, which is exactly when somebody is watching.
#[derive(Default)]
struct Report {
    passed: usize,
    failures: Vec<(String, anyhow::Error)>,
}

impl Report {
    fn record(&mut self, name: String, result: Result<()>) {
        match result {
            Ok(()) => {
                self.passed += 1;
                println!("test {name} ... ok");
            }
            Err(error) => {
                println!("test {name} ... FAILED");
                self.failures.push((name, error));
            }
        }
    }
}

/// One browser, and the tests it takes off the queue until there are none.
///
/// **The browser outlives the tests it runs.** Each of them gets a livemix of
/// its own on a port of its own, and a port is a different origin, so the page
/// and everything it remembers are new the moment the browser is pointed at it;
/// what is *not* new is Firefox, which is the expensive half of the setup.
///
/// It is thrown away on a failure. A test that fails may have left the browser
/// somewhere this side cannot describe — a dialog up, a drag half done, a
/// session the driver has already lost — and the next test would then fail for
/// reasons that have nothing to do with it. One extra browser start per failing
/// test is a price paid only when something is already wrong.
async fn worker(queue: Rc<RefCell<VecDeque<Test>>>, report: Rc<RefCell<Report>>) -> Result<()> {
    let mut browser = None;

    loop {
        let Some(Test { name, start, setup }) = queue.borrow_mut().pop_front() else {
            break;
        };

        let mut open = match browser.take() {
            Some(browser) => browser,
            None => crate::Browser::open().await?,
        };

        let result = crate::run_one(&mut open, start, setup).await;

        if result.is_ok() {
            browser = Some(open);
        } else if let Err(error) = open.close().await {
            tracing::warn!(?error, "closing the browser after a failing test");
        }

        report.borrow_mut().record(name, result);
    }

    if let Some(browser) = browser {
        browser.close().await?;
    }

    Ok(())
}

/// How many tests run at once unless the run says otherwise.
///
/// **Not the core count**, which is what libtest used and what a browser suite
/// looks like it wants. The bottleneck here is not cores: the orchestrator is
/// one thread, and every livemix server it starts runs on that thread too — each
/// with a meter frame at 60fps and a poll every second — so sixteen sessions is
/// a thousand wakeups a second before a single test has been driven anywhere. At
/// a handful the thread keeps up and a test takes about as long as it does
/// alone; past that the whole run slows down together, which is exactly the
/// shape of failure the old suite kept stretching its timeouts to cover.
///
/// It is a default and not a limit. `--parallel` is the knob, and a machine with
/// room to spare should be told so.
const DEFAULT_PARALLEL: u16 = 2;

/// What the run was asked for.
///
/// **The flags cargo's habits leave behind are accepted and ignored** rather
/// than refused — `cargo test -- --nocapture` is what a hand types, and failing
/// on it would be the runner being pedantic about a request it already grants,
/// since nothing here captures anything. They are hidden from `--help`, which is
/// about what this runner *offers*.
#[derive(Parser)]
#[command(
    name = "e2e",
    about = "The livemix browser suite.",
    long_about = "The livemix browser suite.\n\n\
        Also read: E2E_HEADED, which --headed overrides, E2E_BROWSER, which \
        --browser overrides, E2E_DIST to serve a frontend that is already built \
        rather than building one, and the usual RUST_LOG.",
    disable_version_flag = true
)]
struct Options {
    /// Run only the tests whose name contains this. With none, everything runs.
    #[arg(value_name = "FILTER")]
    filters: Vec<String>,

    /// How many tests to run at once.
    ///
    /// Every test is a browser and a livemix, and the orchestrator is one thread
    /// that hosts every one of those servers, so this is the knob that decides
    /// whether it can keep up.
    #[arg(
        short = 'j',
        long,
        alias = "test-threads",
        default_value_t = DEFAULT_PARALLEL,
        value_parser = clap::value_parser!(u16).range(1..),
    )]
    parallel: u16,

    /// Draw the browser rather than running it headless.
    #[arg(long)]
    headed: bool,

    /// Which browser to drive. With none, whichever driver is on PATH.
    ///
    /// The suite speaks WebDriver rather than any one engine, so this is about
    /// which server it talks to and which browser that server starts. A named
    /// engine whose driver is missing is refused rather than substituted.
    #[arg(long, value_name = "BROWSER")]
    browser: Option<Engine>,

    /// Take each FILTER as a whole name rather than a substring.
    #[arg(long)]
    exact: bool,

    /// Print what would run, and run nothing.
    #[arg(long)]
    list: bool,

    #[arg(long, hide = true)]
    nocapture: bool,
    #[arg(long, hide = true)]
    show_output: bool,
    #[arg(short, long, hide = true)]
    quiet: bool,
    #[arg(long, hide = true, value_name = "FORMAT")]
    format: Option<String>,
}

impl Options {
    fn wants(&self, name: &str) -> bool {
        if self.filters.is_empty() {
            return true;
        }

        self.filters.iter().any(|filter| {
            if self.exact {
                name == filter
            } else {
                name.contains(filter)
            }
        })
    }
}

/// Declare the suite and the entrypoint that runs it.
///
/// One list, in one file, which is the whole of what says a test exists. A test
/// function that nobody declares is dead code and the compiler says so, where a
/// `#[test]` nobody remembers is simply a test that runs.
///
/// A test that needs something other than the bare server names it in
/// parentheses; each word is a field of [`Setup`], so a word that is not one is
/// a compile error naming the field that does not exist.
///
/// ```ignore
/// e2e::harness! {
///     mixer::{a_thing, another_thing},
///     buses::{and_a_third},
///     defaults::{what_livemix_ships_with(desk)},
/// }
/// ```
#[macro_export]
macro_rules! harness {
    (
        $($module:ident :: {
            $($test:ident $(($($setup:ident),* $(,)?))?),* $(,)?
        }),* $(,)?
    ) => {
        fn main() -> ! {
            let mut suite = $crate::harness::Suite::new();

            $(
                $(
                    suite.add(
                        concat!(stringify!($module), "::", stringify!($test)),
                        {
                            // A named function rather than a closure: the start
                            // is higher-ranked over the borrow it is handed, and
                            // that is a signature a closure has to be told
                            // rather than one it can be inferred into.
                            fn start<'a>(
                                driver: &'a mut $crate::TestDriver,
                                session: &'a mut $crate::Session,
                            ) -> $crate::harness::TestFuture<'a> {
                                Box::pin($module::$test(driver, session))
                            }

                            start
                        },
                        {
                            #[allow(unused_mut)]
                            let mut setup = $crate::harness::Setup::default();
                            $($(setup.$setup = true;)*)?
                            setup
                        },
                    );
                )*
            )*

            suite.run()
        }
    };
}
