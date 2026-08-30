id: running
title: Running livemix
kind: reference
version: 0.0.0

## Starting it

livemix starts from a launcher, from a keyboard shortcut, or by running
`livemix` in a terminal. Each opens this page in a browser.

Only one copy runs per desktop session. Starting livemix again hands the request
to the copy already running and opens its window, so the launcher, the tray icon
and the command all do the same thing. `--no-single-instance` turns that off,
which is what running two mixers against two `--db` files needs.

## Where livemix listens

By default livemix listens on `localhost` and a port the system picks, so it
cannot collide with anything else on the machine. The port is written to the log
at startup, but nothing needs it: the tray icon, the desktop entry and running
`livemix` again all open the window.

The **Address** page in Settings changes it. Pick one of the machine's
interfaces or type an address in, and set a fixed port for an address that stays
put.

This is the one setting livemix cannot apply while running, since the address is
what every open browser is connected through. The page stores it and says so,
and a button beside it restarts livemix onto the stored address, warning first
where that leaves the open browser and following it there when it can. Where the
new port is one nothing knows in advance, it says so and points at the tray
icon.

livemix has **no authentication of any kind**. On any address other than
`localhost`, anything that can reach this machine can mix, mute and reconfigure
its audio. Only bind to a trusted network.

## Where configuration lives

Ports, buses, DCAs, links, effect chains, sessions and settings all live in one
SQLite database at `<config_dir>/livemix.db`, unless `--db` says otherwise.

Recordings are the exception, being audio rather than settings. Takes are
ordinary WAV files under `$XDG_DATA_HOME/livemix/tracks`, or wherever the tracks
window has been pointed.

## Installing into the desktop

`livemix --install` writes a desktop entry, an icon and a D-Bus service file
under `$XDG_DATA_HOME` (`~/.local/share` by default), plus livemix's own GNOME
Shell extension. `livemix --uninstall` removes them, and removing nothing counts
as success.

The service file makes livemix **D-Bus activatable**. The entry is named
`se.tedro.Livemix.desktop`, because the specification says an activatable
application's bus name is its desktop file name. Installing also asks the
session bus to re-read its services, so livemix is startable by name straight
away rather than after the next login.

A launcher, a shortcut bound to `livemix`, or `gapplication launch
se.tedro.Livemix` then all open the mixer, starting it first if it is not
running. Nothing needs to know the address.

Autostart is separate: another desktop entry, in `$XDG_CONFIG_HOME/autostart/`,
switched on from Settings or from the session's own startup settings. livemix
reads those back rather than caching them.

## The audio thread

The mixer runs on its own thread, and asks the system to let that thread
interrupt other work so it can meet its deadline while the machine is busy. It
uses `SCHED_FIFO` where the kernel allows and `rtkit` where it does not.

Being refused is normal. An unprivileged process only gets realtime scheduling
on a machine set up for it, usually by the PAM limits drop-in that ships with
PipeWire. livemix logs what it got, reports it on the graph clock page in
Settings, and mixes either way.

`--no-realtime` starts at ordinary priority instead, trading the deadline for
staying out of everything else's way. The switch on the same settings page
overrules it either way, without a restart.
