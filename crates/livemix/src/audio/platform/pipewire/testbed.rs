//! **A private PipeWire for tests**: its own daemon, and on request its own
//! WirePlumber and pipewire-pulse, each on a runtime directory, configuration
//! and state of its own, so nothing a test does reaches the session's daemon,
//! its devices or what WirePlumber remembers. Its devices are null sinks.
//!
//! livemix and the `pw-*` tools find a daemon through `PIPEWIRE_RUNTIME_DIR`
//! in their environment, so a [`Testbed`] sets the process's own while it
//! stands and puts it back when dropped. That makes one testbed at a time the
//! rule: [`Testbed::start`] waits for the one before it to go.
//!
//! The tests that use it are ignored by default, since they need PipeWire,
//! WirePlumber, pipewire-pulse, dbus-daemon and the `pw-*` and `pactl` tools
//! installed:
//!
//! ```text
//! cargo test -p livemix -- --ignored --test-threads=1 audio::platform::pipewire::
//! ```

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

/// One testbed at a time: they share the process's environment.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// How long a daemon gets to come up before the testbed gives up on it.
const READY_WITHIN: Duration = Duration::from_secs(10);

/// The environment a testbed takes over, put back when it is dropped.
const TAKEN: [&str; 7] = [
    "PIPEWIRE_RUNTIME_DIR",
    "PIPEWIRE_REMOTE",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
    "PULSE_SERVER",
    "PULSE_RUNTIME_PATH",
];

/// What to stand up beside the daemon.
#[derive(Debug, Default, Clone)]
pub(super) struct Options {
    /// WirePlumber with its policy profile: linking, defaults and stream
    /// restore, and no hardware.
    pub(super) session_manager: bool,
    /// pipewire-pulse, for apps that speak PulseAudio.
    pub(super) pulse: bool,
    /// Null sinks to stand in for output devices, by `node.name`.
    pub(super) sinks: Vec<&'static str>,
}

