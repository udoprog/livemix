#![cfg_attr(all(not(feature = "cli"), windows), windows_subsystem = "windows")]

use std::env;
use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use autostart::Autostart;
use clap::{Parser, Subcommand};
use livemix::{Application, Exit};
use systray::Systray;
use tokio::net::TcpListener;

mod update;

/// How long a blocking task gets between the application having finished and
/// the process going away.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Parse a backend name, listing every one livemix knows when it is not one.
fn audio_backend(name: &str) -> Result<api::AudioBackendKind, String> {
    name.parse()
        .map_err(|error: api::UnknownAudioBackend| error.to_string())
}

#[derive(Parser)]
#[command(
    version = buildinfo::describe(env!("CARGO_PKG_VERSION")),
    args_conflicts_with_subcommands = true
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    #[clap(long, default_value = "localhost:0")]
    bind: String,
    /// Listen here whatever address is stored, and lock it in settings.
    #[clap(long, value_name = "ADDR")]
    listen: Option<String>,
    /// Keep takes here whatever folder is stored, and lock it in settings.
    #[clap(long, value_name = "DIR")]
    recordings: Option<PathBuf>,
    /// Keep waveforms here whatever folder is stored, and lock it in settings.
    #[clap(long, value_name = "DIR")]
    peaks: Option<PathBuf>,
    /// Keep waveforms here instead of the usual data directory. Recordings and
    /// logs stay where they are.
    #[clap(long, value_name = "DIR")]
    data: Option<PathBuf>,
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
    /// Run the audio backend but make and remove no links to other programs.
    #[clap(long)]
    no_links: bool,
    #[clap(long, conflicts_with = "uninstall")]
    install: bool,
    #[clap(long)]
    uninstall: bool,
    #[clap(long, value_name = "SESSION")]
    dump_session: Option<u64>,
}

#[derive(Subcommand)]
enum Command {
    /// Replace this livemix with the latest release.
    Update {
        /// Install the latest release even if it is not newer.
        #[clap(long)]
        force: bool,
    },
}

impl Args {
    /// Whether these arguments only ask the desk something and leave it exactly
    /// as they found it, which means the log must not be started for them:
    /// starting it rotates the kept runs down one, drops the oldest and
    /// truncates the file a running desk is writing to, so asking a question
    /// would destroy the record the question was asked in order to go and read.
    ///
    /// `--version` and `--help` are the same shape and are not named here only
    /// because they never reach this far: clap answers them by exiting from
    /// inside `parse()`. `--install` and `--uninstall` are deliberately not
    /// queries. They write to the desktop's menu, and a failure there is exactly
    /// what somebody comes back to the log to understand, so they keep logging.
    fn is_query(&self) -> bool {
        self.dump_session.is_some()
    }
}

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

/// The runtime is built here rather than by `#[tokio::main]` because shutting
/// one down on a deadline means owning it. Dropping a runtime waits for its
/// blocking tasks with no deadline at all, so one task that never returns is a
/// Ctrl-C that never comes back; see the `blocking` crate.
///
/// Arguments are parsed before the log is started because clap answers
/// `--version` and `--help`, and reports a bad argument, by exiting from inside
/// `parse()`. Starting the log first means asking which build this is rotates
/// the kept runs and truncates the file the desk is writing to; nothing reached
/// during parsing logs, so clap still reports its own errors in full. An
/// argument that answers a question from further in than clap can reach skips
/// starting the log for the same reason; [`Args::is_query`] names them.
fn main() -> Result<()> {
    if env::var_os("LIVEMIX_RESTART_WAIT").is_some() {
        wait_restart_parent(&mut std::io::stdin()).context("Waiting for the previous process")?;
    }

    let args = Args::parse();

    // Before the log and the single-instance claim, so updating leaves a
    // running desk's log and instance alone.
    if let Some(Command::Update { force }) = args.command {
        return update::update(force);
    }

    let logs = match args.is_query() {
        true => None,
        false => logging::init(livemix::log_directory().as_deref(), "livemix"),
    };

    report_panics();

    if args.install || args.uninstall {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("Building the async runtime")?;

        return runtime.block_on(install(args.install));
    }

    let exe = env::current_exe().context("Resolving the executable")?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("Building the async runtime")?;

    let result = runtime.block_on(run(args, logs));

    blocking::shutdown(runtime, SHUTDOWN_TIMEOUT);

    match result? {
        Exit::Quit => Ok(()),
        Exit::Restart => restart(&exe),
    }
}

