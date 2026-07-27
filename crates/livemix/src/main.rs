use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use autostart::Autostart;
use clap::Parser;
use livemix::Application;
use systray::Systray;
use tokio::net::TcpListener;

#[derive(Parser)]
struct Args {
    /// Address to bind to.
    #[clap(long, default_value = "localhost:8140")]
    bind: String,
    /// Custom path to database file.
    #[clap(long)]
    db: Option<PathBuf>,
    /// Do not show a system tray icon.
    #[clap(long)]
    no_systray: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::try_init().map_err(anyhow::Error::msg)?;

    let args = Args::try_parse()?;

    let bind = &args.bind;

    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| anyhow!("Binding {bind}"))?;

    let url = web_url(listener.local_addr().context("Resolving bound address")?);

    let dirs = directories_next::ProjectDirs::from("se", "tedro", "livemix")
        .ok_or_else(|| anyhow!("Failed to determine configuration directory"))?;

    let db = match &args.db {
        Some(db) => db.clone(),
        None => dirs.config_dir().join("livemix.db"),
    };

    let mut app = Application::new(listener).with_config_path(&db);

    if let Some(args) = autostart_args(&args) {
        app = app.with_autostart(
            Autostart::new("livemix")
                .with_description("Low-latency PipeWire mixer")
                .with_args(args),
        );
    }

    if args.no_systray {
        app.run().await?;
        return Ok(());
    }

    let systray = Systray::new(&url)
        .with_icons(livemix::tray_icons::icons())
        .spawn();

    app.with_systray(systray.clone())
        .with_shutdown(systray.shutdown())
        .run()
        .await?;

    Ok(())
}

/// The arguments an autostart entry has to repeat so that logging in starts the
/// same mixer the user asked for.
///
/// The default database is deliberately left out, so an entry written today
/// still finds the right file if that default ever moves. `None` means one of
/// the arguments cannot be written into an entry at all, in which case autostart
/// is not offered: silently starting a *different* mixer is worse than not
/// offering to start one.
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

    Some(out)
}

/// Where a browser has to be pointed to reach this instance.
///
/// A wildcard bind says which port to use and nothing about which host to ask
/// for it, so it becomes localhost rather than an address no browser can dial.
fn web_url(addr: SocketAddr) -> String {
    let port = addr.port();

    match addr.ip() {
        ip if ip.is_unspecified() => format!("http://localhost:{port}"),
        IpAddr::V4(ip) => format!("http://{ip}:{port}"),
        IpAddr::V6(ip) => format!("http://[{ip}]:{port}"),
    }
}
