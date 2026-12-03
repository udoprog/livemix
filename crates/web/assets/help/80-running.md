id: running
title: Running livemix
kind: reference
version: 0.0.0

## Start and reopen

Start livemix from its desktop launcher or run `livemix --open` in a terminal
to start the server and open its browser interface. The tray icon reopens it.

Only one instance runs per desktop session. Starting it again opens the
existing instance. To run separate instances deliberately, use
`--no-single-instance` and separate `--db` files.

Closing the browser leaves the server and audio processing running.

## System tray

Add any control to the tray icon's menu from **Settings > System tray**, or
right-click the control and choose **Add to system tray**. A switch can be
turned on and off, a level is set with a slider, and a choice offers a list
of its options. Where the tray menu cannot hold a slider, a level shows its
value with **Raise** and **Lower** instead. The menu lists them in the order
shown in Settings; use the arrows there to reorder them.

## Browser address

By default, livemix listens on `localhost` at an automatically selected port.
The address is logged at startup. The launcher and tray icon find it for you.

Change **Settings > Address** to select a network interface and fixed port.
A fixed port gives browsers and peers an address that survives restarts.

Address changes apply immediately to new connections. Existing browser and
peer connections stay open. If the new address cannot be opened, the server
keeps its current address and reports the failure.

**Browser access has no authentication.** Anyone who can reach the listening
address can change levels, routes and settings. Use localhost or a trusted
network.

Open the interface using localhost or the listening interface's numeric IP
address and port. Requests from other browser origins and unrecognized host
names are refused, including browser WebSocket connections. This protects
against unrelated web pages; it does not authenticate browsers or peers on
your network.

## Storage and privacy

Mixer configuration is stored in a local SQLite database:
`<config_dir>/livemix.db`, unless overridden with `--db`.

Recordings are separate files. Set their location in **Settings > Tracks**.
On Linux, the default is `$XDG_DATA_HOME/livemix/tracks`.

Each imported WAV or MIDI take can be up to 2 GiB (2,147,483,648 bytes).
Larger files are refused; split them into smaller takes before importing.

livemix requires no account or cloud service. Remote browsers receive mixer
state, and configured peers can exchange audio, MIDI and controllers.
See [Networking](peers).

## Desktop installation

On Linux, run `livemix --install` to install the desktop entry, icon, D-Bus
activation file and GNOME Shell extension under `$XDG_DATA_HOME`
(`~/.local/share` by default). Run `livemix --uninstall` to remove them.

The launcher, a shortcut bound to `livemix`, or
`gapplication launch se.tedro.Livemix` then opens the mixer and starts it
if needed.

To start at login, enable **Settings > Startup > Start when you log in**.
This is separate from desktop installation. On Linux, its entry is stored in
`$XDG_CONFIG_HOME/autostart/` and can also be managed in desktop settings.

## Realtime scheduling

In **Settings > Audio**, enable **Realtime audio thread** to request higher
scheduling priority so other busy programs are less likely to delay audio
processing. The status shows whether the request succeeded.

livemix still works at ordinary priority, but a busy system may cause more
dropouts. On Linux, realtime priority requires system realtime limits or
Linux's realtime permission service (`rtkit`).

This switch applies without restarting. Use `--no-realtime` to start with
the request disabled.

## Troubleshooting

- **No sound:** check the source and output connections in Routing, strip
  mute and fader levels, and any active solo selection.
- **Dropouts:** open **DSP health** from the windows menu and try a larger
  buffer in Audio settings.
- **A control does nothing:** inspect Controllers, Mappings and Traffic.
- **Server errors:** open Log. Its folder button opens log files on the
  server's machine.