fn wait_restart_parent(reader: &mut impl Read) -> std::io::Result<()> {
    let mut buffer = [0u8; 1];
    while reader.read(&mut buffer)? != 0 {}
    Ok(())
}

/// Replace this process with a fresh copy of the executable.
#[cfg(unix)]
fn restart(exe: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    tracing::info!("Restarting {}", exe.display());

    let error = Command::new(exe).args(env::args_os().skip(1)).exec();

    Err(error).with_context(|| anyhow!("Restarting {}", exe.display()))
}

/// Start a fresh copy of the executable and let this one exit.
#[cfg(not(unix))]
fn restart(exe: &Path) -> Result<()> {
    use std::process::Command;

    tracing::info!("Restarting {}", exe.display());

    Command::new(exe)
        .args(env::args_os().skip(1))
        .spawn()
        .with_context(|| anyhow!("Restarting {}", exe.display()))?;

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

    for note in report.notes {
        println!("{note}");
    }

    Ok(())
}

async fn run(args: Args, logs: Option<PathBuf>) -> Result<Exit> {
    let db = match &args.db {
        Some(db) => db.clone(),
        None => livemix::dirs::database()
            .ok_or_else(|| anyhow!("Failed to determine configuration directory"))?,
    };

    if let Some(session_id) = args.dump_session {
        dump_session(&db, session_id).await?;
        return Ok(Exit::Quit);
    }

    let claim = if args.no_single_instance {
        None
    } else {
        match instance::acquire(livemix::install::APP_ID).await {
            instance::Claim::Primary(claim) => Some(claim),
            instance::Claim::Secondary => return Ok(Exit::Quit),
        }
    };

    tracing::info!("Using database at {}", db.display());

    let db = livemix::Db::open(&db).with_context(|| anyhow!("Opening {}", db.display()))?;

    let (launched, satellite, level) = match db.server_config().await {
        Ok(config) => match config {
            Some(config) => (config.bind, config.satellite, config.level),
            None => (None, false, None),
        },
        Err(error) => {
            tracing::warn!("Could not read the stored address: {error}");
            (None, false, None)
        }
    };

    logging::set_level(level);

    if satellite {
        tracing::info!("Running as a satellite");
    }

    let launched = launched.filter(|_| args.listen.is_none());

    let bind = match (&args.listen, &launched) {
        (Some(listen), _) => listen.clone(),
        (None, Some(bind)) => bind.to_string(),
        (None, None) => args.bind.clone(),
    };

    let listener = TcpListener::bind(&bind)
        .await
        .with_context(|| anyhow!("Binding {bind}"))?;

    let url = web_url(listener.local_addr().context("Resolving bound address")?);

    if let Some(claim) = claim {
        claim.spawn(&url);
    }

    if args.open {
        browser::open(&url);
    }

    let mut app = Application::new(listener, db, livemix::storage::Disk)
        .with_launched_bind(launched)
        .with_listen_override(args.listen.is_some())
        .with_satellite(satellite);

    if args.no_realtime {
        app = app.without_realtime();
    }

    if let Some(backend) = args.audio_backend {
        app = app.with_audio_backend(backend);
    }

    if args.no_links {
        app = app.without_links();
    }

    if let Some(dir) = &args.data {
        app = app.with_data_override(dir);
    }

    if let Some(dir) = &args.recordings {
        app = app.with_tracks_override(dir);
    }

    if let Some(dir) = &args.peaks {
        app = app.with_peaks_override(dir);
    }

    if let Some(dir) = &args.serve {
        app = app.with_serve_dir(dir);
    }

    if let Some(args) = autostart_args(&args) {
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

    let mut systray = Systray::new(&url)
        .with_icons(livemix::tray_icons::icons())
        .with_volume_limit(api::fader::SLIDER_MAX);

    if let Some(logs) = &logs {
        systray = systray.with_logs(logs);
    }

    let systray = systray.spawn();

    app.with_systray(systray.clone())
        .with_shutdown(async { systray.shutdown().await.into() })
        .run()
        .await
}

/// Print what one session holds, without bringing a desk into being to answer.
///
/// A dump is a question, and [`Args::is_query`] already keeps it from touching
/// the log. One level down it still made what it was asked to read: opening the
/// database creates the configuration directory, the file and every migration,
/// so asking about a desk nobody has configured invented a whole default one
/// and then answered about it, silently, at exit 0. A database that is not
/// there is now said out loud and reported as a failure, because a question
/// about a thing that does not exist has an answer and it is not silence.
///
/// A session that is not there is the same rule one level down again, and it is
/// the reason the id is checked against the `sessions` table rather than read
/// off the settings that come back. A desk carries the session the migration
/// seeded and whichever the user has made since; ask it for session 99 and
/// there are no settings under that id, exactly as there are none for a session
/// that exists and has had nothing stored for it. Those two answered
/// identically, in silence at exit 0, so the reply to an id nobody ever used
/// was indistinguishable from the truth about a real one. A session that IS
/// there and holds nothing is unchanged and must stay so: an empty answer at
/// exit 0, which is what it honestly holds.
///
/// The session arrives as the number that was typed rather than as a
/// [`api::SessionId`] because the message has to name it back: an id displays
/// as its opaque encoding, `AAAAAAAAAAE` for session 1, which is not what
/// anybody put on the command line.
async fn dump_session(path: &Path, session_id: u64) -> Result<()> {
    let db =
        livemix::Db::open_existing(path).with_context(|| anyhow!("Opening {}", path.display()))?;

    let Some(db) = db else {
        return Err(anyhow!(
            "There is no desk at {}, so session {session_id} cannot be dumped",
            path.display()
        ));
    };

    let session = api::SessionId::new(session_id);

    let exists = db
        .session_exists(session)
        .await
        .with_context(|| anyhow!("Reading {}", path.display()))?;

    if !exists {
        return Err(anyhow!(
            "The desk at {} has no session {session_id} to dump",
            path.display()
        ));
    }

    let settings = db
        .session_settings(session)
        .await
        .with_context(|| anyhow!("Reading {}", path.display()))?;

    for (key, value) in settings {
        println!("{key} = {value}");
    }

    Ok(())
}

/// The arguments an autostart entry has to repeat so that logging in starts the
/// same mixer the user asked for.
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

    if args.no_realtime {
        out.push(String::from("--no-realtime"));
    }

    if args.no_single_instance {
        out.push(String::from("--no-single-instance"));
    }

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

#[cfg(test)]
mod restart_tests {
    use super::wait_restart_parent;
    use std::io;
    use std::sync::mpsc;
    use std::thread;

    struct Gate(mpsc::Receiver<()>);
    impl io::Read for Gate {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            match self.0.recv() {
                Ok(()) if !buffer.is_empty() => {
                    buffer[0] = 0;
                    Ok(1)
                }
                Ok(()) | Err(_) => Ok(0),
            }
        }
    }

    #[test]
    fn restart_wait_gate_blocks_until_parent_closes() {
        let (gate_tx, gate_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let join = thread::spawn(move || {
            let result = wait_restart_parent(&mut Gate(gate_rx));
            done_tx.send(result).unwrap();
        });
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_millis(20))
                .is_err()
        );
        drop(gate_tx);
        assert!(
            done_rx
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );
        join.join().unwrap();
    }
}
