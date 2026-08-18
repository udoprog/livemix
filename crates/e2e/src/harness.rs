//! The suite's own runner, in place of libtest.
//!
//! # Why not `#[tokio::test]`
//!
//! libtest compiles every `tests/*.rs` into a binary of its own and runs the
//! functions in each on a thread pool, one thread per test. That shape decided
//! three things this suite cannot afford to have decided for it:
//!
//! - **How many browsers are alive at once.** Every test here starts a
//!   geckodriver, a Firefox and a livemix server, so libtest's "one thread per
//!   core" is "sixteen browsers" on a workstation. The suite's timeouts had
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

use anyhow::{Result, bail};
use futures_util::stream::{FuturesUnordered, StreamExt};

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

/// Whether the browser is drawn where somebody can watch it.
///
/// A process-wide answer because it *is* one: the flag is on the run, not on any
/// test, and threading it into a session would be threading it through every
/// test body in the suite to reach the one place that asks. Read by
/// `Session::new`.
static HEADED: OnceLock<bool> = OnceLock::new();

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

/// The tests this run may choose from, in the order they were declared.
pub struct Suite {
    tests: Vec<Test>,
}

struct Test {
    name: String,
    start: Start,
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
    pub fn add(&mut self, name: impl Into<String>, start: Start) {
        self.tests.push(Test {
            name: name.into(),
            start,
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
        let options = Options::parse()?;

        if options.help {
            print!("{HELP}");
            return Ok(true);
        }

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

        _ = HEADED.set(options.headed);
        _ = tracing_subscriber::fmt::try_init();

        // One thread, because nothing here computes: every test is a browser
        // being driven over a socket. See this module's own documentation.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;

        runtime.block_on(drive(chosen, &options))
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

    let workers = (0..options.parallel.min(total.max(1)))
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
        let Some(Test { name, start }) = queue.borrow_mut().pop_front() else {
            break;
        };

        let mut open = match browser.take() {
            Some(browser) => browser,
            None => crate::Browser::open().await?,
        };

        let result = crate::run_one(&mut open, start).await;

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
/// four the thread keeps up and a test takes about as long as it does alone;
/// past that the whole run slows down together, which is exactly the shape of
/// failure the old suite kept stretching its timeouts to cover.
///
/// It is a default and not a limit. `--parallel` is the knob, and a machine with
/// room to spare should be told so.
const DEFAULT_PARALLEL: usize = 4;

/// What the run was asked for.
struct Options {
    /// How many tests may be in flight at once.
    parallel: usize,
    /// Draw the browser where it can be watched.
    headed: bool,
    /// Say what would run and run nothing.
    list: bool,
    help: bool,
    /// Substrings a test's name must contain, or exact names under `--exact`.
    /// Empty means every test.
    filters: Vec<String>,
    exact: bool,
}

const HELP: &str = "\
The livemix browser suite.

Usage: e2e [OPTIONS] [FILTER]...

A FILTER selects the tests whose name contains it; with none, everything runs.

Options:
  -j, --parallel <N>     How many tests to run at once (default: 4). Every test
                         is a browser and a livemix, and the orchestrator is one
                         thread that hosts every one of those servers, so this is
                         the knob that decides whether it can keep up.
      --headed           Draw the browser rather than running it headless.
      --exact            Take each FILTER as a whole name rather than a
                         substring.
      --list             Print what would run, and run nothing.
  -h, --help             Print this.

Also read: E2E_HEADED, which --headed overrides, E2E_DIST to serve a frontend
that is already built, and the usual RUST_LOG.

  --test-threads <N> is accepted as a spelling of --parallel, and --nocapture,
  --show-output and --format are accepted and ignored, so that the habits cargo
  test leaves behind do not fail the run.
";

impl Options {
    fn parse() -> Result<Self> {
        let mut options = Self {
            parallel: DEFAULT_PARALLEL.min(
                std::thread::available_parallelism()
                    .map_or(DEFAULT_PARALLEL, std::num::NonZeroUsize::get),
            ),
            headed: false,
            list: false,
            help: false,
            filters: Vec::new(),
            exact: false,
        };

        let mut args = std::env::args().skip(1);

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => options.help = true,
                "--headed" => options.headed = true,
                "--list" => options.list = true,
                "--exact" => options.exact = true,
                // Whatever cargo's own habits leave on the command line. Taken
                // and ignored rather than refused: `cargo test -- --nocapture`
                // is what a hand types, and failing on it would be the runner
                // being pedantic about a request it already grants — nothing
                // here captures anything.
                "--nocapture" | "--show-output" | "--quiet" | "-q" => {}
                "--format" => {
                    _ = args.next();
                }
                "-j" | "--parallel" | "--test-threads" => {
                    let Some(value) = args.next() else {
                        bail!("{arg} wants a number after it");
                    };

                    options.parallel = value.parse::<usize>()?.max(1);
                }
                other if other.starts_with('-') => {
                    bail!("unknown option {other}; try --help");
                }
                filter => options.filters.push(filter.to_owned()),
            }
        }

        Ok(options)
    }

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
/// ```ignore
/// e2e::harness! {
///     mixer::{a_thing, another_thing},
///     buses::{and_a_third},
/// }
/// ```
#[macro_export]
macro_rules! harness {
    (
        $($module:ident :: { $($test:ident),* $(,)? }),* $(,)?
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
                    );
                )*
            )*

            suite.run()
        }
    };
}
