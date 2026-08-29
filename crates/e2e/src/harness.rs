//! The suite's own runner, in place of libtest.
//!
//! libtest compiles every `tests/*.rs` into its own binary and runs one thread
//! per test, which decides three things this suite cannot afford to have decided
//! for it: how many browsers are alive at once (every test starts a WebDriver
//! server, a browser and a livemix server, so "one thread per core" is sixteen
//! browsers — here it is [`Options::parallel`]); whether the work is spread over
//! threads at all, when nothing here computes and every test is waiting on HTTP;
//! and what "the suite" is, eleven binaries being eleven frontend builds behind
//! eleven `OnceCell`s with no declarable order.
//!
//! What it is: a queue, a bounded set of futures, and a report.
//! `FuturesUnordered` rather than tasks, since a spawned task must be `Send` and
//! the runtime is `new_current_thread`.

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
pub type TestFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + 'a>>;

/// How the runner starts one test.
pub type Start = for<'a> fn(&'a mut crate::TestDriver, &'a mut crate::Session) -> TestFuture<'a>;

/// What one test wants of the livemix started for it.
#[derive(Default, Clone, Copy)]
pub struct Setup {
    pub desk: bool,
    pub tutorial: bool,
    pub timings: bool,
    pub graph: bool,
    pub controllers: bool,
    pub midi: bool,
    pub mcu: bool,
    pub mapped: bool,
    pub peer: bool,
}

/// Whether the browser is drawn where somebody can watch it.
static HEADED: OnceLock<bool> = OnceLock::new();

/// Which browser this run drives, decided once for the same reason.
static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Whether this run shows the browser.
pub(crate) fn headed() -> bool {
    if let Some(&headed) = HEADED.get() {
        return headed;
    }

    std::env::var_os("E2E_HEADED").is_some_and(|value| value != "0" && value != "false")
}

/// Which browser this run drives.
pub(crate) fn engine() -> Engine {
    match ENGINE.get() {
        Some(&engine) => engine,
        None => Engine::detect().unwrap_or(Engine::Firefox),
    }
}

/// What `--browser` and `E2E_BROWSER` between them say, or detection where
/// neither does.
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
        // The suite's own subscriber, plus the ring the log window reads: a livemix
        // started in-process logs through whatever this process installed, so
        // without the layer the window under test reads a log nothing wrote to. The
        // filter comes with it, in the order livemix installs them, since it is
        // what the level picker moves. The formatter is told `TRACE` so it does not
        // clamp at `INFO` before the filter is asked; the filter still starts at
        // `INFO`.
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
const DEFAULT_PARALLEL: u16 = 2;

/// What the run was asked for.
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
    #[arg(value_name = "FILTER")]
    filters: Vec<String>,

    /// How many tests to run at once.
    #[arg(
        short = 'j',
        long,
        alias = "test-threads",
        default_value_t = DEFAULT_PARALLEL,
        value_parser = clap::value_parser!(u16).range(1..),
    )]
    parallel: u16,

    #[arg(long)]
    headed: bool,

    #[arg(long, value_name = "BROWSER")]
    browser: Option<Engine>,

    #[arg(long)]
    exact: bool,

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
/// One list, in one file, which is the whole of what says a test exists: an
/// undeclared test function is dead code and the compiler says so. A test needing
/// something other than the bare server names it in parentheses, each word being
/// a field of [`Setup`].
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
