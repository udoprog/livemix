id: running
title: Running livemix
kind: reference
version: 0.0.0

## Starting it

Start livemix from a launcher, a keyboard shortcut, or by running `livemix` in a
terminal. Whichever you use, what opens is this page in a browser.

Only one copy runs per desktop session. Starting livemix while it is already
running hands the request to the copy that is there and opens its window, which
is why the launcher, the tray icon and the command all do the same thing. Pass
`--no-single-instance` to give that up, which is what you need to run two mixers
against two `--db` files.

## Where livemix listens

By default livemix listens on `localhost` and a port the system picks, so it
cannot collide with anything else on the machine. The port goes to the log at
startup, but you should not need it: the tray icon, the desktop entry and
running `livemix` again all open the window.

Change it on the **Address** page in Settings. Pick one of this machine's
interfaces or type an address in, and set a fixed port if you want an address
that stays put.

This is the one setting livemix cannot apply to itself while running, because
the address is what every open browser is connected through. So the page stores
your choice and says so, and a button beside it restarts livemix onto the stored
address. It warns you where that will leave you, and follows you there when it
can. When it cannot, because the new port is one nothing knows in advance, it
says so and points you at the tray icon.

livemix has **no authentication of any kind**. On any address other than
`localhost`, anything that can reach this machine can mix, mute and reconfigure
its audio. Only bind to a network you trust.

## Where configuration lives

Everything livemix remembers, meaning ports, buses, DCAs, links, effect chains,
sessions and settings, is in one SQLite database at `<config_dir>/livemix.db`
unless `--db` says otherwise.

Recordings are the exception, because they are audio rather than settings. Takes
are ordinary WAV files under `$XDG_DATA_HOME/livemix/tracks`, or wherever you
pointed the tracks window.

## Installing into the desktop

`livemix --install` writes a desktop entry, an icon and a D-Bus service file
under `$XDG_DATA_HOME` (`~/.local/share` by default), plus livemix's own GNOME
Shell extension. `livemix --uninstall` removes them. Removing nothing counts as
success, since the flag describes an end state rather than an action.

The service file makes livemix **D-Bus activatable**. The entry is named
`se.tedro.Livemix.desktop` because the specification says an activatable
application's bus name is its desktop file name. Installing also asks the
session bus to re-read its services, so livemix is startable by name straight
away rather than after your next login: the bus does not watch a directory that
did not exist when it started, and on a first install that is exactly what this
is.

So a launcher, a shortcut bound to `livemix`, or `gapplication launch
se.tedro.Livemix` all open the mixer, starting it if it is not running and
handing the request over if it is. That is the answer to a port nobody knows:
nothing needs the address to get there.

This is not autostart. Starting with the session is a separate desktop entry in
`$XDG_CONFIG_HOME/autostart/`, switched on from Settings or from your session's
own startup settings. livemix reads those back rather than caching them, since
they are equally the truth.

## The audio thread

The mixer runs on its own thread, and asks the system to let that thread
interrupt other work so it can meet its deadline while the machine is busy. It
uses `SCHED_FIFO` where the kernel allows and `rtkit` where it does not.

Being refused is normal, not an error. An unprivileged process only gets
realtime scheduling on a machine set up for it, usually by the PAM limits
drop-in that ships with PipeWire. livemix logs what it got, reports it on the
graph clock page in Settings, and mixes either way.

`--no-realtime` starts at ordinary priority instead, trading the deadline for
staying out of everything else's way. That is only the default: the switch on
the same settings page overrules it either way, and takes effect without a
restart.
