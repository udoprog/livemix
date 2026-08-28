// **No console window on Windows unless one was asked for.**
//
// The commonest way livemix starts is with the desktop session or from a
// shortcut, and a console subsystem binary makes the shell open a terminal for
// it — a black window beside the tray icon for the life of the mixer, which
// nothing puts there deliberately. A GUI subsystem binary gets none, at the
// price of having nowhere to print: hence `logging`, which writes every run to a
// file whatever subsystem this is.
//
// `--features cli` puts the console back, for a build meant to be run from a
// prompt. Only Windows has the distinction at all; every other target ignores
// the attribute and keeps its stderr either way.
#![cfg_attr(all(not(feature = "cli"), windows), windows_subsystem = "windows")]

use std::env;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use autostart::Autostart;
use clap::Parser;
use livemix::{Application, Exit};
use systray::Systray;
use tokio::net::TcpListener;

/// How long a blocking task gets between the application having finished and
/// the process going away.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Parse a backend name, listing every one livemix knows when it is not one.
fn audio_backend(name: &str) -> Result<api::AudioBackendKind, String> {
    name.parse()
        .map_err(|error: api::UnknownAudioBackend| error.to_string())
}

#[derive(Parser)]
struct Args {
    #[clap(long, default_value = "localhost:0")]
    bind: String,
    #[clap(long)]
    open: bool,
    #[clap(long)]
    no_single_instance: bool,
    #[clap(long)]
    db: Option<PathBuf>,
    #[clap(long)]
    no_systray: bool,
    #[clap(long, value_name = "DIR")]
    serve: Option<PathBuf>,
    #[clap(long)]
    no_realtime: bool,
    #[clap(long, value_parser = audio_backend)]
    audio_backend: Option<api::AudioBackendKind>,
    #[clap(long, conflicts_with = "uninstall")]
    install: bool,
    #[clap(long)]
    uninstall: bool,
    #[clap(long, value_name = "SESSION")]
    dump_session: Option<u64>,
}

/// The runtime is built here rather than by `#[tokio::main]` because shutting
/// one down on a deadline means owning it. Dropping a runtime waits for its
/// blocking tasks with no deadline at all, so one task that never returns is a
/// Ctrl-C that never comes back; see the `blocking` crate.
/// Log every panic with the thread it happened on, before the default hook runs.
fn report_panics() {
    let default = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>");

        tracing::error!(thread = name, "Panic: {info}");
        default(info);
    }));
}

fn main() -> Result<()> {
    // Before the runtime, so that whatever the shutdown has to report at the
    // very end still has somewhere to go. Its answer is where the log went, and
    // it is carried all the way to the tray and the settings page: a log nobody
    // can find is not much better than no log, and a GUI build has no terminal
    // in which to have printed the path.
    let logs = livemix::logging::init();

    report_panics();

    // `parse` rather than `try_parse`: it is what prints `--help` as help
    // rather than as a failure, and there is nothing above this left to handle.
    let args = Args::parse();

    // A runtime of its own, and a small one: this writes a handful of files and
    // then makes exactly one D-Bus call, which is the call that makes them take
    // effect without a login. A current-thread runtime is nearly free, and the
    // alternative (a service file the bus does not read until tomorrow) is an
    // install that looks like it worked and did not.
    if args.install || args.uninstall {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("Building the async runtime")?;

        return runtime.block_on(install(args.install));
    }

    // Resolved now rather than when a restart asks for it. `current_exe` reads
    // `/proc/self/exe`, which names the *inode* this process started from: a
    // binary replaced underneath a mixer that has been running for a while reads
    // back as `... (deleted)` and is not a path anything can be launched from.
    // Taken here it is still the plain path, and what sits at that path by the
    // time it is used is exactly what a restart is meant to pick up.
    let exe = env::current_exe().context("Resolving the executable")?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("Building the async runtime")?;

    let result = runtime.block_on(run(args, logs));

    // After `run`, never inside it: a deadline is only reachable once
    // `block_on` has handed the thread back, which is why everything `run`
    // itself waits for has a bound of its own. Whether anything was left
    // running is reported rather than returned: an exit status saying so would
    // be read as a crash by whatever is supervising this, and a browser that
    // took too long to open is not one.
    blocking::shutdown(runtime, SHUTDOWN_TIMEOUT);

    // A blocking task left behind by the deadline above is not a reason to refuse
    // a restart. Nothing survives the process going, so a backend which stopped
    // answering is ended by the restart just as surely as it would have been by
    // exiting, and the database was flushed before `run` returned either way.
    match result? {
        Exit::Quit => Ok(()),
        Exit::Restart => restart(&exe),
    }
}

