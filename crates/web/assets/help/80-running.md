id: running
title: Running livemix
kind: reference
version: 0.0.0

## Starting it

livemix starts from a launcher, from a keyboard shortcut, or by running
`livemix` in a terminal. Each of those opens this page in a browser.

Only one copy runs per desktop session. Starting livemix again hands the
request to the copy already running and opens its window, so the launcher,
the tray icon and the command all do the same thing. `--no-single-instance`
turns that off, which is what running two mixers against two `--db` files
needs.

## Where livemix listens

By default livemix listens on `localhost` and a port the system picks, so it
cannot collide with anything else on the machine. The port is written to the
log at startup, but nothing needs it: the tray icon, the desktop entry and
running `livemix` again all open the window without it.

The **Address** page in Settings changes it. Pick one of the machine's
interfaces or type an address in, and set a fixed port for an address that
stays put across restarts.

This is the one setting livemix cannot apply while it is already running,
since the address is what every open browser is connected through. The page
stores it and says so, and a button beside it restarts livemix onto the
stored address, warning first where that leaves the open browser and
following it there when it can. Where the new port is one nothing knows in
advance, it says so and points at the tray icon instead.

livemix has **no authentication of any kind**. On any address other than
`localhost`, anything that can reach this machine can mix, mute and
reconfigure its audio. Only bind to a network you already trust.

## Privacy

Nothing about your mix, your settings or your recordings leaves this
machine. There is no account, nothing to sign in to, and livemix does not
send anything anywhere else in order to work. Everything it does happens on
the machine it is running on.

## Where configuration lives

Ports, buses, DCAs, links, effect chains, sessions and settings all live in
one SQLite database at `<config_dir>/livemix.db`, unless `--db` says
otherwise.

Recordings are the exception, being audio rather than settings. Takes are
ordinary WAV files under `$XDG_DATA_HOME/livemix/tracks`, or wherever the
Tracks window has been pointed.

## Installing into the desktop

`livemix --install` writes a desktop entry, an icon and the file that lets
the desktop start livemix by name, all under `$XDG_DATA_HOME`
(`~/.local/share` by default), plus livemix's own GNOME Shell extension.
`livemix --uninstall` removes them, and removing nothing counts as success.

After installing, a launcher, a shortcut bound to `livemix`, or
`gapplication launch se.tedro.Livemix` all open the mixer, starting it
first if it is not already running. None of them needs to know the address,
and none needs a login first.

Autostart is separate: another desktop entry, in
`$XDG_CONFIG_HOME/autostart/`, switched on from Settings or from the
session's own startup settings. livemix reads those back rather than
caching them.

## Realtime priority

livemix asks the system for realtime priority, so that mixing keeps up even
while the machine is busy with something else. The graph clock page in
Settings says whether it got it.

Being refused is normal, and livemix mixes either way. Being granted it is a
matter of how the machine is set up, usually by the limits drop-in that
ships with PipeWire.

The switch on that same page turns realtime off and on without a restart,
and `--no-realtime` starts with it off from the beginning. Off trades away
the deadline in exchange for staying out of everything else's way.

