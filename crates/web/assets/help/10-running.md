id: running
title: Running livemix
kind: reference
version: 0.0.0

## Starting it

livemix is one program. Start it from a launcher, from a keyboard shortcut, or
by running `livemix` in a terminal; whichever way, what opens is this surface in
a browser.

Only one runs per desktop session. Starting livemix while it is already running
does not start a second one — it hands the request to the copy that is already
there and opens its UI, which is why the launcher, the tray icon and running the
command again all do the same thing. `--no-single-instance` gives that up, which
is what running two mixers against two `--db` files needs.

## Where livemix listens

Nothing stored means `localhost` and a port the system picks, which is what keeps
livemix from colliding with whatever else on the machine wanted a well-known
number. The number is written to the log at startup, and it is deliberately not
something anybody has to know: the tray icon opens the UI, so does the desktop
entry, and so does running `livemix` again.

The Address page of the settings window is where that is changed: an interface
out of the ones this machine actually has, or one typed in, and a fixed port
where an address that stays put is wanted.

It is the one setting livemix cannot apply to itself while it is running, since
the address is what every open browser is connected through. So the page stores
it and says so, and a button beside it restarts livemix onto the stored address,
warning first where it will leave you, and following it there when it can. Where
it cannot, because the port is one nothing knows in advance, it says that too and
points at the tray.

livemix has **no authentication of any kind**. On an address other than
`localhost`, anything that can reach this machine can mix, mute and reconfigure
its audio, so only bind one on a network you trust.

## Where configuration lives

Everything livemix remembers (ports, buses, DCAs, links, plugin chains,
sessions and the application-level settings) is in one SQLite database, at
`<config_dir>/livemix.db` unless `--db` says otherwise. Nothing is stored
outside it except the desktop-integration files described below, which are not
livemix's own state so much as the desktop's.

Recordings are the exception, because they are not settings: takes are ordinary
WAV files under `$XDG_DATA_HOME/livemix/tracks`, or wherever the tracks window
has been pointed.

## Installing into the desktop

`livemix --install` writes a desktop entry, an icon and a D-Bus service file
under `$XDG_DATA_HOME` (by default `~/.local/share`), plus livemix's own GNOME
Shell extension. `livemix --uninstall` removes them; removing nothing is a
success, since the flag is a statement about the end state rather than an action.

The service file is what makes livemix **D-Bus activatable**, and the entry is
named `se.tedro.Livemix.desktop` because the specification says an activatable
application's bus name is its desktop file name. Installing also asks the session
bus to re-read its services, so livemix is startable by name straight away rather
than after the next login: the bus does not watch a service directory that did
not exist when it started, and on a first install that directory is one livemix
has just created. Together they mean a launcher, a
keyboard shortcut bound to `livemix`, or `gapplication launch se.tedro.Livemix`
all open the mixer's UI whether or not it is already running: starting it if it
is not, and handing the request to the copy that is if it is. That is the answer
to a port nobody knows: nothing needs the address in order to get there.

This is not autostart. Starting with the session is a *separate* desktop entry,
written to `$XDG_CONFIG_HOME/autostart/`, and it is switched on from the
settings window, or from the session's own startup settings, which livemix
reads back rather than caching, because they are equally the truth.

## The audio thread

The mixer runs on a thread of its own, and it asks the system to let that thread
interrupt other work so a cycle meets its deadline while the machine is busy:
`SCHED_FIFO` where the kernel allows it, and through `rtkit` where it does not.

Being refused is an ordinary outcome, not an error: an unprivileged process only
gets realtime scheduling where the machine has been set up for it, usually by the
PAM limits drop-in that ships with PipeWire. Livemix logs what it got, reports it
on the graph clock page of the settings window, and mixes either way.

`--no-realtime` starts it at ordinary priority instead, which trades the deadline
for staying out of everything else's way. That is only the default: the switch on
the same settings page overrules it in either direction, and takes effect without
a restart.