/// Replace this process with a fresh copy of the executable.
#[cfg(unix)]
fn restart(exe: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    tracing::info!("Restarting {}", exe.display());

    // The arguments this process was given, rather than `autostart_args`: that
    // one is deliberately lossy: it leaves out the default database path so an
    // entry written today still finds the right file if the default ever moves.
    // A restart is not a fresh launch, it is this same mixer again.
    let error = Command::new(exe).args(env::args_os().skip(1)).exec();

    Err(error).with_context(|| anyhow!("Restarting {}", exe.display()))
}

/// Start a fresh copy of the executable and let this one exit.
#[cfg(not(unix))]
fn restart(exe: &Path) -> Result<()> {
    use std::process::Command;

    tracing::info!("Restarting {}", exe.display());

    // The arguments this process was given, rather than `autostart_args`: see the
    // `unix` half above for why.
    Command::new(exe)
        .args(env::args_os().skip(1))
        .spawn()
        .with_context(|| anyhow!("Restarting {}", exe.display()))?;

    // The handle is dropped rather than waited on, which on Windows closes it
    // without touching the process: waiting is what would leave the old mixer
    // alive for the whole life of the new one.
    Ok(())
}

/// Put livemix into the desktop's menu, or take it out.
async fn install(install: bool) -> Result<()> {
    let (report, verb) = match install {
        true => (livemix::install::install().await?, "Installed"),
        false => (livemix::install::uninstall().await?, "Removed"),
    };

    if report.paths.is_empty() {
        println!("Nothing to remove");
        return Ok(());
    }

    for path in report.paths {
        println!("{verb} {}", path.display());
    }

    // After the paths rather than among them: a note is about what is still left
    // to do, and the files are what was done.
    for note in report.notes {
        println!("{note}");
    }

    Ok(())
}

async fn run(args: Args, logs: Option<PathBuf>) -> Result<Exit> {
    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")
        .ok_or_else(|| anyhow!("Failed to determine configuration directory"))?;

    let db = match &args.db {
        Some(db) => db.clone(),
        None => dirs.config_dir().join("livemix.db"),
    };

    // Before everything below it, including the claim: this reads and prints,
    // and looking at what a session is set to is not a launch of livemix. A
    // mixer already running is no reason to refuse it, and it must not be handed
    // over to one either.
    if let Some(session_id) = args.dump_session {
        dump_session(&db, api::SessionId::new(session_id)).await?;
        return Ok(Exit::Quit);
    }

    // The first thing a launch does, before the database is opened and before
    // anything is bound. A launch that turns out to be a second instance has
    // nothing to give back, and whatever asked for livemix is waiting on the
    // name appearing before it will ask for the UI.
    let claim = if args.no_single_instance {
        None
    } else {
        match instance::acquire(livemix::install::APP_ID).await {
            instance::Claim::Primary(claim) => Some(claim),
            // Successfully: what was asked for has happened, it just happened
            // somewhere else.
            instance::Claim::Secondary => return Ok(Exit::Quit),
        }
    };

    // What is stored overrules `--bind`, exactly as it overrules `--no-realtime`
    // and for the same reason: the flag is what livemix does before anybody has
    // said, and this is somebody having said. Read before the socket rather than
    // with the rest of the configuration, because it decides which socket there
    // is to open; see `livemix::server_config`.
    // Opened once, here, and handed to the application: the address has to be
    // read before there is a socket to bind, and the application is given one
    // already bound. This used to be a second open of the same database at every
    // startup.
    tracing::info!("Using database at {}", db.display());

    let db = livemix::Db::open(&db).with_context(|| anyhow!("Opening {}", db.display()))?;

    // Read together, because they come out of one row and are both decided
    // before there is anything to serve.
    let (launched, satellite, level) = match db.server_config().await {
        Ok(config) => match config {
            Some(config) => (config.bind, config.satellite, config.level),
            None => (None, false, None),
        },
        // A database that cannot be read here is one `Application::run` is about
        // to fail on properly, with a better message than this could give. What
        // it must not do is stop livemix from listening at all.
        Err(error) => {
            tracing::warn!("Could not read the stored address: {error}");
            (None, false, None)
        }
    };

    // As early as there is an answer to apply, which is here: the subscriber was
    // installed before `main` had a database to ask, so everything up to this
    // point was written at whatever `RUST_LOG` said. That is a handful of lines
    // and it is the right trade — the alternative is a mixer that cannot report
    // a database it failed to open, because the setting saying whether to report
    // it is in that database. Afterwards, browsers move it; see
    // `shared::Shared::set_config`.
    livemix::logging::set_level(level);

    if satellite {
        // Worth a line and worth it at `info`: it is the one setting that
        // changes what somebody opening this machine is *shown*, and the page
        // that says so is the page it changes.
        tracing::info!("Running as a satellite");
    }

    let bind = match &launched {
        Some(bind) => bind.to_string(),
        None => args.bind.clone(),
    };

    let listener = TcpListener::bind(&bind)
        .await
        .with_context(|| anyhow!("Binding {bind}"))?;

    let url = web_url(listener.local_addr().context("Resolving bound address")?);

    // Only now is there an answer to give whoever asks for livemix, which is why
    // the claim is made in two halves.
    if let Some(claim) = claim {
        claim.spawn(&url);
    }

    // After the server is listening, so that the browser opening onto it finds
    // something there. Not conditional on anything else: `--open` is a launch
    // saying it wants to see the mixer, and that is the same request an
    // activation over the bus makes.
    if args.open {
        browser::open(&url);
    }

    let mut app = Application::new(listener, db)
        .with_launched_bind(launched)
        .with_satellite(satellite);

    if args.no_realtime {
        app = app.without_realtime();
    }

    if let Some(backend) = args.audio_backend {
        app = app.with_audio_backend(backend);
    }

    if let Some(dir) = &args.serve {
        app = app.with_serve_dir(dir);
    }

    if let Some(args) = autostart_args(&args) {
        // The icon is asked for when an entry is written, not now: `--install`
        // may be run, or undone, while this is running. The two entries are
        // separate installations (one says livemix exists, the other says to
        // launch it at login), but there is only one icon, so the autostart
        // entry wears it whenever it has been provided.
        app = app.with_autostart(
            Autostart::new("livemix")
                .with_description("Low-latency PipeWire mixer")
                .with_icon(livemix::install::installed_icon)
                .with_args(args),
        );
    }

    if args.no_systray {
        return app.run().await;
    }

    let mut systray = Systray::new(&url).with_icons(livemix::tray_icons::icons());

    // Only where a file was actually opened. A run with nowhere to log is a run
    // whose menu must not offer a folder that has nothing in it.
    if let Some(logs) = &logs {
        systray = systray.with_logs(logs);
    }

    let systray = systray.spawn();

    app.with_systray(systray.clone())
        .with_shutdown(async { systray.shutdown().await.into() })
        .run()
        .await
}