/// A private PipeWire, torn down with everything it started when dropped.
pub(super) struct Testbed {
    dir: PathBuf,
    children: Vec<(&'static str, Child)>,
    saved: Vec<(&'static str, Option<OsString>)>,
    _turn: MutexGuard<'static, ()>,
}

impl Testbed {
    /// Start a daemon, and what `options` asks for beside it, and wait until
    /// each answers.
    pub(super) fn start(options: Options) -> Result<Self> {
        let turn = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        // Short and outside the scratch space: a socket path must fit in 108
        // bytes, and the daemon's is this directory's plus `pipewire-0`.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| since.subsec_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("lm-pw-{}-{nanos}", std::process::id()));

        for sub in [
            "config/pipewire/pipewire.conf.d",
            "config/pipewire/pipewire-pulse.conf.d",
            "state",
            "pulse",
        ] {
            fs::create_dir_all(dir.join(sub))?;
        }

        let mut bed = Self {
            dir,
            children: Vec::new(),
            saved: TAKEN
                .iter()
                .map(|&key| (key, std::env::var_os(key)))
                .collect(),
            _turn: turn,
        };

        bed.configure(&options)?;
        bed.take_environment();

        if options.session_manager {
            bed.spawn_dbus()?;
        }

        let socket = bed.dir.join("pipewire-0");
        bed.spawn("pipewire", Command::new("pipewire"))?;
        bed.wait("pipewire", || {
            socket.exists() && tool_succeeds("pw-cli", &["info", "0"])
        })?;

        if options.session_manager {
            let mut wireplumber = Command::new("wireplumber");
            wireplumber.args(["-p", "policy"]);
            bed.spawn("wireplumber", wireplumber)?;
            bed.wait("wireplumber", || {
                tool_succeeds("pw-metadata", &["-n", "default"])
                    && tool_output("pw-cli", &["ls", "Client"]).contains("WirePlumber")
            })?;
        }

        if options.pulse {
            bed.spawn("pipewire-pulse", Command::new("pipewire-pulse"))?;
            bed.wait("pipewire-pulse", || tool_succeeds("pactl", &["info"]))?;
        }

        bed.wait("the null sinks", || {
            let nodes = tool_output("pw-cli", &["ls", "Node"]);
            options
                .sinks
                .iter()
                .all(|sink| nodes.contains(&format!("node.name = \"{sink}\"")))
        })?;

        Ok(bed)
    }

    /// Where pipewire-pulse listens, as a `PULSE_SERVER` value.
    pub(super) fn pulse_server(&self) -> String {
        format!("unix:{}", self.dir.join("pulse/native").display())
    }

    /// What one of the testbed's own processes printed, for a failure message.
    pub(super) fn log(&self, name: &str) -> String {
        fs::read_to_string(self.dir.join(format!("{name}.log"))).unwrap_or_default()
    }

    /// The daemon's own configuration on top of the stock one, read from the
    /// private `XDG_CONFIG_HOME`: nothing that reaches for the desktop
    /// (realtime, the portal, the bell, JACK, D-Bus), and the null sinks.
    fn configure(&self, options: &Options) -> Result<()> {
        let sinks = options
            .sinks
            .iter()
            .map(|name| {
                format!(
                    "  {{ factory = adapter args = {{ factory.name = support.null-audio-sink \
                     node.name = \"{name}\" node.description = \"{name}\" \
                     media.class = Audio/Sink audio.position = [ FL FR ] \
                     monitor.channel-volumes = true }} }}\n"
                )
            })
            .collect::<String>();

        fs::write(
            self.dir
                .join("config/pipewire/pipewire.conf.d/10-testbed.conf"),
            format!(
                "context.properties = {{\n  module.rt = false\n  module.portal = false\n  \
                 module.x11.bell = false\n  module.jackdbus-detect = false\n  \
                 support.dbus = false\n}}\ncontext.objects = [\n{sinks}]\n"
            ),
        )?;

        fs::write(
            self.dir
                .join("config/pipewire/pipewire-pulse.conf.d/10-testbed.conf"),
            format!(
                "context.properties = {{\n  module.rt = false\n  module.portal = false\n  \
                 support.dbus = false\n}}\npulse.properties = {{\n  server.address = [ \"{}\" ]\n}}\n",
                self.pulse_server()
            ),
        )?;

        Ok(())
    }

    /// Point this process, and so every child and tool it starts, at the
    /// testbed. Put back by [`Drop`].
    fn take_environment(&self) {
        let set = [
            ("PIPEWIRE_RUNTIME_DIR", self.dir.clone().into_os_string()),
            ("XDG_CONFIG_HOME", self.dir.join("config").into_os_string()),
            ("XDG_STATE_HOME", self.dir.join("state").into_os_string()),
            ("PULSE_SERVER", OsString::from(self.pulse_server())),
            (
                "PULSE_RUNTIME_PATH",
                self.dir.join("pulse").into_os_string(),
            ),
        ];

        // SAFETY: only while holding `ONE_AT_A_TIME`, so no other testbed
        // reads or writes these at the same time, and nothing else in the test
        // binary reads them.
        unsafe {
            std::env::remove_var("PIPEWIRE_REMOTE");
            std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");

            for (key, value) in set {
                std::env::set_var(key, value);
            }
        }
    }

    /// A message bus of the testbed's own for WirePlumber, which talks D-Bus
    /// and must not reach the session's.
    fn spawn_dbus(&mut self) -> Result<()> {
        let bus = self.dir.join("bus");
        let mut dbus = Command::new("dbus-daemon");
        dbus.args(["--session", "--nofork", "--nopidfile"])
            .arg(format!("--address=unix:path={}", bus.display()));
        self.spawn("dbus", dbus)?;
        self.wait("dbus", || bus.exists())?;

        // SAFETY: as in `take_environment`.
        unsafe {
            std::env::set_var(
                "DBUS_SESSION_BUS_ADDRESS",
                format!("unix:path={}", bus.display()),
            );
        }

        Ok(())
    }

    fn spawn(&mut self, name: &'static str, mut command: Command) -> Result<()> {
        let log = fs::File::create(self.dir.join(format!("{name}.log")))?;
        let child = command
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("starting {name}; is it installed?"))?;
        self.children.push((name, child));
        Ok(())
    }

    fn wait(&mut self, name: &str, mut ready: impl FnMut() -> bool) -> Result<()> {
        let until = Instant::now() + READY_WITHIN;

        loop {
            if ready() {
                return Ok(());
            }

            let mut exited = None;

            for (child, process) in &mut self.children {
                if let Some(status) = process.try_wait()? {
                    exited = Some((*child, status));
                    break;
                }
            }

            if let Some((child, status)) = exited {
                bail!("{child} exited with {status}:\n{}", self.log(child));
            }

            if Instant::now() > until {
                bail!("{name} was not ready within {READY_WITHIN:?}");
            }

            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Testbed {
    fn drop(&mut self) {
        for (_, child) in self.children.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }

        // SAFETY: as in `take_environment`; the turn is still held.
        unsafe {
            for (key, value) in &self.saved {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        }

        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn tool_succeeds(tool: &str, args: &[&str]) -> bool {
    Command::new(tool)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn tool_output(tool: &str, args: &[&str]) -> String {
    Command::new(tool)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

/// The directory a testbed lives in, for a test that wants a file beside it.
impl AsRef<Path> for Testbed {
    fn as_ref(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A testbed is private and leaves nothing behind**: it answers on its
    /// own socket with its null sink, with WirePlumber and pipewire-pulse up,
    /// and once dropped its processes are gone, its directory removed and the
    /// environment as it was.
    #[test]
    #[ignore = "starts a private PipeWire: needs pipewire, wireplumber, pipewire-pulse, dbus-daemon, pw-cli, pw-metadata and pactl"]
    fn a_testbed_stands_up_and_goes_away() -> Result<()> {
        let before = std::env::var_os("PIPEWIRE_RUNTIME_DIR");

        let dir = {
            let bed = Testbed::start(Options {
                session_manager: true,
                pulse: true,
                sinks: vec!["testbed speakers"],
            })?;

            let dir = bed.as_ref().to_owned();
            assert_eq!(
                std::env::var_os("PIPEWIRE_RUNTIME_DIR"),
                Some(dir.clone().into_os_string())
            );
            assert!(tool_output("pw-cli", &["ls", "Node"]).contains("testbed speakers"));
            assert!(tool_output("pactl", &["list", "short", "sinks"]).contains("testbed speakers"));
            dir
        };

        assert!(!dir.exists(), "the testbed's directory was left behind");
        assert_eq!(std::env::var_os("PIPEWIRE_RUNTIME_DIR"), before);
        Ok(())
    }
}