/// The arguments an autostart entry has to repeat so that logging in starts the
/// same mixer the user asked for.
async fn dump_session(path: &Path, session_id: api::SessionId) -> Result<()> {
    let settings = livemix::Db::open(path)
        .with_context(|| anyhow!("Opening {}", path.display()))?
        .session_settings(session_id)
        .await
        .with_context(|| anyhow!("Reading {}", path.display()))?;

    for (key, value) in settings {
        println!("{key} = {value}");
    }

    Ok(())
}

fn autostart_args(args: &Args) -> Option<Vec<String>> {
    let mut out = vec![String::from("--bind"), args.bind.clone()];

    if let Some(db) = &args.db {
        let Some(db) = db.to_str() else {
            tracing::warn!("Database path is not valid UTF-8, autostart is unavailable");
            return None;
        };

        out.push(String::from("--db"));
        out.push(db.to_owned());
    }

    if args.no_systray {
        out.push(String::from("--no-systray"));
    }

    // Repeated, unlike the default database path: this one is a decision about how
    // the mixer runs rather than about where it lives, so a livemix that logging in
    // starts has to make the same one. Left out, a user who deliberately kept
    // livemix out of the scheduler's way would find it back in there tomorrow.
    if args.no_realtime {
        out.push(String::from("--no-realtime"));
    }

    // Repeated for the same reason, and worth knowing what it costs: a livemix
    // started this way is not the one a shortcut or the desktop entry reaches,
    // because it never claimed the name they ask for. Somebody who launched a
    // second mixer deliberately has already accepted that.
    if args.no_single_instance {
        out.push(String::from("--no-single-instance"));
    }

    // `--open` is deliberately *not* repeated. It says "show me the mixer", and
    // logging in is not somebody asking to see it.

    Some(out)
}

/// Where a browser has to be pointed to reach this instance.
fn web_url(addr: SocketAddr) -> String {
    let port = addr.port();

    match addr.ip() {
        ip if ip.is_unspecified() => format!("http://localhost:{port}"),
        IpAddr::V4(ip) => format!("http://{ip}:{port}"),
        IpAddr::V6(ip) => format!("http://[{ip}]:{port}"),
    }
}
