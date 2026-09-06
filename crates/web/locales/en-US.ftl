# English (en-US): the source language and the fallback for any key a
# translation is missing. Keys are grouped by the component that uses them.

## Toolbar (main.rs)

toolbar-connected = Connected
toolbar-disconnected = Disconnected
toolbar-format = This browser asked the server for the { $format } format, which it is speaking instead of the usual one. Set in the address (?format=json) and gone the moment it is taken back out.
# Shown in place of the workspace until the server has stated both the machine
# and the session this browser is looking through.
loading = Loading...
toolbar-dsp-open = DSP cycle times and health. Click for details.
toolbar-dsp-tight = The slowest recent cycle used { $percent }% of the { $budget } a cycle has. There is almost no headroom left, so the next scheduling hiccup will drop audio. Click for details.
toolbar-dsp-over = The slowest recent cycle used { $percent }% of the { $budget } a cycle has: the DSP cannot finish inside the graph's cycle, and audio that is not finished in time does not arrive. Raise the buffer size, or take load off. Click for details.
toolbar-dsp-glitches = { $count } cycles dropped in the last minute. Click for details.
toolbar-mixers = Every mixer there is, open or not: show one, recolour it, unmake it, or make another
toolbar-add-mix = Make a mixer showing everything, to narrow into a tab of its own
toolbar-settings = Settings: everything about livemix that is set rather than mixed
toolbar-routing = Routing: how the ports and buses are wired to each other through buses
toolbar-rules = Rules: what each channel of each port asks the machine for, which is what puts a device on the matrix

# The one menu the windows above are opened from. The names here are what is
# opened; the hints beside them (the `toolbar-*` lines) are what it is for.
windows-open = Open a window
windows-prompt = Windows
windows-hint = Everything livemix shows is a window. A strip opens its own effects and its own routes, and the analyzer follows what is being analyzed; these are the ones with nowhere else to be asked for.
# The five headings. Each one says what its rows have in common, which is the
# job a heading does: the run of them used to be a heading over the desk, a
# heading over a single row, and a heading over everything else there was.
windows-desk = The desk
windows-routing = Routing
windows-control = Controllers
windows-underneath = Underneath
windows-about = livemix
# **Neither of these opens a window.** A mixer and a surface are things somebody
# made and that outlive the windows they are drawn in, so each row leads into the
# run of them — show one, recolour it, unmake it, or make another — where every
# other row here is one window and puts it up. Named for the thing rather than
# for the act: a row saying "New mixer" is a row with no way back to the mixer
# built yesterday.
windows-mix = Mixer
windows-surface = Surface
# Out of one of those runs, back to the windows. Worded as the direction rather
# than as what is behind it, because what is behind it is where the reader just
# was.
windows-back = Back
toolbar-windows-back = Back to the windows
toolbar-mixers-back = Back to the mixers
toolbar-surfaces-back = Back to the surfaces

# Handing a mixer or a surface to another session. What is copied is the
# arrangement and nothing else: a mixer says which strips it shows, a surface
# says which controls are on it, and the strips and the controls are the one
# desk everybody is already sharing.
send-hint = Which session it goes to. A copy leaves this one where it is; a move takes it off this session.
send-help = A mixer and a surface belong to the session they were made in, so this is how one gets to another session. Only the arrangement travels: the strips it shows and the controls on it are the same desk, whichever session is looking at it.
send-copy = Copy it into { $session }, and keep it here
send-copied = Copied into { $session }
send-move = Move it into { $session }, so it is no longer here
send-none = The only session there is. Make another from the toolbar's picker.
# The one row in this menu that is not a window: the introduction is drawn over
# the workspace, so there is nothing to toggle and nothing to mark as open.
windows-help = Help
toolbar-help = livemix's introduction and the manual behind it
toolbar-clock = Buffer size: click to pick one, which is applied to the graph straight away
toolbar-clock-at = Buffer size, currently { $frames }; click to pick another, which is applied to the graph straight away

## Sessions (session_selector.rs, session_config.rs)

session-prompt = Session
session-select-hint = Which saved session this browser is looking through. Everyone shares one mixer; a session only remembers how it is being looked at.
session-unnamed = Unnamed
session-name-reset = Give the name up, so this session is listed as unnamed again
session-people = { $count ->
        [one] { $count } person here
       *[other] { $count } people here
    }
session-people-label = In this session
session-people-hint = How many browsers are looking through this session right now. Counted from the connections themselves, so it is what is open, not what has ever been open.
session-add = New session
session-add-hint = Make a session and join it. It starts on an empty mixer.
session-configure-hint = Settings for { $name }
session-empty = Press the button beside a session in the picker to name it here.
session-hint = A session remembers which windows are open and which strips are on show.
session-hint-detail = Nothing here changes the mix: everyone is working on the same one.
session-colour-hint = How this session is picked out in the session menu. Cleared, it is drawn without a swatch.
session-colour-title = The colour this session is picked out in
session-text-colour-hint = What colour this session's name is written in. Cleared, it keeps the colour it would otherwise have had.
session-text-colour-title = The colour this session's name is written in
session-remove-heading = Session
session-remove-prompt = Remove?
session-remove-hint = Remove this session (requires confirmation)
session-remove-cascade = Removing a session takes its layout and what it was showing with it. Anyone in it is moved to the default session, which cannot be removed.

## DSP health (dsp.rs)

dsp-unknown = Not known yet
dsp-percent = { $percent }%
dsp-headroom = Headroom
dsp-headroom-hint = What is left of a graph cycle once the DSP has run, taken from the slowest cycle recently measured. The graph waits for nobody: work that has not finished when the next cycle begins is audio that never arrives.
dsp-headroom-over = The slowest recent cycle used { $percent }% of the { $budget } it had, so it did not finish in time.
dsp-headroom-over-detail = Raise the buffer size to give each cycle more time, or take load off by removing plugins or turning off analyzers.
dsp-headroom-unknown = Waiting for the graph to report its size and rate, and for a cycle to be timed.
dsp-headroom-unknown-detail = Until the buffer size, the sample rate and one timed cycle are all known, a cycle time is not a share of anything.
dsp-budget = Cycle budget
dsp-budget-value = { $time }: { $frames } frames at { $rate } Hz
dsp-min = Fastest cycle
dsp-avg = Average cycle
dsp-max = Slowest cycle
dsp-deviation = Cycle spread
dsp-chart = Cycle times over time, newest at the right. Each column spans its fastest cycle to its slowest, the box is one standard deviation either side of the average, and the line across it is the average. The dashed rule is the deadline. Standing behind a column, a red bar counts everything that went wrong under it, the mix and every device together, against the worst column on the chart. Zooming merges columns exactly, so a single slow cycle stays visible as the top of the column that holds it, and what went wrong under it is still counted.
dsp-chart-hint = Drag across the chart to zoom into a stretch of it.
dsp-chart-hint-detail = Everything below reads whichever column the pointer is on, or the whole chart when it is on none. Double-click to go back to the last minute.
dsp-zoom = Zoom
dsp-zoom-1m = 1m
dsp-zoom-5m = 5m
dsp-zoom-15m = 15m
dsp-zoom-30m = 30m
dsp-zoom-60m = 1h
dsp-zoom-live = Live
dsp-zoom-live-hint = Follow the newest window again, instead of staying on the stretch that was zoomed into
# The condensed chart under the cycle plot, on the very same columns: how much
# trouble each stretch held, and which part of the machine it belonged to.
dsp-health-summary = { $total ->
    [0] Nothing went wrong over this stretch
   *[other] { $total } counted over this stretch
}
dsp-family-mix = Mix
dsp-family-clock = Clocks
dsp-family-disk = Disk
dsp-family-transient = Starting up
# The four cycle figures, folded away until they are asked for. The chart above
# has already drawn the shape of them.
dsp-cycles-section = Cycle times
dsp-cycles-section-hint = What the cycles under this stretch actually came to. The chart above draws them; these are the figures behind it, and the share of a cycle each one is.
dsp-cycles-summary = { $min } to { $max } over { $count } cycles
dsp-device-summary = { $running }, { $slack } spare, { $faults ->
    [0] no faults
   *[other] { $faults } faults
}
dsp-device-configure = Change what this device is running at
dsp-region = Showing
dsp-region-hint = What everything below is a reading of. With the pointer off the chart it is the whole of what the chart is showing; with the pointer on a column it is that column alone. Merging is exact, so a column standing for a minute reports the true average and the true spread of that minute, and the slowest cycle in it survives as its own.
dsp-region-empty = Nothing was measured here. livemix or the graph was not running.
dsp-span = { $from } to { $to }
dsp-span-now = now
dsp-span-ago = { $time } ago
dsp-cycles = Cycles measured
dsp-recent = Glitches, last minute
dsp-recent-hint = Cycles dropped over the last minute: the same figure the toolbar badge and the system tray are showing, worked out once by the server so that all three agree. It falls back to zero on its own once the machine settles, which is why there is nothing here to dismiss. The counters further down break the same kind of fault out by cause, but over the stretch of the chart rather than over the last minute.
dsp-health = Health
dsp-health-hint = What went wrong over the stretch the chart is showing, drawn on the same columns as the cycle times above so that reading straight down a column is reading one moment. The bars are banded by what kind of trouble it was (the mix, the clocks or the disk), which is the question that decides where to go and look. Open it for which counter moved, and when.
dsp-health-input-xruns = Input xruns
dsp-health-input-xruns-hint = A connected source that had already been delivering had no audio ready when the cycle ran, so silence was mixed in its place. Usually a source that stalled or fell behind. A source that has not started yet is counted as input inactive instead.
dsp-health-output-xruns = Output xruns
dsp-health-output-xruns-hint = The desk had nothing to give a playback device when it asked. On a graph that is an output port with no free buffer when the cycle ran, often a slow downstream sink. On a backend that opens its own devices it is the buffer in front of one running dry, which is the fault you actually hear: what the device played instead is whatever its driver leaves in an unfilled buffer.
dsp-health-input-inactive = Input inactive
dsp-health-input-inactive-hint = A connected source took no part in the cycle and had none to take: its buffers were not negotiated yet, it had never delivered a block, or the block it handed over was empty. Expected for a few cycles every time something starts playing, since a link is silent by construction until both ends have run. Sustained counts mean a source that never finished negotiating, or one still linked that has stopped producing.
dsp-health-input-size = Input size mismatch
dsp-health-input-size-hint = A source delivered a block that was not exactly one cycle long, so audio was truncated or padded with silence. Points at a rate or quantum disagreement: a source running through an adaptive resampler delivers one sample either side of the quantum in alternation.
dsp-health-output-size = Output size mismatch
dsp-health-output-size-hint = An output buffer was too small to hold a whole cycle, so the tail of the block was dropped. Points at a negotiated buffer size below the graph quantum.
dsp-health-output-stalled = Peer stalled
dsp-health-output-stalled-hint = A downstream sink had not read the block it was handed before the next one overwrote it, so a whole cycle was dropped unread. The pool never runs dry and no buffer goes missing, so this is the only counter that moves. Usually a sink that cannot keep pace with the graph, such as bluetooth.
dsp-health-track-overruns = Recording dropped
dsp-health-track-overruns-hint = A block of a recording was dropped because the buffer between the audio thread and the disk filled up: the writer has not run in the couple of seconds it holds, so there is a hole in the take. The mix is unaffected, because the audio thread never waits on a disk. Sustained counts mean the storage is too slow, or too busy, for the number of tracks being recorded.
dsp-health-track-underruns = Playback starved
dsp-health-track-underruns-hint = A block of playback was not ready when the cycle wanted it, so the track contributed silence. A few immediately after a seek are expected, which is what a seek sounds like; sustained counts mean the storage is not keeping up with what is being played back.
dsp-health-drift-dropped = Clock ahead
dsp-health-drift-dropped-hint = Frames thrown away because a capture device's clock ran ahead of the one livemix paces against, and the buffer between them filled. Only a backend that opens devices itself can see this: two cards nominally at the same rate are not, and livemix reads each capture endpoint at a ratio that holds its buffer near a target fill. That loop absorbs real drift, which is parts per million, so a count here means something else: a device that stopped, or a wake that never came.
dsp-health-drift-starved = Clock behind
dsp-health-drift-starved-hint = Frames invented because a capture device's clock ran behind the one livemix paces against, and the buffer between them ran dry. The same fault as the one above seen from the other side; read together, one of them climbing says which way the clocks are apart and both climbing says the wakes are not arriving at all. Both are about devices audio comes *from*: the same trouble on a playback device is counted as an output xrun.
# The per-device breakdown, on a backend that opens its own devices. The
# counters above are the desk's; these say which endpoint produced them, which is
# the only form of the reading somebody can act on when every device has a buffer
# size of its own.
dsp-devices = Devices
dsp-devices-hint = What each device livemix has open has had to put up with, and put the desk through, since it was opened. Counted from zero each time a device is opened, which is what changing its buffer size does, so these are what the size in force has cost so far. A device with a size that suits it sits at zero across the board however long it runs.
dsp-device-slack = Closest to empty
dsp-device-slack-hint = The least this device has had left at any point since it was opened: what it still had to play, or what was waiting beyond the block the cycle took. The one reading here that answers before anything has gone wrong: a device that has run for minutes and never dropped below a few milliseconds has room to spare, and one that has touched zero is a single late wake away from every counter below it moving. Set the buffer size by this rather than by waiting for the faults.
dsp-device-short = Not fed in time
dsp-device-short-hint = Frames this playback device was going to be missing by the time it next asked for audio, because livemix had not produced them yet. The mixer is not keeping up with the device: give it a larger block size on the desk, or less work per cycle. Its own buffer size is not what is wrong.
dsp-device-late = Ran empty
dsp-device-late-hint = Times this playback device had already played everything it held before livemix got back to it, so what came out in between was whatever was left in its buffer. This is not the mixer being slow. It is this thread not being scheduled inside the device's own period, so the remedy is a larger buffer on this device. A machine that does this at 3 ms and not at 10 ms is telling you what it can be asked for.
dsp-device-discontinuities = Read too late
dsp-device-discontinuities-hint = Times this capture device reported that frames were lost before livemix read them. Windows keeps one buffer per device and writes over it whether or not anybody has read it, so a wake that arrives after it has wrapped loses what was in it, and the device saying so is the only record that anything went missing. A larger buffer on this device is the remedy.
dsp-device-missed = Missed cycles
dsp-device-missed-hint = Cycles this capture device had no whole block ready for, so it contributed silence to the mix. The frames it did have are kept and go out on the next cycle, so what is heard is a gap and then the audio continuing. This is the device holding the desk up rather than the desk failing it: a larger buffer on it, or a smaller block size on the desk, brings the two back into step.
dsp-device-dropped = Overran
dsp-device-dropped-hint = Frames livemix threw away because the buffering in front of this device filled: it is delivering faster than the desk is consuming, and what is discarded is the oldest, since what you want after a stall is the present rather than a faithful replay of the past.
dsp-device-starved = Underran
dsp-device-starved-hint = Frames livemix invented because the buffering in front of this device ran dry. A few of these is drift between two crystals being corrected; a stream of them is a device that has stopped delivering, or wakes that are not arriving.
dsp-health-output-inactive = Output inactive
dsp-health-cycles-skipped = Cycles skipped
dsp-health-cycles-skipped-hint = The graph asked for a cycle livemix cannot run and the cycle was skipped whole: either its clock had not been reported yet, which is a not-yet rather than a fault, or its quantum is past the limit livemix advertises its buffers against. The second means the daemon is configured with a larger clock.quantum-limit than this build was made for; lower the buffer size, or the daemon's limit. It clears itself the moment the graph comes back inside it.
dsp-health-output-inactive-hint = An output port took no part in the cycle because its format was not negotiated or it had no buffers yet, so its peers re-read the previous block. Expected briefly while a link is being set up; sustained counts mean a port never finished negotiating.
mix-add-signal = Signal
mix-add-signal-audio = Audio
mix-add-signal-midi = MIDI
transport-panic-hint = Tell every MIDI destination to stop: all notes off, all sound off, and the sustain pedal released, on every channel. For a note left sounding by something livemix cannot see, such as a device unplugged part-way through one.
dsp-health-output-events-dropped = MIDI dropped
dsp-health-output-events-dropped-hint = A MIDI message reached an output port and did not leave it. Messages that merely do not fit a cycle are carried into the next one and are not counted here, so this only moves for a message too large to ever send, or one arriving at a port already holding all it can. A single oversized message is nearly always a system-exclusive dump from a device asked for its patches.

## Mixer (mix.rs, including its toolbar)

mix-edit-hint = Unlock the mixer: name this view, add, remove and hide strips
mix-editing-hint = Lock the mixer again
mix-page-hint = Show strips { $from } to { $to }
# Appended to the above, like strip-name-drag: a strip can be dragged into place
# whether or not the mixer is unlocked.
mix-page-drop = { " " }(drop a strip here to put it last on this page)
# How many strips a group shows, on the edit bar. It was `mixer-page-size-*`,
# named after the Mixer settings *page*, which is gone: what a mixer shows is the
# mixer's own and is set on its bar.
mix-page-size-hint = How many strips a group shows at a time. Turning to another page leaves every other group where it is.
mix-page-all = All
mix-group-inputs = Inputs
mix-group-outputs = Outputs
mix-group-buses = Buses
mix-group-connect = What { $dca } connects to
# Said once, at the top of a mixer whose inputs section has been given over to
# one of these, rather than repeated in the group's own title below it: this is
# the "you are here" line the filter bar carries, and the clear button beside
# it is the way back.
mix-showing-sends = Sends for
mix-showing-feeds = Feeds for
mix-showing-connects = Connections for
# The switch from only the far end of a live route to every strip that could
# take one. Worded and styled like the routing matrix's own filters, since it
# is the same question - which strips are on show - asked over a smaller run.
mix-showing-all-name = All
mix-showing-all-hint = Show every strip on the far side, not just the ones already routed
# The bar itself: shown by default, hideable while unlocked. Hiding it falls
# back to offering it only while unlocked, same as before this control
# existed - except while the inputs section is given over to something else,
# which the bar is the only way back from, so that always stands.
mix-bar-name = Toolbar
mix-bar-hint = Keep this bar up once the mixer is locked again
mix-name-hint = What this mixer is called, which is what tells one tab from another
mix-name-reset = Give the name up, so the tab is called after nothing but its colour again
mix-settings-hint = Open this mixer's settings
mix-group-dcas = DCAs
# The control ports and the feedback ports, in one run and folded away unless
# somebody unfolds it. Named for what is on the other end rather than for the
# ports, since that is what a person is looking for.
mix-add = Add
mix-add-port-hint = Add an { $direction } port: name, layout and colour are set from its own strip
mix-add-bus-hint = Add a stereo bus: its name and layout are set from its own strip
mix-add-dca-hint = Add a DCA: a fader that carries no signal, only the strips assigned to it
# What a mixer nobody has named is called. Not numbered: an identifier is drawn
# rather than counted, so there is no order to number by that would not rename a
# tab because a different one was opened.
mix-untitled = Mixer
# **What tells two unnamed mixers apart.** Every mixer has a colour from the
# moment it is made, worked out from its own identifier — so the run of them in
# the windows menu is legible before anybody has named anything, which is the
# case that was broken. Clearing it puts it back to that one rather than to no
# colour at all. Same argument, same wording, as `surface-color`.
mix-color = What colour this mixer is drawn in wherever it is named

# The windows menu's run of mixers. A mixer outlives the window it is drawn in,
# so this is where a closed one is opened again and where one is unmade for good.
mixers-title = Mixers
mixers-hint = Every mixer in this session. Closing the window one is drawn in leaves the mixer itself alone, so this is where it is found again.
mixers-none = No mixers yet. Make one here.
mixers-open-hint = Show this mixer
mixers-configure-hint = Name and colour this mixer
mixers-send-hint = Put this mixer in another session
mixers-send-title = Send: { $name }
mixers-forget-hint = Unmake this mixer (requires confirmation)
mixers-forget-prompt = Remove?
# What it costs, which is what makes the question worth asking. Nothing on the
# desk moves: a mixer is a *view* of the one mix everybody is sharing, so what
# goes is the arrangement and not a strip, a route or a level.
mixers-forget-cascade = Unmaking a mixer takes its name, its colour and the arrangement it holds: which strips it shows, which it hides, and how many at a time. The strips themselves are untouched: every other mixer still shows them, and nothing about the mix changes.
mixers-add-action = Add a mixer
# A mixer opened onto one strip's routes, or one DCA's assignments, which is a
# panel beside the mixer rather than another view of it. Titled with the word
# on the button that opened it; see `mix-showing-sends`.
window-mix-sends = Sends: { $name }
window-mix-receives = Feeds: { $name }
window-mix-connect = Connect: { $name }
window-mix-settings = Mixer settings
window-mix-settings-target = Mixer settings: { $name }

## Surface (surface.rs, control.rs, control_menu.rs)

# A grid of live references to controls that live elsewhere. Nothing on one is a
# copy: a fader here and the fader on its strip are the same fader.
window-surface = Surface
window-surface-settings = Surface settings
window-surface-settings-target = Surface settings: { $name }
surface-untitled = Surface
toolbar-surfaces = Every control surface there is, open or not: show one, recolour it, unmake it, or make another
toolbar-add-surface = Make a control surface: a grid you build by right-clicking controls
surface-edit-hint = Unlock the surface: move, resize and remove controls
surface-editing-hint = Lock the surface again, so its controls can be worked
# What a greyed control on a surface says in place of its own reading. A control
# here is borrowed from somewhere else, so the reason it cannot be worked is
# never something the control itself knows.
surface-arranging = The surface is unlocked. Lock it again to work this control.
surface-waiting = Waiting for the desk. This control has nothing to work on until it answers.
control-dca-unmetered = A DCA carries no signal of its own. What rides it is metered on the strips assigned to it.
surface-settings-hint = Open this surface's settings
surface-name-hint = What this surface is called, which is what tells one tab from another
surface-empty = Right-click any control, anywhere, to put it here
surface-resize = Drag to resize, a square at a time
surface-remove = Take this control off the surface
# **What tells two untitled surfaces apart.** Every surface has a colour from the
# moment it is made, worked out from its own identifier — so the run of them in
# the control menu is legible before anybody has named anything, which is the
# case that was broken. Clearing it puts it back to that one rather than to no
# colour at all.
surface-color = What colour this surface is drawn in wherever it is named
surface-name-reset = Give the name up, so the surface is told apart by its colour again
surface-columns = Columns
surface-rows = Rows

# The windows menu's run of surfaces, beside its run of mixers and
# worded the same way. A surface outlives the window it is drawn in, so this is
# where a closed one is opened again and where one is unmade for good. It was a
# page of the settings window; a mixer needed the same list, and two lists of
# made things belong beside each other in the menu both are opened from rather
# than one in a menu and one behind a settings tab.
surfaces-title = Surfaces
surfaces-hint = Every control surface in this session. Closing the window one is drawn in leaves the surface itself alone, so this is where it is found again.
surfaces-none = No surfaces yet. Make one here, or right-click any control.
surfaces-open-hint = Show this surface
surfaces-configure-hint = Name and colour this surface
surfaces-send-hint = Put this surface in another session
surfaces-send-title = Send: { $name }
surfaces-forget-hint = Unmake this surface (requires confirmation)
surfaces-forget-prompt = Remove?
surfaces-forget-cascade = Unmaking a surface takes its grid and every control on it. The controls themselves are untouched: a cell is a reference to a fader, not a copy of one.
surfaces-add-action = Add a surface

# The menu a right-click on any control opens. Pressing right-click a second time
# gives the browser's own menu instead.
control-menu = Control
# What was aimed at: the control first, the strip it is on second, because the
# menu is about the control and the strip is which one of them.
control-subject = { $control } on { $strip }
# What each control is called on a surface, where nothing around it says.
# The words the strip already has are the strip's own keys (strip-mute,
# config-monitor, strip-polarity-title) rather than a second spelling here; only
# the controls the strip names with a sentence needed a word of their own.
control-gain = Fader
control-trim = Trim
control-balance = Balance
control-analyze = Analyzer
control-tap = Meter tap
control-record = Record arm
control-polarity = Polarity of { $channel }
# And what each one does, for the mark beside the menu's heading. Only written
# here where the strip had no sentence of its own to lend.
control-mute-hint = Whether this strip is heard. A mute is the fader's target rather than a switch in the path, so it arrives over a few milliseconds instead of as a click.
control-solo-hint = Whether this strip is soloed. What that does depends on the solo mode: in cue it copies the strip into the monitors and moves nothing else, in place it pulls everything not soloed down in the mix itself.
control-polarity-hint = Whether this channel is inverted on its way in, ahead of the meter and the fader. What it is for is a pair of microphones on one source arriving out of phase with each other.
control-tap-hint = Where this strip's meter and analyzer read: either side of its fader, and either side of the effects around it. It moves the reading, never the audio.
control-source-tap-hint = Where this route is taken from: either side of the source strip's fader, and either side of the effects around it. This one does move audio: a send taken from before a take is played in carries the strip without it.
control-record-hint = Whether this strip is armed for recording. It has no state of its own: it stands for the lanes tapping this strip, and pressing it arms every one of them.
control-param-hint = A parameter of an effect in this strip's chain. What its travel means is the plugin's, and is read from the live plugin rather than from a copy, since two plugins spell a key the same and mean different ranges by it.
control-add-to = Add to { $name }
control-add-to-new = Add to a new surface
control-add-to-new-hint = Make a surface and put this control on it.
control-remove-from = Remove from { $name }
control-reset = Reset to default
control-reset-hint = Put this control back where it starts.
control-copy-address = Copy address
# Arming, and the same button once it is armed. Learning waits for a controller
# to send something and binds that to this control; it times out on its
# own, so "cancel" is a way to stop early rather than the only way out.
# The panic, as the control menu heads it. The bar's own hint says the same
# thing at length; this is the one line a menu has room for.
control-midi-panic-hint = Tells every MIDI destination to stop. It is a control like any other, so it can go on a surface or under a button on a controller, which is where a panic is most use.
# The transport, as the control menu heads each of its buttons. Play and stop
# report which of the two the desk is in, so a button on a controller can be lit
# by it; a rewind is a press and has nothing to report.
control-play-hint = Starts the transport rolling. It reports whether the desk is rolling, so a lit button on a controller says so.
control-stop-hint = Stops the transport, and returns to where the pass began when that is switched on.
control-transport-record-hint = Arms the next pass as a take. A mode rather than a press: it stays armed across a stop, and switching it while rolling punches in or out.
control-rewind-hint = Sends the playhead back to the start.
control-return-on-stop-hint = Whether stopping comes back to where the pass began. Switched as often as the transport is worked, which is why it is a button and not only a setting.
# One lane of the track editor. The lane's own mute and solo are about the takes
# on it and reach no strip.
control-track-arm = Arm
control-track-mute = Mute
control-track-solo = Solo
control-track-gain = Level
control-track-hint = A control of one lane of the track editor. Its mute and solo are the lane's own and are about the takes, not about the strip it taps.
# An effect's power switch, wherever it is drawn: the strip's chain rail, the
# effects editor, and the effect's own line on the routing matrix.
control-effect-enabled = Engaged
control-effect-enabled-hint = Whether the effect is in the signal or bypassed. The same switch wherever it is drawn.
# One crossing of the routing matrix. Named by what it joins rather than by a
# word, since that is the only thing that tells one crossing from the next.
control-crossing = Crossing
control-crossing-hint = One crossing of the routing matrix, which is on or off. A crossing held by a rule wider than itself is changed in the rules window rather than here.
# On a control that already answers to something. The count is the point of the
# row: two knobs bound to one fader is what somebody opens the window to find.
# Handing the range strip over to be edited, and giving it back. A range is only
# offered where the control has a travel and something is mapped to it.
control-midi-range = Range
control-midi-range-hint = Choose how much of this control a mapping reaches, on the strip beside it.
control-midi-range-done = Done
control-midi-range-done-hint = Stop editing the range and give the wheel back to the control.
control-midi-range-reading = { $mapping } reaches { $low } to { $high }.
control-midi-mapping-open-hint = Open this mapping and everything it is set to.
control-midi-controller-hint = Open the mappings window, narrowed to this controller.
control-midi-mapping-clear-hint = Remove this mapping from this control.
control-midi-mapping-orphan = A controller that is gone
# The strip itself, in the two states it has.
midi-range-hint = How much of this control a MIDI mapping reaches. Right-click the control and choose Edit range to change it.
midi-range-editing-hint = Scroll to open or close the range, drag to slide it along the travel, and click anywhere else when you are done.
control-midi-mappings = MIDI mappings
control-midi-learn = Learn
control-midi-learn-hint = Wait for a controller to send something, and bind whatever arrives to this control.
control-midi-learn-cancel = Stop
control-midi-learn-cancel-hint = Stop waiting, and leave this control bound to whatever it was.
# The heading the MIDI rows sit under, which is what lets each of them drop the
# word from its own label.
control-midi = MIDI
control-midi-clear-prompt = Forget this mapping?
control-midi-clear-cost = This control stops answering it.
control-midi-clear-action = Clear
# What a cell draws the control as. "Default" is not a kind of its own: it clears
# the cell's own choice, so the control goes back to answering for itself.
control-widget = Drawn as
control-widget-default = Default
control-widget-fader = Fader
control-widget-slider = Slider
control-widget-knob = Knob
control-widget-toggle = Switch
control-widget-button = Button
control-widget-readout = Readout
control-widget-meter = Meter

## Mixer strip (strip.rs)

strip-name-feeding = { $name } feeding { $bus }
strip-name-drag = { " " }(drag to reorder)
# The menu holding everything about a strip that is set once and left, so that
# what stands in the column itself is what a hand goes to while a mix is
# running.
strip-menu = { " " }(right-click for everything else)
# Its headed sections, in the order they are read. Settings stands alone and
# unheaded directly under the strip's own name, being the one row about the strip
# itself. Then the openers, grouped by the window each opens, because two of them
# ask the same question and only the answer's shape differs: Wiring goes to the
# routing matrix, Mixers opens a desk. Then what is done to what arrives, then
# where things are read from. The eye and the bin stand after a rule as one
# unheaded pair, which is where a menu puts what cannot be pressed again to undo
# it.
#
# **Wiring and Mixers were one unheaded run of six rows, and it read as a
# muddle.** "Route in" and "Feeds" both answer *what feeds this strip*; so do
# "Route out" and "Sends". Nothing on the row said that the first pair draws the
# wiring and the second opens a mixer of the strips themselves. The headings say
# it now, and the rows say *links* where they mean the matrix, so the two pairs
# no longer read as four ways of asking one thing.
strip-wiring-title = Wiring
strip-mixers-title = Mixers
# Watching MIDI traffic and reading what is stored: neither changes anything, so
# they are held apart from the rows that do.
strip-inspect-title = Inspect
#
# The two below were one section called "Head of the strip", which named where
# they sit in the signal rather than what either does — and was only half true,
# since a bus has a balance and no head at all. They are split by the kind of
# answer each gives: a polarity is a switch, and a trim and a balance are levels.
strip-record-title = Record
strip-resize = { $units } units wide. Pull to make it wider or narrower.
strip-polarity-title = Polarity
# Holds whichever of the two the strip has: an input port is trimmed, a stereo
# one is balanced, a stereo bus is balanced and not trimmed. So not "Trim and
# balance" — and not a restatement of the labels on the knobs themselves.
strip-levels-title = Levels
strip-config = Configure metering & routing
# Where this is wired, asked as the two questions the matrix answers on its two
# axes. Worded the way the controllers page words its own pair, since it is the
# same press: the thing is pinned on one axis and what it can meet stands on the
# other.
strip-routes-in = Show what feeds this, as links in the routing matrix
strip-routes-in-name = Links in
strip-routes-out = Show what this feeds, as links in the routing matrix
strip-routes-out-name = Links out
# The other half of that question, on the row under it: what the port is wired to
# now, and what it asks to be wired to. A rule outlives the device it names, so
# the case that most wants this is the one where the patchbay has nothing to
# show — and reaching it meant opening the patchbay anyway.
# Attaching the traffic window to a MIDI channel, which is what lets it show
# anything about one: an ordinary channel has no controller reading it, so its
# traffic is drawn as bytes. Worded as what the press does rather than as a
# state, the row being lit while it is on.
# Crossfading. Two takes that overlap become one take playing both across what
# they share, which is what the words below have to say without turning into a
# lecture: the menu that makes one is on the takes, and the menu that shapes one
# is on the crossfade itself.
tracks-join = Join these two into one take, crossfading where they overlap
tracks-join-label = Crossfade
tracks-part = Take this crossfade apart, leaving a take where each part played
tracks-part-label = Separate
tracks-crossing = Crossfade
tracks-crossing-shape = Shape
# What each shape does, in the fewest words that distinguish them. Equal power is
# the one a desk reaches for and is named for what it holds steady rather than
# for its arithmetic.
tracks-shape-equal-power = Equal power
tracks-shape-linear = Linear
tracks-shape-exponential = Exponential
tracks-shape-s-curve = S-curve

# The piano roll. A MIDI take draws the notes that were played rather than a
# waveform, and these are the presses that reach what a pointer gesture also
# reaches: they exist so that nothing here needs a modifier to be found.
tracks-notes = Notes
tracks-notes-all = Pick every note in this take
tracks-notes-all-label = Select all
tracks-notes-remove = Remove the notes that are picked
tracks-notes-remove-label = Delete
tracks-notes-louder = Play the picked notes harder
tracks-notes-louder-label = Louder
tracks-notes-softer = Play the picked notes more softly
tracks-notes-softer-label = Softer
tracks-notes-fit = Show the whole range of notes on this lane again
tracks-notes-fit-name = Fit the notes

# The editor: the same roll given a pane of its own under the list, where there
# is room to work. Double-clicking a track opens it, and the line between the
# list and the pane is dragged to divide the window between them.
tracks-editor-open = Open the notes on this track in the editor below the list
tracks-editor-open-label = Edit notes
tracks-editor-close = Close the note editor
tracks-editor-seam = Drag to divide the window between the list and the editor, or double-click to halve it
tracks-editor-empty = Double-click here to draw a note, or move the view to bring an existing take into the editor.
tracks-note-continuation = This note starts in another part. Edit it where it starts.

# Quantize. What a person picks is which notes it moves, so that is what the
# press says; and the promise that makes it safe to try is the second half of
# each line - a note that was already on a line is left exactly where it was
# played, so pressing twice is pressing once.
tracks-editor-quantize-label = Quantize
tracks-editor-quantize-all = Move every note on this track onto the grid. A note already on a line stays exactly where it was played, and how long each note is held is left alone
tracks-editor-quantize-picked = Move the picked notes onto the grid. A note already on a line stays exactly where it was played, and how long each note is held is left alone
tracks-editor-quantize-no-grid = There is no grid to move the notes onto. Set one from the transport bar above first

# What a pointer can do over the notes, said on the lane's own menu because
# almost none of it is visible: all but the strip of stems are held under Alt or
# are a double-click, so a hand that tries neither finds only the one.
tracks-notes-gesture-draw = Double-click where there is no note to draw one
tracks-notes-gesture-pick = Hold Alt and drag to pick every note you cover
tracks-notes-gesture-lane = Drag a note's stem in the strip below to play it harder or softer
tracks-notes-gesture-velocity = Hold Alt and drag the note itself to change that a little at a time
tracks-notes-gesture-zoom = Hold Alt and scroll to zoom the range of notes shown
tracks-notes-gesture-pan = Hold Alt and Shift and scroll to move the range up or down

# Stepping back and forward through take edits. The history is the desk's own
# and covers every edit to a take, notes included, so one press walks back
# through a note that was moved and a take that was moved alike.
tracks-undo = Take back the last edit
tracks-redo = Do the last edit again

strip-watch-midi-on = Watch this channel in the MIDI monitor
strip-watch-midi-off = Stop watching this channel in the MIDI monitor
strip-watch-midi-name = Watch MIDI

strip-rules = Show the rules behind this channel's links
strip-rules-name = Rules
strip-raw = Show what livemix has actually stored about this strip
strip-remove = Remove
strip-remove-prompt = Remove?
strip-remove-hint = Remove { $name } from the desk
strip-remove-cascade = Removing { $name } takes its routes and its plugin chain with it.
# The two directions a strip is looked along: what feeds it, named Feeds, and
# what it sends, named Sends. Not one question worded twice any longer — each
# is its own word, chosen to read on its own rather than paired against the
# other. A DCA is neither fed nor feeding — what it has is the strips it
# connects to — so it keeps its own word, Connect, rather than being called a
# bus.
strip-receives-name = Feeds
strip-sends-name = Sends
strip-connect-name = Connect
strip-receives-show = Open a mixer of the strips that feed this one
strip-sends-show = Open a mixer of the strips this one sends to
strip-connect-show = Open a mixer of the strips this DCA connects to
# The same three where that side has nothing on it, drawn and not pressable so
# that every strip is the same shape. What is on the far side there is the
# graph, which the patchbay shows — said the same way round as the pair above,
# so the two refusals read as one rule seen from either end.
strip-receives-none = Nothing inside livemix feeds an input; what feeds this one is in the patchbay
strip-sends-none = An output sends nothing inside livemix; what this one sends is in the patchbay
strip-sends-none-dca = A DCA feeds nothing: what it has is the strips it connects to
strip-fx = Plugin chain: { $count ->
        [one] { $count } enabled effect
       *[other] { $count } enabled effects
    }. Click to open the editor.
strip-chain-slot-engaged = { $effect }: click to open its settings, or the power button to bypass it
strip-chain-slot-bypassed = { $effect }: click to open its settings, or the power button to engage it
strip-chain-fader = FADER
strip-chain-fader-hint = The strip's fader
strip-trim = Input trim, applied ahead of the meter and the fader
strip-trim-label = TRIM
strip-balance = Balance between the left and right channels
strip-balance-label = BAL
# One per channel, so a stereo pair can have one side flipped and not the
# other, which is the case a polarity switch exists for.
strip-polarity-invert = Invert the polarity of { $channel }
strip-polarity-restore = Restore the polarity of { $channel }
strip-polarity-channel-mono = this input
strip-polarity-channel-left = the left channel
strip-polarity-channel-right = the right channel
strip-polarity-channel-n = channel { $index }

strip-mute = Mute
strip-mute-label = M
strip-solo = Solo
strip-solo-label = S
strip-analyze = Toggle realtime analyzer (RTA)
strip-record = Arm this channel for recording
strip-record-label = R
# What every control on a strip says while no audio reaches it. They are drawn
# and greyed rather than taken away: what a bus carries follows what is routed
# to it, so this is a control waiting for something rather than one that will
# never apply - and a strip that dropped these rows would stand its mute and
# solo out of line with its neighbours'.
strip-no-audio = Nothing is sending audio here. This control has nothing to work on until something does.
strip-dca-empty = Nothing is riding this group yet. This control has nothing to work on until a channel is assigned to it.
# The heading of the section holding the meter's tap, and the button in it. One
# key for both: the section and the menu the button opens are the same question
# asked twice, and two spellings of it would be two things to keep in step.
#
# **A heading says the question, not the thing.** With the value beneath it the
# pair reads as a sentence — *metered from post-fader* — and it lines up with the
# route's tap below it, which is the same shape asked about something else. It
# said "Read from" over both of them, which named neither and covered both.
strip-meter-tap-title = Metered from
# The other tap on a route strip, and its own section. A different question from
# the meter's and worth its own heading: that one is where this strip's level is
# *read*, this one is which point of the source strip actually travels — which is
# to say whether the far end hears anything at all. Under one heading with the
# meter's they were two identical buttons with nothing saying which was which.
strip-source-tap-heading = Taken from
strip-source-tap-title = Where this route is taken
strip-source-tap-hint = Which of the source strip's four points travels down this route: relative to its fader, and to the effects on that side of it. Anything reaching the strip after this point does not travel, whether it is a plugin or a take played in.
# The two readings on one line under the switches: where the fader has been
# pushed, and how loud that came out. Neither says dB — the fader's own scale
# does, an inch below — so these are what say which is which.
strip-gain-unity = Fader position in dB. Click to return it to unity, or right-click to type a level instead.
strip-gain-type = Type a level
strip-peak = The loudest this has been in dB, which is where the marker floating in the meter is. Press to clear it
# What a channel of notes shows where a channel of samples shows its fader
# position and its peak: the last thing that was played on it, and how much of
# it there was. It stands in the same two rows so that everything below lines up
# across the desk.
strip-midi-last = The last thing played on this channel
strip-midi-amount = How hard it was played, or the value it carried
strip-midi-idle = -
strip-midi-off = off
strip-midi-touch = Touch { $note }
strip-midi-control = CC { $number }
strip-midi-bend = Bend
strip-midi-program = Program
strip-midi-pressure = Pressure
strip-hide-hint = Hide this strip in this mixer. It stays on every other one, and comes back here while the mixer is unlocked.
strip-show-hint = Show this strip in this mixer again
# Wiring one of the routes in a run, said in the run's own words: this is the
# button that makes what "Sends" and "Feeds" list.
strip-link-hint = Feed this into the bus, wired straight across: left to left, right to right, mono to both sides
strip-unlink-hint = Stop feeding this into the bus



## DCAs (dcas.rs)

dca-none = No DCAs yet. Unlock the mixer to add one.
dca-unassigned = Under no DCA. Press the plus to put this strip under one.
dca-connect-none = Connected to nothing yet. Add this DCA from a port, an output or a bus.
dca-unassign = Stop riding { $name }
dca-assign = Put under a DCA
dca-assign-hint = Put this strip under another DCA

## Rotary knobs (rotary.rs)

rotary-hint = { $name }: { $value }. Drag to set, double-click to centre.

## Channel layout and position pickers (kind_select.rs, channel_select.rs)

kind-mono = Mono
kind-none = None
kind-stereo = Stereo
# What a collapsed line says where the layout has nothing to add: a MIDI channel
# carries events rather than a count of audio channels, so naming it Mono
# answered a question nobody asked of it.
kind-midi = MIDI
kind-hint = Mono is one channel; stereo is two, with one fader and a meter each.
channel-back = Back
channel-aux = Aux:
channel-cat-front = Front
channel-cat-side = Side
channel-cat-rear = Rear
channel-cat-top = Top
channel-cat-bottom = Bottom
channel-cat-lfe = LFE
channel-cat-other = Other

## Meter ballistics (ballistics.rs, settings.rs, rta.rs)

ballistics-fast = Fast
ballistics-medium = Medium
ballistics-slow = Slow
peak-hold-off = Off
peak-hold-short = Short
peak-hold-medium = Medium
peak-hold-long = Long
meters-title = Meters
meters-attack = Attack
meters-attack-hint = How quickly a meter rises to a louder signal. Fast shows the peak as it arrives; slower averages transients away.
meters-release = Release
meters-release-hint = How long a meter takes to fall the length of its scale once the signal drops.
meters-peak = Peak hold
meters-peak-hint = How long the peak marker stays at the loudest level seen before it falls back to the bar.
meters-headroom = Headroom
meters-headroom-hint = How much room under full scale a mix is worked with. Every meter turns amber here, the peak readouts band themselves by it, and the analyzer's colours turn on it.
meters-silence = Floor
meters-silence-hint = The quietest level a meter draws. Below it nothing moves a meter, so cutting it off gives the length back to the range being mixed in. The fader's own travel still reaches silence.
meters-global-hint = These settings apply to every meter in the mixer, so meters can be read against each other.

## Analyzer settings (rta.rs, settings.rs)

analyzer-title = Analyzer
analyzer-global-hint = These settings apply to every analyzer in the mixer, so one plot can be read against another.
analyzer-global-hint-detail = A single analyzer window can be expanded on its own from the range beside its plot.
analyzer-range = Range
analyzer-range-hint = How far below full scale a plot reads. Expanding it brings up the quiet end of the picture, at the cost of spending less of the height on the levels a mix is worked at. The offered ranges are the ones a spectrum is usually read over; any depth between 30 and 144 dB can be typed.
analyzer-scheme = Colours
analyzer-scheme-hint = What the levels on a plot are coloured on. Every scheme turns where the headroom is set, so a colour still says when a signal is getting loud.
analyzer-scheme-level = Level
analyzer-scheme-heat = Heat
analyzer-scheme-mono = Mono
analyzer-attack = Attack
analyzer-attack-hint = How quickly a band rises to a louder signal. Fast shows the peak as it arrives; slower averages transients away. Measured as time to cross the whole plot, so it means the same thing whatever range the plot is read over.
analyzer-release = Release
analyzer-release-hint = How long a band takes to fall the length of the plot once the signal drops. Slower is easier to read a shape from; faster follows what is happening now.

## Buffers (clock.rs, settings.rs)
#
# A section of the Audio page rather than a page of its own, headed in the words
# of whichever backend is running.

clock-title = Graph clock
# The same section under a backend that opens its own devices. There is no graph,
# and "quantum" is the graph's word for a size negotiated across one; what such a
# backend has is a period per device that livemix asks for when it opens them.
clock-title-device = Device buffer
# And under a backend with no device at all, where there is a clock but nothing
# whose buffer could be set.
clock-title-fixed = Audio clock
clock-fixed-hint = This backend runs the desk on a clock of its own and throws the audio away, so there is no size to set.
clock-fixed-hint-detail = The mixer still runs: strips meter, plugins process, tracks record. Choose another backend above to send the sound somewhere.
clock-unknown = Not known yet
clock-quantum = Quantum
# The same reading where there is no graph: the number of frames the desk mixes
# per cycle. Livemix's own, and no device's — each device is opened at a period
# of its own and the block is squared against none of them.
clock-quantum-device = Block size
clock-rate = Sample rate
clock-format = Format
clock-forced = Forced quantum
clock-not-forced = Not forced
clock-forced-rate = Forced rate
clock-default-quantum = Default quantum
clock-default-rate = Default rate
clock-limits = Quantum limits
clock-limits-value = { $min } to { $max } frames, hard limit { $limit }
# The same range where the device counts in units of its own, which turns it
# from an interval into a list. Without the step, "128 to 480" reads as though
# any size between them could be asked for, and most of them cannot.
clock-limits-value-step = { $min } to { $max } frames, in multiples of { $step }
clock-frames = { $frames } frames
clock-frames-latency = { $frames } frames ({ $ms } ms)
clock-latency = { $ms } ms
clock-hz = { $rate } Hz
clock-wanted = Buffer size
# Said for both backends, so it cannot name a graph: on one that opens its own
# devices there is none, and the latency is no less real for that.
clock-wanted-hint = { $frames } frames is { $ms } ms of latency each way, at the current rate.
clock-wanted-hint-no-rate = Applied once the graph reports the rate it is running at.
clock-wanted-rate = Sample rate
clock-wanted-rate-hint = The rate livemix asks the machine to run at. The two families are not interchangeable: 44100 and its multiples are what most music is, 48000 and its multiples are what video and desktop audio default to, and running one while your material is the other resamples everything. Auto takes whatever the machine has already settled on, which is what you want unless you know your material is the other family.
clock-rate-refused = Running at { $running } Hz rather than { $rate }.
clock-rate-refused-detail = The graph settles its own rate and something else on the machine may be holding it. The setting is kept, and applying it again once whatever wants { $running } has finished will take.
# The same under a backend that opens its own devices, where the refusal has a
# specific and common cause worth naming.
clock-rate-refused-device = Running at { $running } Hz rather than { $rate }: another application holds the engine.
clock-rate-refused-device-detail = Windows only lets the shared audio engine move while no other application is using it, so the ask was refused and the engine is converting instead. The setting is kept: close whatever else is playing and it will take.
clock-auto = Auto
clock-auto-hint = Take whatever quantum the graph negotiates. Applying this releases the graph, and enforcing it keeps the graph released.
# The same choice under a backend that opens its own devices, where it is not
# "leave it alone" at all: livemix asks each device for the smallest period it
# will take that is still a few milliseconds long.
clock-auto-hint-device = Let livemix pick: the shortest period each device will take that is still safe on a general-purpose machine. Not the same as leaving a device at its own default, which is usually much longer. Set a size below for that.
# Said only where rounding is what actually happened — the size asked for is one
# the device counts past rather than lands on. A size that is a multiple of the
# unit and still not running is clock-device-refused below, which is a different
# thing to have gone wrong.
clock-rounded = Running at { $running } frames rather than { $frames }: rounded to a multiple of { $fundamental }.
clock-rounded-detail = This device counts in multiples of { $fundamental } and rounds down to the one below. Ask for a multiple of { $fundamental } to get exactly what you set.
# The other way a device ends up somewhere it was not asked for: the size is one
# it takes, and it is not the one in force. The engine's period belongs to
# whoever opened the device first, exactly as its rate does above.
clock-device-refused = Running at { $running } frames rather than { $frames }: another application holds the device.
clock-device-refused-detail = { $frames } is a size this device takes, but Windows only lets a device's period move while no other application is using it, so the ask was refused and it stayed where it was. The setting is kept: close whatever else is playing through it and livemix will take the size next time it opens the device.
clock-out-of-range = { $frames } frames is outside what this machine will run ({ $min } to { $max }).
clock-out-of-range-detail = The setting is kept: the nearest size that works is used meanwhile, and this one takes over if it ever becomes reachable.
clock-custom = A size that is not on the list, in frames. The list is powers of two because that is what most devices and applications think in; a device that counts in something else will run at the nearest size it takes.
# The devices, under everything that is the desk's, on a backend that opens its
# own. A picker rather than a row per device: a machine has as many endpoints as
# it has, and the form is one control per row.
clock-devices = Devices
clock-devices-hint = What one device is running at, and what it can be asked for. Every device answers for itself, with its own rate and its own range of sizes, so the readings below are about whichever one is named above them and about no other.
clock-device = Device
clock-device-hint = Which device the rows below are about. Sizes are per device because devices differ: a microphone that will not go below 480 frames beside an interface that will take 144 is an ordinary laptop. One you have not given a size of its own runs at the desk's.
clock-device-pick = Choose a device
clock-device-none = No devices yet. The audio thread has not started, or there is no sound card here.
# What this device was actually granted when livemix opened it, which is not
# necessarily what it was asked for: see clock-rounded.
clock-device-running = Running at
# The buffer audio is actually captured out of or rendered into, which is not
# the period above it: the period is how often the device wakes livemix, and the
# shared engine ordinarily holds several of them. This is the number somebody
# means by "the buffer this device is using".
clock-device-buffer = Buffer
# Nothing is patched through it. It is still a device with a size to set — that
# size is what it will be opened at — so the row says why it is blank.
clock-device-closed = Not open
clock-device-rate = Sample rate
clock-device-channels = Channels
clock-device-channels-value = { $channels }
clock-device-default = Device default
clock-device-out-of-range = { $frames } frames is outside what this device will run ({ $min } to { $max }).
clock-device-out-of-range-detail = The setting is kept: it is opened at the nearest size it takes, and this one takes over if the device ever reports that it will.
# Which way audio goes through a device, in the picker. A sound card is
# published twice — once to play into and once to read from — and Windows gives
# both the same friendly name, so the list has the same row twice without this.
clock-device-playback = { $device } (playback)
clock-device-capture = { $device } (capture)
# The size shown on a device's row in the picker, where it has one of its own.
clock-device-at = { $device } ({ $frames } frames)
clock-device-size = Buffer size
clock-device-size-hint = What livemix opens { $device } at, instead of the desk's size. Smaller is less delay through this device and less time for the machine to answer each of its wakeups before it drops audio; larger is the reverse. Only sizes it will actually run are offered, which is why most round numbers are missing. Leave it on the desk's size unless this one needs something different.
clock-device-desk = The desk's buffer size
# The range this device reports it will run, in the unit it counts in. This
# device's own answer, asked of it by name — every device on the machine has one
# and they routinely differ.
clock-device-range = Period range
clock-enforce = Enforce while running
clock-enforce-hint = Put the size back whenever anything else moves the graph off it, and on every startup. With this off it is applied only when you ask, with Apply once below or by picking a size from the toolbar.
clock-apply = Apply once
clock-apply-hint = Set the graph to this buffer size now, and leave whatever changes it afterwards alone. With Auto this releases the graph, so it negotiates its own size again.
clock-global-hint = How many frames the desk mixes at a time. On { $backend } it is not livemix's to keep.
clock-global-hint-detail = The whole graph runs at one size, so everything else sharing it moves when this moves, and any of them can move it back, which is what the switch to hold it and the button to apply it are for. A size forced here outlives livemix; pick Auto and apply to hand the graph back.
# The same page under a backend that opens its own devices. There is no graph to
# share, so none of what the line above warns about can happen — and the two
# controls it justifies are off, each saying so beside itself.
clock-own-hint = How many frames the desk mixes at a time. On { $backend } the size is livemix's own.
clock-own-hint-detail = Every meter, plugin and recording works a block at a time, and the mixer has one block's worth of time to finish each one, so a smaller size is less delay from input to output, and less room for the machine to be late before you hear it. Larger is the reverse. Changing it reopens every device livemix has open. Nothing else on the machine runs at this size, and nothing else can move it.
# Before any backend has reported. The page is drawn in the graph's vocabulary
# meanwhile, which is what livemix ships expecting, so it says so rather than
# letting the reader take it for an answer.
clock-backend-pending-hint = No audio backend has reported yet, so this page is drawn as a graph's until one does.
clock-backend-pending-hint-detail = What these settings mean depends on which one runs. Pick it above, or wait for this line to say which started.
clock-unavailable = The graph's settings cannot be written from here, so no size can be applied.
clock-unavailable-detail = Either the daemon exposes no settings metadata, or this client is not permitted to change it. The size above is still stored, and enforcing it will impose it if the daemon ever allows it.
clock-enforce-unavailable = Nothing to hold the size against.
clock-enforce-unavailable-detail = { $backend } opens its own devices and no other application can move them off the size livemix asked for. The size above is the whole of the setting.
clock-apply-unavailable = Nothing to apply it to.
clock-apply-unavailable-detail = { $backend } takes the size when it opens a device, so changing the size above reopens them at it. There is no separate step.
clock-realtime = Realtime audio thread
clock-realtime-hint = Ask the system to let livemix's audio thread interrupt other work so that a cycle meets its deadline even while the machine is busy. Turn it off to give up that guarantee in exchange for staying out of everything else's way, which is worth doing where the audio matters less than what the machine is otherwise doing. Whether it can be granted at all depends on how the system is set up.
clock-realtime-state = Scheduling
clock-realtime-normal = Ordinary priority
clock-realtime-direct = Realtime priority
clock-realtime-rtkit = Realtime priority, granted by rtkit
# Windows, where the answer is not a priority number at all: MMCSS undertakes to
# serve the thread a share of each scheduling period rather than merely putting
# it at the front of a queue.
clock-realtime-pro-audio = Scheduled as Pro Audio by MMCSS
clock-realtime-denied = Ordinary priority: realtime was refused
clock-realtime-denied = Nothing on this system would grant realtime scheduling, so cycles may be late while the machine is busy.
clock-realtime-denied-detail = On Linux this usually means the account has no realtime priority limit and rtkit is not running: installing PipeWire's own limits configuration, or joining a group that has one, is what grants it.

clock-backend = Audio backend
clock-backend-hint = Which audio system livemix runs on. Every backend livemix knows is listed, including any this copy was not built with, so a choice made on one machine still says what it meant on another. Changing this restarts the audio thread; the desk, its routing and anything recording are all kept across the gap.
clock-backend-state = Running
clock-backend-none = Nothing is running
clock-backend-absent = This copy of livemix was not built with the { $backend } backend.
clock-backend-absent-detail = It cannot be started here. The setting is kept as it is: run a build that has it, or choose one of the others.
clock-backend-unavailable = The { $backend } backend is not running.
clock-backend-unavailable-detail = The setting is kept as it is, so if whatever it needs comes back, whether a daemon being started or a device being plugged in, livemix will use it again.
clock-backend-null = None
clock-backend-pipewire = PipeWire
clock-backend-wasapi = WASAPI

## Audio (settings.rs)
#
# One page: which stack livemix runs on, and then what that stack's buffers are
# doing. The second question is only answerable once the first is, which is why
# they are read together rather than a tab apart.

audio-title = Audio
backend-hint = Which audio system livemix runs on, and what this machine can do with each.
backend-hint-detail = It is the setting everything below depends on: how the block size is arrived at, whether there are devices to set one on, and whether a strip can be published as a device of its own, are the chosen backend's answers rather than livemix's.
backend-unknown = livemix has not said yet which audio backends this machine has.
backend-unknown-detail = It arrives with the rest of the state. If this does not clear, the server is not answering.

## Startup (settings.rs)

keyboard-off = The virtual instrument is turned off.
keyboard-off-detail = Turn it on under Audio in the settings and its keys appear here. It plays into whichever channel you have named it on, the same as anything else that is plugged in.
keyboard-keys = Two octaves from C{ $octave }. The letters play, Z and X move the octave, and a note sounds for as long as it is held.
keyboard-lower = Down an octave
keyboard-raise = Up an octave
keyboard-velocity = Velocity
keyboard-velocity-hint = How hard the keys strike, from 1 to 127. A key played with the mouse or a letter strikes at this; playing softly is what a device with weighted keys is for.

virtual-instrument = Virtual instrument
virtual-instrument-hint = A keyboard on the screen, played like an instrument that is plugged in.
virtual-instrument-hint-detail = It is offered wherever a real one is offered, so it can be named on a channel, routed anywhere from there, recorded onto a lane, and watched in the traffic window. Nothing downstream is told the notes came from the screen.
virtual-instrument-enabled = Offer the instrument
virtual-instrument-enabled-hint = Offers a device called Virtual Instrument, which the Keyboard window plays. It makes no sound until you name it on an input channel, the same as a keyboard you have just plugged in. Turning it off takes the device away again and leaves the channel standing.

startup-title = Startup
startup-enabled = Start when you log in
startup-enabled-hint = Installs livemix into your desktop's startup applications, launching it with the same address and database this server is using. Turning it off removes the entry again.
startup-hint = This setting belongs to your desktop rather than to livemix.
startup-hint-detail = Your session's own startup settings can change it too; whichever of the two you use, this shows what is actually installed.
startup-unsupported = livemix cannot install itself to start with the session here.
startup-unsupported-detail = This system has no mechanism livemix knows how to write to, so starting with the session can only be set up by hand.

## Network (settings.rs)

# The page is named for the network rather than for the peers listed on it: the
# links are most of what is here, but the transport they are carried over is
# here too, and somebody looking for which port signal arrives on was not
# looking for a list of machines. The keys below stay spelled `peers-` because
# that is still what each one of them is about.
network-title = Network
peers-hint = Other livemix instances this one is joined to.
peers-hint-detail = A link is one link and it is set up from one side: type the other machine's address and paste its key, and once it is up both ends can route to each other. The far end needs no entry for this one.
# Said on the page rather than only in the manual. A credential trusted for more
# than it is worth is worse than none: nobody puts a lock on a door they know is
# open, and nobody leaves one open they think is locked.
peers-trust = A key keeps the wrong mixer out. It does not make the link private.
peers-trust-detail = It stops another livemix joining by accident and stops a stray process on the network feeding you signal. It travels in the clear, so anything that can watch the network can read what crosses the link. livemix is built for a local network you trust, such as a stage or a studio, and not for the open internet.
# The fast path, switched on where datagrams arrive.
# The jitter buffer, which only does anything where datagrams are, and so is
# disabled rather than hidden while UDP is off.
peers-jitter = Wait for late blocks
peers-jitter-hint = How many blocks out of order a link will wait through before giving up on one. Waiting costs that much delay whether or not the block turns up; not waiting loses it when it was merely late and took a different way round the network. None is right on one switch; a little is right across a building.
peers-jitter-none = None
peers-fast = Datagrams
peers-fast-hint = Signal is going straight to this peer rather than over the connection the browser uses. A link that asked for this and found nothing arriving goes back to the ordinary path on its own, and this stops being shown.
peers-faults = { $count } lost
peers-faults-hint = Signal this link did not carry since it connected. { $lost } never arrived, { $late } arrived after something later had already played, and { $dropped } arrived but were never played, because this machine did not keep up with them. Anything at all here on the ordinary path means the network is in trouble; over datagrams a few is the weather, and a lot means the jitter setting is worth raising. This clears when the link reconnects.
peers-udp = Enable UDP
peers-udp-hint = Let peers send signal straight to this machine over UDP instead of over the connection the browser uses. It is faster and it can lose the odd block, which is the trade: a lost one is a dropped block rather than everything behind it waiting. Only peers already joined with your key can send anything, and a link that finds nothing arriving goes back to the ordinary path and says so in the log.
peers-udp-host = UDP address
peers-udp-host-hint = Which of this machine's addresses signal arrives on. All interfaces is right almost always, because a peer reaches this machine at whatever address it already dialled, and pinning one refuses the others for no reason this end knows. Pin one where this machine is on two networks and only one of them is where a mix should be arriving, such as a stage LAN beside a house wifi. It is picked from the same menu the Address page uses. It comes into force as soon as it is set, and links already up are told where to send.
peers-udp-port = UDP port
peers-udp-port-hint = Which port signal arrives on. Open this one in the firewall on this machine. The default sits next to the port livemix serves browsers on so the two read as one machine's pair; change it if something here has that number already. It is shown while UDP is off so you can see what would be opened, and it can only be set while it is on. It comes into force as soon as it is set, and links already up are told where to send.
# There was a line here saying the address and port came into force at the next
# start. It was true when the socket was bound once as livemix started and it is
# not any more: the setting applies as it is set. What replaces it is the one
# thing that can now go wrong, said only when it has: the socket is opened when
# the setting is, so an address this machine does not have stops datagrams
# rather than waiting for a restart, and without this the page would look
# exactly like a machine that is working.
peers-udp-unbound = UDP is on, but livemix is not taking datagrams.
peers-udp-unbound-detail = The address or the port could not be opened: either this machine has no such address, or something else is already on that port. Nothing is lost while this stands. Links carry over the connection the browser uses, which is what they do whenever UDP is off, and they move back on their own once this is set to something that works. The log says which of the two it was.
peers-own-key = This machine's key
peers-own-key-hint = What another livemix has to present to join this one. Copy it and paste it into that machine's peer list, beside this machine's address.
peers-copy-key = Copy
peers-joined = Joined to
peers-remove = Stop being joined to this one
peers-add-address = Address
peers-add-address-hint = Where the other livemix is listening, as host and port, such as mixer:8140. It is the address shown on that machine's own Address page.
peers-add-key = Its key
peers-add-key-hint = The other machine's key, copied from its own peer page.
peers-add-name = What to call it
peers-add-name-hint = What this desk calls it, or leave it empty to use whatever it calls itself. Two names for one link is ordinary: "the stage box" is what it is from here.
peers-add = Add a peer
peers-add-cancel = Leave it unadded
peers-none = Not joined to anything yet.
peers-remove-prompt = Stop being joined to this one?
peers-remove-cost = The address and the key go with the row, so joining again means being given both a second time.
peers-remove-action = Remove
# Where one link stands. Four words, and the same four wherever a peer is named:
# a matrix that drew a peer as live while this page knew it was down would be a
# mixer lying about where the signal is going.
peer-connecting = Connecting
peer-connected = Connected
# Comes back on its own, and wants nobody's attention.
peer-down = Not reachable
# Never comes back on its own, and wants a person: the key is wrong, or the two
# builds do not speak the same protocol.
peer-refused = Refused

## Server address (settings.rs)

server-title = Address
server-hint = Where livemix listens for browsers. It moves as soon as you set it.
server-hint-detail = Moving it does not disturb anything already connected, including this page: a listening address is only how a browser arrived, not what its connection is made of, so what is open stays open on the address it came in on. What changes is where the next browser has to look. If the new address cannot be opened, livemix stays on the one it was already serving and the row above says the change has not taken.
server-address = Listen on
server-address-hint = Which of this machine's interfaces livemix accepts connections on. Only this machine keeps it off the network entirely; all interfaces makes it reachable from anywhere that can route here. Double-click to store nothing at all, which leaves whatever address livemix was started with.
# The address menu (address_menu.rs), which is shared: the same list is what
# picks the address browsers reach livemix at and the address UDP arrives on, so
# these are not spelled `server-`.
address-local = Only this machine
address-any = All interfaces
address-custom = Custom
server-port = Port
server-port-hint = Chosen automatically means the system picks a free port each time livemix starts, so nothing else on the machine can collide with it; and nothing can be bookmarked either, since the number is different every run. Set a fixed port to have an address that stays put.
server-port-auto = Chosen automatically
server-port-fixed = Fixed
server-remote-warning = livemix has no authentication. Only use this address on a network you trust.
server-remote-warning-detail = There is no password of any kind. On this address, anything that can reach this machine can mix, mute and reconfigure your audio.
server-bound = Listening on
server-unset = Nothing is stored, so livemix is listening wherever it was started.
server-unset-detail = Changing anything above stores an address of livemix's own, which it uses from then on.
server-logs = Log folder
server-logs-hint = Where livemix writes an account of each run. The run in progress is livemix.log and the previous few are kept beside it, so the run that just went wrong is still there after a restart. Opening it opens it on the machine livemix is running on, which is not this one unless you are sitting at it.
server-logs-open = Open
# The one setting that changes what somebody opening this machine is shown.
server-satellite = Carry to another mixer
server-satellite-hint = Make this machine a satellite: it carries what is plugged into it to another livemix, and opens on the wiring rather than on a mixer. It is the same server either way and nothing is turned off, there is simply no mix to make here. Takes effect when livemix restarts.
server-pending = Not yet applied
server-pending-hint = What is stored above is not what this server is running, and only a restart can close the gap. Restarting interrupts the audio for about a second and puts everything back as it was.
server-apply = Apply and restart
server-follow = livemix will restart, and this page will follow it to { $url }.
server-follow-random = livemix will restart on a port chosen for it, which nothing can know in advance, so this page cannot follow. Open it again from the tray icon, or by running livemix.
server-follow-command-line = livemix will restart on whatever address it was started with, which this page has no way of knowing. Open it again from the tray icon, or by running livemix.
server-restarting = Waiting for livemix at { $url }...
server-restarting-lost = livemix is restarting. Open it again from the tray icon, or by running livemix.

## Solo (settings.rs)

solo-title = Solo
solo-hint = Solo answers one question, where do I hear it, in one of two ways.
solo-hint-detail = As a cue, a soloed strip goes on feeding everything it normally feeds and a copy is heard on every output marked as a monitor; nothing else moves, which is what makes it safe to press on a running mixer. In place, everything that was not soloed drops away in the mix itself, which is the answer for a desk with one pair of speakers and nowhere to put a monitor.
solo-mode = Where solo is heard
solo-mode-hint = Where the result of a solo comes out. Automatic uses the cue when some output is a monitor and works in place otherwise, so solo does something whichever way the machine is set up. Never both at once: a cue that also silenced the mix would leave nowhere to hear the mix from.
solo-mode-auto = Automatic
solo-mode-cue = Monitors
solo-mode-in-place = In place
solo-mode-in-force = Automatic is currently working { $mode }.
solo-exclusive = Exclusive solo
solo-exclusive-hint = Whether a new solo joins the ones already up or cancels them. Adding lets two channels be held against each other; one at a time is quicker for walking a desk looking for something.
solo-dim = Everything else
solo-dim-hint = How far the material you did not solo drops. One setting for both ways of listening, because it is one question: on a monitor it is how far that monitor's own mix falls under the cue, in place it is how far every strip that is neither soloed nor solo safe falls. All the way down is what both did before this could be set.
solo-level = Cue level
solo-level-hint = How loud the cue is handed to a monitor. A cue summed from several soloed strips sits well above one summed from a single quiet channel, and this is the trim for that. Nothing to do with the setting above, which is about everything you did not solo.
solo-tap = Heard from
solo-tap-hint = Which point on a soloed strip the monitor hears. Pre-fader is the classic PFL: the strip as it arrived, wherever its fader happens to be sitting, which is what makes solo a way of finding a signal. Post-fader is AFL: the strip as it is being mixed.
solo-mute = Solo ignores mute
solo-mute-hint = Whether soloing a strip you have muted still lets you hear it. Muting a channel and then soloing it to find out what is on it is the ordinary way to identify one, so the cue ignores the mute by default. Following it instead is the reading that a muted channel should be inaudible everywhere. Only a post-fader tap is affected either way: mute rides in the fader a pre-fader cue sits ahead of.
solo-monitors = Monitors
solo-monitors-hint = The output ports the cue is heard on. Set on the port itself, from its own strip: press the cog and turn on Monitor.
solo-no-monitors = No output port is a monitor, so cue has nowhere to go.
solo-no-monitors-detail = Press the cog on an output strip and turn Monitor on, or leave solo working in place.

## Layout (settings.rs)

layout-title = Layout
layout-hint = How the workspace is arranged is set by moving the windows themselves, and is remembered per session.
layout-hint-detail = Which windows are open, where they are docked and how big they are all follow the windows. The one thing that cannot be done by moving them is to give the whole arrangement up at once.
layout-reset = Reset the layout
layout-reset-hint = Closes every window, puts the docks back to their share of the screen and gives every panel its own height again. This window goes with the rest of them.
layout-reset-action = Reset

toolbar-title = Toolbar
toolbar-hint = What the bar along the top of the screen shows.
toolbar-hint-detail = The toolbar is where the desk says how it is doing: whether it is connected, what its buffers are set to, whether the audio is keeping up, and what is being recorded. Anything you do not need is taken off it here, and the room goes to what is left. The windows button and the warning mark stay whatever you choose: a menu you cannot reach and a fault nobody is told about are worse than a crowded bar. Taking the transport off hides the buttons only, so the keys that play and stop still work.
toolbar-item-connection = Connection
toolbar-item-connection-hint = Whether this screen is talking to the server, and which format it asked for.
toolbar-item-clock = Buffer size
toolbar-item-clock-hint = What the graph's buffer is set to, and the sizes it can be moved to.
toolbar-item-dsp = Audio health
toolbar-item-dsp-hint = How much of each cycle the audio is taking, and how many it has dropped in the last minute.
toolbar-item-transport = Transport
toolbar-item-transport-hint = Play, stop, rewind and record, with the clock beside them. The keys keep working when the buttons are off.
toolbar-item-solo = Clear solo
toolbar-item-solo-hint = The button that appears while something is soloed, which takes everything back out of solo.
toolbar-item-session = Session
toolbar-item-session-hint = Which session this screen is looking through, and the ones it can be moved to.
toolbar-item-language = Language
toolbar-item-language-hint = Which language the desk is read in.

# Which desk the workspace is read on. Beside the arrangement rather than on a page
# of its own: both are what the workspace looks like and both are the session's.
theme = Appearance
theme-hint = Which desk this screen reads. Stored against the session, so two people on one livemix can be in different rooms; the mixer itself is the same either way.
theme-default = System
theme-dark = Dark
theme-light = Light

## Stored settings (raw.rs)

raw-global-hint = Settings for this machine, exactly as they are stored: the key each one is keyed by, and the payload kept against it. Shared by everyone connected, whichever session they are in.
raw-session-hint = Settings for the session this browser is looking through, exactly as they are stored.
raw-session-hint-detail = Everyone else in it sees these; everyone in another session has their own.
raw-thing-hint = What livemix has written down about this, key by key.
raw-thing-hint-detail = A setting is stored here and read from here, so this is what to look at when what is on the screen and what livemix is doing appear to disagree. What is typed is sent the same way the control that owns it sends it, and the row then shows what came of it.
raw-empty = Nothing stored.
raw-gone = That is no longer there.
raw-save-hint = Store { $key }
raw-remove-hint = Forget { $key } entirely
raw-invalid = Not JSON, so it would be refused
raw-expand-hint = Show the payload laid out over several lines
raw-collapse-hint = Show the payload as the single line it is stored as
raw-conflict = This setting was changed elsewhere while you were editing it. Take what arrived and lose your edit, or keep yours and store it over theirs.
raw-accept-hint = Take what arrived and give up this edit
raw-override-hint = Keep this edit and store it over what arrived

## Realtime analyzer (rta.rs)

rta-waiting = Waiting for audio...
rta-empty = No sources. Turn on a strip's analyzer to add one.
rta-stop = Stop analyzing { $name }
rta-hide = Hide { $name } from the plot
rta-show = Show { $name } on the plot
rta-unnamed-port = Channel
rta-unnamed-bus = Bus
rta-unnamed-plugin = Effect
rta-hover = Hover a band for levels
rta-view = Reading
rta-view-bars = Bars
rta-view-spectrogram = Spectrogram
rta-view-only = The plot has to show one of the two
rta-settings = Analyzer settings
rta-settings-hint = How every analyzer on the desk is read. They are set here so the effect is visible on the plot while it is being made, and they are the same settings the Analyzer page holds: one answer, wherever it is set from.
rta-settings-summary = { $range }, { $scheme }
rta-split = Drag to divide the plot; double-click to even it up
rta-now = now

## Strip settings window (config.rs)

config-noun-port = port
config-noun-bus = bus
config-noun-dca = DCA
config-noun-controller = controller
# A device out in the graph, which this desk did not make and does not own. What
# it is called here is an opinion about somebody else's thing, which is why the
# field is an override rather than a name.
config-noun-node = device
config-node-name-hint = What to call this device on this desk. Left empty it answers to the name it publishes, which is what every other machine calls it.
config-route-name = { $from } to { $to }
config-empty = Press the cog on a strip to edit it here.
config-name = Name
config-layout = Audio channels
config-layout-hint-port = Audio channels this port presents. None removes its audio endpoints; MIDI support is independent.
config-midi-enabled = MIDI support
config-midi-enabled-hint = Present a MIDI endpoint in Routing, alongside any audio channels. Connect a MIDI device or the virtual instrument to feed notes into this channel.
config-layout-hint-bus = How wide the mix is. Every route in and out of the bus follows it unless it maps its channels explicitly.
config-channel = Channel
config-channel-hint = The position this port carries, as the graph sees it.
config-colour = Colour
config-colour-title = The band this { $noun } is drawn with
config-colour-hint = How this { $noun } is banded wherever it is drawn. Cleared, it is drawn without a band.
config-text-colour = Text colour
config-text-colour-title = The colour this { $noun }'s name is written in
config-text-colour-hint = What colour this { $noun }'s name is written in. Cleared, it keeps the colour it would otherwise have had.
config-protocol = Protocol
config-protocol-hint = How what arrives on this controller is read, and how what goes back out is written. A controller speaks one language, so this is asked of the controller and not of each of its ports.
config-feedback = Feedback
config-feedback-on = Control and feedback
config-feedback-off = Control only
config-feedback-hint = Whether livemix tells this controller where its controls are, which is what a motorised fader or a lit button needs. Switching it on is what gives the controller an output port; the desk makes it.
config-advertise = Sharing
config-advertise-on = Offered to other machines
config-advertise-off = This machine only
config-advertise-hint = Let livemix on other machines listen to this controller. They take it up themselves and it arrives with its name still on it, so it can be mapped over there exactly as it is here.
config-controller-connections = Connections
config-controller-control = Control from
config-controller-control-hint = The device this controller's knobs, faders and buttons arrive from. It is one of livemix's input ports, and what feeds it is the hardware's MIDI output.
config-controller-feedback = Feedback to
config-controller-feedback-hint = The device livemix tells where its controls are, which is what a motorised fader or a lit button needs. It is one of livemix's output ports, and it feeds the hardware's MIDI input. It exists only while feedback is on.
config-controller-no-port = None
config-meter = Metering
config-meter-hint = Where the level meter and the spectrum analyzer read this strip. It moves the reading, never the audio. Ahead of the fader the reading stays put as the fader moves, so it shows the level arriving. After the fader the reading follows the fader, so it shows the level the mix is given.
config-meter-hint-effects = Where the level meter and the spectrum analyzer read this strip. It moves the reading, never the audio. Ahead of the fader the reading stays put as the fader moves, so it shows the level arriving; after the fader it follows the fader, so it shows the level the mix is given. Ahead of the effects the reading is the signal a compressor or a gate is set against; after them it is what those effects left behind.
config-trim = Input trim
config-trim-hint = Correction applied at the head of the strip, ahead of the meter, the fader and every route.
config-insertion = Routing insertion
config-insertion-hint = Where this route reads the source: ahead of its fader or after it, and ahead of that side's effects or after them.
config-monitor = Monitor
config-monitor-hint = Whether the solo cue is heard on this port. While anything is soloed, a monitor carries the cue instead of whatever is normally routed into it; the rest of the mix is untouched. Any number of outputs can be monitors.
config-monitor-on = Carries the solo cue
config-monitor-off = Does not carry the cue
config-solo-safe = Solo safe
config-solo-safe-hint = Whether an in-place solo leaves this strip standing, and whether it is in the cue whenever anything is soloed. A reverb return or a talkback wants both: a channel auditioned without its return is not what that channel sounds like, and a talkback that went away the moment anything was soloed would go away exactly when it was wanted. On a DCA this exempts every strip under it.
config-solo-safe-on = Survives a solo
config-solo-safe-off = Drops with the rest
config-strip-title = On the strip
config-strip-hint = How wide this strip stands, and what it is built out of.
config-strip-hint-detail = A strip is a stack of rows under its name, and each row can be split into columns. Every part of a strip goes in one of those cells - the fader, the meter, the mute and solo, the arm, the trim, the balance, the analyzer - and anything you leave out is still in the strip's own menu, which a right-click on the name reaches. A part this strip has nothing for is simply not drawn, so one layout suits a channel, a bus and a group alike. Width is counted in units: two is what a strip has always been, and a wider one gives the name and the meters more room without changing anything else about it.
config-width = Width
config-width-hint = How many units wide the strip stands. Two is the usual. A strip can also be pulled wider by its edge while the mixer is being edited.
config-layout-source = Layout
config-layout-source-hint = Whether this strip is built out of its own rows or borrows a template. A template is a layout the whole desk shares, so changing one changes every strip that borrows it; its own rows are this strip's alone. Templates are made under Strip layouts in the settings. Width is never part of a template - a strip keeps its own whichever way this is set.
config-layout-own = Its own rows
config-desktop = Desktop control
config-desktop-hint = Whether the desktop offers this strip as a volume control: a slider in the panel with the mute and the solo beside it. Meant for the handful of things you think of as "the sound" (a microphone, the speakers, a group) rather than for every channel on the desk, since a panel holding thirty sliders is no longer a panel.
config-desktop-on = In the panel
config-desktop-off = Not in the panel
config-device = Own device
config-device-hint = Whether this port stands in the graph as a node of its own rather than as a pair of ports on the livemix node. A node is what an application picks from its output list and what the system can make a default, so this is what turns a channel into something a browser or a call can be pointed at by name; without it the port is still there to be patched, just not to be chosen. Costs one graph hop, so it is worth setting on the few channels other applications reach for rather than on all of them.
config-device-on = Its own device
config-device-off = On the livemix node
config-device-unsupported-hint = { $backend } opens the machine's own devices rather than standing in a graph, so a port cannot be offered as a device somebody picks by name. The setting is kept and comes back if livemix is run on a backend that can publish one; the port is still there to be patched either way.
config-midi = MIDI meter
config-midi-hint = Whether this strip draws a MIDI meter beside its level: a flat yellow band, no fader, that jumps to the velocity of each event and falls back over the moment after it. Left on auto it follows what actually reaches the strip. The two answers beside it are for what that cannot settle: a channel fed by something livemix has no port for, a band you would rather hold still while you re-patch, or traffic you would rather not watch at all.
config-midi-auto = Auto
config-midi-auto-hint = Follow what reaches the strip: a band while something is playing notes into it, and none while nothing is. A bus takes whichever kind is sent to it, so a keyboard routed into a bus of audio brings the band with it and taking the keyboard away again takes the band.
config-midi-on = Always
config-midi-on-hint = Draw one whatever reaches the strip. For a channel played into by something livemix has no port for, and for a band you would rather have stand still than appear and vanish as you change what is routed. Where the strip carries audio too, the band appears beside the level rather than instead of it.
config-midi-off = Never
config-midi-off-hint = Draw none, even while notes are reaching the strip. For a channel where notes are beside the point, or one too narrow to spend the width on. The strip keeps everything else it has; what goes is the band.
config-dcas = DCAs
config-dcas-hint = The DCAs this strip is under. A DCA leaves this fader where it is and scales what passes it, and its mute and solo become this strip's. Press the cross on a row to take this strip back out, and the plus to put it under another one.
config-dca-connect = Connected
config-dca-connect-hint = The strips this DCA is connected to. Click one to take it back out; adding one is done from that strip's own settings.
# The pair the strip's own menu carries, asked of whatever the edit window is
# aimed at: one question per axis of the matrix.
config-routes-in-hint = See what feeds this { $noun }
config-routes-out-hint = See what this { $noun } feeds
config-remove = Remove
config-remove-prompt = Remove?
config-remove-hint = Remove this { $noun } (requires confirmation)
config-remove-cascade = Removing a { $noun } takes its routes and its plugin chain with it.
config-trim-reset = Click to reset to 0 dB
colour-none = No colour to clear
colour-clear = Clear this colour
colour-random = Draw a colour at random
# The button joined to a text field that has a default (`components::TextInput`),
# said for the fields whose default needs no explaining of its own.
input-reset-none = Nothing to give up: this is already at its default
input-reset = Give this up and go back to the default
# The field beside the offered numbers in a `NumberSelect`, for the one that is
# not on the list.
number-custom = Or type one
# What a typed number is read in, said beside the field it is typed into so that
# a number is never entered into a field that does not say what it means. A
# symbol reads the same in every language; a word does not, which is why these
# are messages rather than text in the markup.
unit-db = dB
unit-frames = frames
unit-hz = Hz
unit-seconds = s
unit-units = units

## Plugin chains and the equalizer (strip.rs, plugins.rs, eq.rs)

fx-add-here = Add an effect here
fx-add-title = Add an effect: { $side }
fx-gone = This effect has been removed.
fx-bypass = Bypass
fx-engage = Engage
fx-slot-menu = Effect
fx-remove-prompt = Remove this effect?
fx-remove-cost = { $effect } comes out of the chain for good.
fx-remove = Remove
# The reading beside a slider, which opens as a field when it is clicked.
fx-value-type = Click to type an exact value. Enter takes it, Escape puts it back.
# The press beside an expander's ratio, which takes the slope away and leaves a
# gate. It says the ratio it becomes, because the reading beside it is a ratio.
fx-gate = ∞:1
fx-gate-hint = Gate: shut all the way under the threshold, rather than a slope down to it. The ratio comes back when this is off.
fx-voice-amount = Amount
fx-voice-shift = Shift
fx-voice-carrier = Carrier
fx-voice-drive = Drive
fx-voice-sweep = Sweep
fx-key-tap = Tapped at
fx-key-tap-hint = Where on the source strip this input reads
fx-name = Name
fx-name-hint = What to call this one. It is shown on the strip in place of the short tag, which is what tells two of the same effect apart.
fx-routing = Routing
fx-routing-hint = How many channels this effect runs, every port it has, and how each is wired.
fx-width = Channels
fx-width-hint = How many channels this effect runs. Following the strip is what you want almost always; a count of its own is for an effect that has to work in mono on a stereo channel, or the other way about.
# The answer that follows whatever the strip is, saying what that is right now
# so the choice does not have to be read against the strip's own settings.
fx-width-follow = Follow the strip ({ $channels })
fx-width-mono = Mono
fx-width-stereo = Stereo
# One crossing between the strip and one of this effect's ports, named by the
# two channels it joins.
fx-chain-cross = { $from } into { $to }
fx-chain-map-hint = How the strip and this port are wired, channel by channel. Down the side is what the signal comes from and across the top is what it reaches; these are the same crossings the routing window draws against the chain.
fx-ins = Inputs
fx-ins-hint = What feeds each input, and whether the strip does
fx-outs = Outputs
fx-outs-hint = What each output is producing, and where it goes
fx-out-tap-missing = Port unavailable
eq-highpass = High pass
eq-lowpass = Low pass
eq-band = Band
eq-section-title = { $kind } at { $freq }
eq-handle-engaged = { $section }: drag to move, double-click to bypass
eq-handle-bypassed = { $section }: drag to move, double-click to engage
eq-add-band = Add a band
eq-remove-band = Remove this band

## Window manager (ui/window.rs)

window-mix = Mix
window-rta = RTA
window-routing = Routing
window-tracks = Tracks
toolbar-tracks = Show the recording tracks
tracks-source-none = No tap
toolbar-clear-solo = Clear solo
toolbar-clear-solo-hint = Something is soloed, so this is not the whole mix. Press to take everything out of solo.

# The tracks window: the transport across the top, then a lane per track.
tracks-empty = Nothing is being recorded. Arm a channel on the mixer.
tracks-play = Play
tracks-stop = Stop
tracks-record = Record
tracks-rewind = Back to the start
tracks-cut = Cut the selected take at the playhead
tracks-tool = Tool
tracks-tool-drag = Drag
tracks-tool-drag-hint = Select and move takes
tracks-tool-cut = Cut
tracks-tool-cut-hint = Cut whatever is under the pointer, and put the playhead there
tracks-tool-paint = Paint
tracks-tool-paint-hint = Drag out an empty take to play notes into
tracks-paint-refused = The lane could not take it. Check that there is somewhere to keep recordings.
tracks-remove = Remove the selected take
tracks-remove-track = Remove this track and every take on it
tracks-remove-track-label = Remove
tracks-remove-track-prompt = Remove { $name }?
tracks-remove-track-cascade = { $count ->
        [0] The lane holds no takes, so this is a row going away.
        [one] The take on it goes with it, and the audio with that if nothing else plays it.
       *[other] All { $count } takes on it go with it, and the audio of any that nothing else plays.
    }
tracks-remove-takes-prompt = { $count ->
        [one] Remove this take?
       *[other] Remove { $count } takes?
    }
tracks-remove-takes-cascade = { $count ->
        [0] Every one of them shares its recording with another take, so the audio stays where it is.
        [one] One of them is the only take on its recording, so removing it deletes the audio as well.
       *[other] { $count } of them are the only take on their recording, so removing them deletes that audio as well.
    }
tracks-name = What this track is called. Left empty it is named after whatever it records
tracks-name-reset = Give the name up, so the track is called after whatever it records
tracks-export = Export the selected tracks, rendered whole
tracks-export-takes = Export the selected takes on their own
tracks-raise = Bring the selected takes forward. Where takes overlap, the one in front is the one you hear
tracks-raise-label = Forward
tracks-lower = Send the selected takes back
tracks-lower-label = Back
tracks-arm = Arm this track
# The lane's own two switches, and deliberately not the channel's: muting a
# channel takes what is live on it away with the takes, and the desk's solo
# carries dim and cue with it. Both say "this track" so that the button on a
# lane head cannot be read as the mixer's.
tracks-mute = Silence this track's playback
tracks-solo = Listen to this track alone, silencing the other tracks
tracks-take-mute = Silence this take, so the lane plays what is under it
tracks-add = Add a track
tracks-gain = Playback level
tracks-gain-label = LVL
tracks-tap = Where this track taps
tracks-tap-prompt = Record and play back at

# What a track records off the channel it taps. A channel carries one or the
# other, so only that one can be chosen there; a mix carries both at once, and a
# track on one can take a recording of each. The one that is lit is what would
# be recorded now, so a track set to both on a channel that only has audio shows
# audio.
tracks-capture-prompt = What to record from there
tracks-capture-both = Record the audio and the MIDI, as two takes side by side on this track
tracks-capture-both-label = Both
tracks-capture-audio = Record the audio and leave the MIDI
tracks-capture-audio-label = Audio
tracks-capture-notes = Record the MIDI and leave the audio
tracks-capture-notes-label = MIDI

tracks-move-up = Move this track up
tracks-move-down = Move this track down
tracks-source-missing = Channel unavailable
tracks-take-title = { $track } at { $at }, { $len } long


# The sections of a track's own menu, and of a take's.
# The two directions through a lane, headed as the one pair they are: what it
# records, and what it plays. They were "Records" and "Playback", a verb and a
# noun for two halves of one question.
tracks-menu-tap = Records
tracks-menu-lane = This track
tracks-menu-heard = Heard
tracks-menu-playhead = Playhead
tracks-menu-stack = Stack
tracks-menu-feed = Plays

# Where a lane is heard, as opposed to where it records from. The two are the
# same until you say otherwise, which is what the first of these says.
tracks-feed-tap = Back where it is recorded
tracks-feed-prompt = Which channel this track plays into
tracks-feed-prompt-at = Play back at
tracks-feed-at = Where on that channel it plays in

# A take that cannot be played where its lane is heard, and the two ways out.
tracks-take-mismatch = Recorded with { $take } channels, played into { $name } with { $feed }
tracks-take-rate-mismatch = Recorded at { $take } Hz, and the graph is running at { $graph }. It is drawn but not played: livemix does not resample.
tracks-take-users-hint = { $count ->
        [one] Only this take plays this recording, so removing it removes the audio too.
       *[other] { $count } takes play this recording: a cut leaves two over one file and a copy makes a third. Removing this one leaves the audio, since the others still name it.
    }
tracks-take-copy-path = Copy where this recording is on the machine livemix is running on
tracks-import = Bring a WAV in from somewhere else and put it on this lane at the playhead. Nothing is converted: what the file holds is recorded against it.
tracks-import-label = Import
tracks-take-audio = What the file holds
tracks-fold-refuse = Leave it silent. A take read into the wrong number of channels is not a mix of it: the samples are interleaved, so it comes out garbled and at the wrong speed
tracks-fold-refuse-label = Don't play
tracks-fold-down = Sum the extra channels together, so all of the take is heard through the narrower channel
tracks-fold-down-label = Sum down
tracks-fold-up = Repeat the take across the wider channel, so it is heard on all of it
tracks-fold-up-label = Spread across

# The settings page: where recordings are written.
tracks-title = Tracks
tracks-directory-hint = Where recordings are written.
tracks-directory-hint-detail = Takes are raw 32-bit float WAV at whatever rate the graph is running, one file each, named after the moment they started.
tracks-directory = Directory
tracks-directory-detail = Leave empty to let livemix pick. The button beside the field gives a chosen directory up.
tracks-directory-default = Chosen by livemix
tracks-directory-reset = Give the directory up, so livemix picks one for this machine again
tracks-directory-in-use = In use
tracks-directory-in-use-hint = Where the server actually resolved it to. Only the server can say: an unset directory depends on the machine it is running on.
tracks-directory-none = Unavailable: this machine has no data directory
# The zoom menu, opened by right-clicking the reading that says how much of the
# timeline is on screen. The zoom itself stays continuous — the wheel moves it by
# a proportion per notch — and these are the handful worth being able to *ask*
# for by name, since spinning from a take to a set is a dozen notches.
tracks-zoom = Zoom
tracks-zoom-hint = How much of the timeline is on screen. Scroll over a lane to zoom; right-click for the usual spans.
tracks-zoom-span = Show
tracks-zoom-fit = Everything recorded
tracks-zoom-focus = Zoom around
tracks-zoom-focus-hint = What stays where it is when the timeline is zoomed. Everything else grows or shrinks around it.
tracks-zoom-focus-playhead = The playhead
tracks-zoom-focus-pointer = The pointer
tracks-return-toggle = On stop, go back to where the pass began
tracks-return = Return on stop
tracks-return-hint = Where the playhead goes when you stop. Back to where the pass began is what you want when rehearsing the same passage; leaving it where it stopped is what you want when you are stopping in order to find a moment.
toolbar-dsp-window = Show how the audio is doing: cycle times, what has been dropped, and what caused it
toolbar-inspector = Show what the graph publishes: every node, its ports, and their properties
toolbar-raw = Show what livemix has actually stored, key by key
toolbar-logs = Show what the server has been logging, as it logs it
toolbar-keyboard = Open a keyboard you can play, which the desk hears as an instrument
toolbar-midi = Show every MIDI mapping: which knob moves which control
toolbar-midi-monitor = Show what the controllers are actually sending, as they send it
toolbar-controllers = Set up the controllers this desk answers to
# The mapping window. What a row says, and the two fields it lets you correct.
midi-add-hint = Build a mapping by hand, for a control that is awkward to right-click or a knob that is not to hand. It moves nothing until it is told what to move.
midi-mappings-empty = Nothing is mapped yet. Right-click a control and choose MIDI learn, then move the knob you want it on.
# A person's channel numbers start at one. Livemix's start at zero, because that
# is what is on the wire; this is the one place the two are reconciled, and it is
# reconciled towards the manual on somebody's desk.
# The same, for a row standing under a heading that has already named the
# controller.
# The heading over a run of mappings whose controller this desk no longer holds.
midi-filtered = Showing only
midi-group-gone = No controller
midi-reads-controller = controller { $number } on channel { $channel }
midi-reads-note = note { $number } on channel { $channel }
# What a mapping listens for, set by hand. Learning needs the device to hand;
# this is for a manual, or for fixing one that answers to the wrong thing.
midi-trigger-note = Note
midi-trigger-controller = Control change
midi-trigger-note-hint = Whether this listens for a key being played or for a control being moved. It decides what the field beside it asks for, since the same seven bits are a pitch under one and a control number under the other.
midi-trigger-channel-hint = The MIDI channel to listen on, counted from one the way a controller's manual counts them.
midi-trigger-number-hint = The control number this listens for.
midi-trigger-note-number-hint = Which note this listens for, by name. Middle C is C4 here, which is what the MIDI specification calls it; a good deal of hardware calls the same note C3, so a number read off a manual may sit an octave away. Press a key on the controller and it lights up in the list.

midi-mode = How the message is read
midi-mode-absolute = Position
midi-mode-relative-twos = Encoder (two's complement)
midi-mode-relative-signed = Encoder (sign and magnitude)
midi-mode-relative-offset = Encoder (offset by 64)
midi-mode-toggle = Toggle
midi-mode-momentary = Momentary

# What each mode does, on hover. The labels name the encoding, which is what a
# manufacturer calls it and not what a person can see: somebody mapping a knob
# knows which knob it is, not which of three ways its maker spells a step. So
# these say what to look for and how to tell the three encoder dialects apart.
midi-mode-absolute-hint = The value the control sends is the value the mix takes. Right for anything with a fixed travel, which is most faders and most knobs.
midi-mode-toggle-hint = A press flips the control over and a release does nothing, so one press is one change. Right for a button that springs back.
midi-mode-momentary-hint = The control is on while the button is held down and off the moment it is let go.
midi-mode-relative-twos-hint = For a knob that turns forever. Turning up counts from 1 and turning down counts back from 127, so a turn down sends the highest numbers. Try this first, and if a slow turn down races the value to the bottom then it is sign and magnitude instead.
midi-mode-relative-signed-hint = For a knob that turns forever. Turning up counts from 1 and turning down counts from 65, so both directions send small numbers and only the half tells them apart.
midi-mode-relative-offset-hint = For a knob that turns forever. It rests at 64 and sends above that turning up and below it turning down, so a still knob sends the middle of the range.
# Only offered where the control has a travel to catch up across. Both of these
# are answers to the same question: the controller and the mix disagree about where
# the control is, and something has to give.
midi-takeover = Takeover
midi-takeover-hint = What happens when the fader on the controller and the level in the mix disagree, which they do the moment a mapping is made or a mix is loaded.
midi-takeover-now = Take over now, so the mix jumps to where the fader is
midi-takeover-pickup = Wait to catch up, so the fader does nothing until it passes the mix
midi-takeover-scale = Close the gap, so the two move together until they meet
midi-clear = Clear
midi-clear-hint = Forget this mapping. The control stays where it is; nothing on the controller moves it any more.
midi-clear-prompt = Forget this mapping?
midi-clear-cost-of = Nothing on the controller moves { $control } after this, and the mapping comes back only by learning it again.
midi-clear-action = Forget it
# The same cost said without naming the control, for the window that is already
# headed by it.
midi-clear-cost = Nothing on the controller moves this control after this, and the mapping comes back only by learning it again.
# The switch on a mapping's row. A mapping fighting another one is a thing to
# try rather than a thing to commit to by deleting the work it took to make.
midi-enabled-hint = Whether this mapping answers at all. A mapping switched off is kept and stops moving anything.
# The press that opens one mapping's own form.
midi-configure-hint = Open this mapping's settings.
# Shown on a row whose mapping reaches only part of its control's travel. The
# two numbers are on the control's own scale, which is what the strip under the
# control is drawn against.
midi-narrowed = { $low } to { $high }
midi-narrowed-hint = This mapping reaches only part of the control's travel. The blue strip on the control itself is the same range, and can be scrolled to change it.
midi-orphaned = { $count } mappings to a device that is no longer here ({ $device })
midi-orphaned-hint = Some mappings name a device this desk no longer has.
midi-orphaned-hint-detail = These were made before removing a device kept its row, so the record of which hardware they meant is gone and the desk cannot work it out. Point each group at the device it used to be and they work again. This cannot happen to new mappings: removing a device now keeps it, and restoring one brings its mappings back with it.
midi-reattach = Point these at
# One question asked both ways round, so it is worded both ways round: the same
# verb every route in livemix is described with, ends swapped.
window-routing-port = Routing: { $direction } { $name }
window-routing-bus = Routing: { $name }
window-routing-effect = Routing: { $kind } on { $host }
window-settings = Settings
window-config = Edit
window-config-target = Edit: { $name }
window-dsp = DSP health
window-inspector = Inspector
window-inspector-open = Show what the graph publishes
window-rules = Rules
window-rules-port = Rules: { $name }
window-rules-link = Rule: { $name }
window-rules-device = Rules reaching: { $name }
window-routing-open = Show what this effect is wired to
window-raw = Stored settings
window-raw-of = Stored: { $name }
window-raw-session = this session
window-raw-plugin = { $kind } on { $host }
window-raw-take = take { $id }
window-raw-recording = recording { $id }
window-raw-open = Show what is actually stored
window-logs = Log
window-keyboard = Keyboard
window-midi = Mappings
window-midi-mapping = MIDI mapping
window-midi-monitor = Traffic
window-controllers = Controllers
controllers-local = On this desk
controllers-local-hint = Add a controller, name it, and join MIDI ports to its two sides. A controller can be set up before its hardware is plugged in, since it is named rather than found.
controllers-remote = Shared by other machines
controllers-remote-hint = A controller another machine is sharing, taken up here. It works exactly as one of your own from that point on, and it cannot be given local ports because what feeds it arrives over the link.
controllers-add-hint = Make a controller. It starts empty, so you can name it before joining any ports to it.
controllers-none = No controllers yet.
controllers-none-remote = No machine you are joined to is sharing one.
# The row's own name, which is a press rather than a field: a controller is
# renamed where everything else about it is set, and named here only to be
# picked out and gone to.
controllers-narrow-hint = Show this controller on its own. Press again to show all of them.
controllers-color = The colour this controller is drawn in, wherever it is named
# The menu a controller opens wherever it is named: the controllers page, the
# mappings window's group headings, and the traffic window's list and log. Four
# ways in and nothing else: every row is somewhere to go, and what changes a
# controller is changed there. Named for where each one lands, since the
# controller is already the subject of the menu and saying so again in every
# row says nothing.
controller-menu-controllers = In Controllers
controller-menu-config = Settings
controller-menu-mappings = In Mappings
controller-menu-traffic = In Traffic
controller-menu-open = Open this controller's menu
controllers-share-hint = Let livemix on other machines listen to this controller. They take it up themselves and it arrives with its name still on it, so it can be mapped over there exactly as it is here.
controllers-mappings-hint = Show what answers to this controller, in the Mappings window.
controllers-config-hint = Open this controller's settings, where each of them is named
# The two presses that open the matrix with one of a controller's ports already
# pinned, so the only thing left to pick is the device on the other axis. Named
# for what the reader is setting, not for which way the desk hears it.
controllers-set-control-device = Set control device
controllers-set-feedback-device = Set feedback device
controllers-remove-hint = Unmake this controller and its ports
controllers-remove = Remove
controllers-remove-prompt = Remove this controller?
controllers-remove-cost = Its ports go with it, and { $mappings } mappings learned against it are left naming a controller that is not there. They are offered a new one in the mappings window.
controllers-reorder-hint = Drag to put this controller somewhere else in the list
controllers-feedback-on = Feedback is enabled on this controller, giving it an output port
controllers-feedback-off = Feedback is disabled on this controller
controllers-from = From { $machine }
controllers-listen-hint = Take this controller up. It joins the list above with its name still on it, so it can be mapped here exactly as if it were plugged in.
controllers-drive-hint = Also tell this controller where the controls it drives actually are, so its motorised faders follow this mix. Only one machine can, because two mixes feeding one controller make its faders fight.
controllers-drive-taken = Another machine is driving this controller. Only one can.
window-session = Session
window-session-target = Session: { $name }
window-fx-plugin = { $kind }: { $name }
window-fx-plugin-gone = Effect
window-clear-filter = Show everything
window-dock = Dock
window-float = Pop out
window-maximize = Fill the workspace
window-restore = Put it back where it was
window-restore-layout = Put this window back where it opens
window-close = Close
window-resize-dock = Resize dock
# The divider between two boxes down one side of the workspace. What it moves is
# the seam the two of them share, so it is described as dividing rather than as
# resizing either one.
window-resize-stack = Drag to divide the dock between these panels

## Routing and graph windows (routing.rs, graph_links.rs)

# The section over the matrix holding the switches for both axes. It names what
# the switches under it do; which axis each group of them narrows is said by the
# group, in the same two words the grid heads its axes with.

# The two corners of the routing matrix, which is one rectangle holding every
# source against every destination: what runs down the side, and what runs
# across the top. They head the axes on the grid, and name the two groups of
# filters over it.
matrix-from = From
matrix-to = To
# The press on a run's name that opens it out into its channels. Collapsed, a
# tick routes the whole thing the obvious way.
routing-open = Route each channel of this on its own
routing-close = Route this as one thing again
# And the same press with nothing behind it, which the patchbay draws greyed
# rather than leaving out: a mono channel, or a device publishing one port, is
# already the whole of what a row stands for.
routing-open-none = Nothing to open: this is one channel on its own
# And the press beside it that reveals the effects running on that channel,
# which are drawn as the strip's own effects rail draws them.
routing-show-fx = Show the effects on this channel
routing-hide-fx = Hide the effects on this channel
# A crosspoint where there is no route to be made. The first is the general
# case; the other two are the two the model refuses outright.
routing-void = No route joins these. An input feeds a bus, an output or a detector; a bus and an effect's output reach an output port.
routing-void-signal = One of these carries audio and the other carries MIDI. There is nothing that turns a note into a block of samples, so they do not join.
# One mark with one meaning: nothing will ever arrive on this mapping. The
# three reasons differ; what to do about them does not.
midi-deaf-gone = The controller this listens to has been removed, so nothing will ever arrive here. Open the controllers to make one, then re-attach these below.
midi-deaf-unjoined = This controller is joined to no MIDI input, so nothing will ever arrive here. Open the controllers to join one.
midi-deaf-protocol = This controller has no connection left that speaks the protocol this mapping is written in, so nothing will ever arrive here. Open the controllers to join one.
midi-monitor-clear-state-hint = Forget where this controller's controls are. Every message it sent stays in the log, which is a different question and used to be cleared with it.
# The Mackie Control vocabulary, named for a person. The controller's own names
# rather than tidier ones: whoever is reading this has the controller in front
# of them, and a key called something livemix invented is one they cannot find.
# Sixty-six of them, so they are offered by the block of the controller they are
# on; see midi-mcu-group-*.
midi-mcu-fader = Fader
midi-mcu-vpot = V-pot
midi-mcu-jog = Jog wheel
midi-mcu-rec-arm = Record arm
midi-mcu-solo = Solo
midi-mcu-mute = Mute
midi-mcu-select = Select
midi-mcu-vpot-press = V-pot press
midi-mcu-assign-track = Assign track
midi-mcu-assign-send = Assign send
midi-mcu-assign-pan = Assign pan
midi-mcu-assign-plugin = Assign plug-in
midi-mcu-assign-eq = Assign EQ
midi-mcu-assign-instrument = Assign instrument
midi-mcu-bank-left = Bank left
midi-mcu-bank-right = Bank right
midi-mcu-channel-left = Channel left
midi-mcu-channel-right = Channel right
midi-mcu-flip = Flip
midi-mcu-global-view = Global view
midi-mcu-name-value = Name/Value
midi-mcu-smpte-beats = SMPTE/Beats
midi-mcu-function = Function key
midi-mcu-view-midi = View MIDI tracks
midi-mcu-view-inputs = View inputs
midi-mcu-view-audio = View audio tracks
midi-mcu-view-instrument = View instruments
midi-mcu-view-aux = View auxes
midi-mcu-view-busses = View busses
midi-mcu-view-outputs = View outputs
midi-mcu-view-user = View user
midi-mcu-shift = Shift
midi-mcu-option = Option
midi-mcu-control = Control
midi-mcu-alt = Alt
midi-mcu-read-off = Automation read/off
midi-mcu-write = Automation write
midi-mcu-trim = Automation trim
midi-mcu-touch = Automation touch
midi-mcu-latch = Automation latch
midi-mcu-group = Group
midi-mcu-save = Save
midi-mcu-undo = Undo
midi-mcu-cancel = Cancel
midi-mcu-enter = Enter
midi-mcu-marker = Marker
midi-mcu-nudge = Nudge
midi-mcu-cycle = Cycle
midi-mcu-drop = Drop
midi-mcu-replace = Replace
midi-mcu-click = Click
midi-mcu-solo-all = Global solo
midi-mcu-rewind = Rewind
midi-mcu-fast-forward = Fast forward
midi-mcu-stop = Stop
midi-mcu-play = Play
midi-mcu-record = Record
midi-mcu-up = Cursor up
midi-mcu-down = Cursor down
midi-mcu-left = Cursor left
midi-mcu-right = Cursor right
midi-mcu-zoom = Zoom
midi-mcu-scrub = Scrub
midi-mcu-user-switch-a = User switch A
midi-mcu-user-switch-b = User switch B
midi-mcu-fader-touch = Fader touch
# The blocks the controller is divided into, which is how sixty-six controls are
# offered as something somebody can read down.
midi-mcu-group-strip = Strip
midi-mcu-group-assign = Assignment
midi-mcu-group-bank = Fader banks
midi-mcu-group-view = Global view
midi-mcu-group-display = Display
midi-mcu-group-function = Function keys
midi-mcu-group-modifier = Modifiers
midi-mcu-group-automation = Automation
midi-mcu-group-utility = Utilities
midi-mcu-group-transport = Transport
midi-mcu-group-navigation = Navigation
midi-mcu-strip = { $kind } { $strip }
midi-mcu-master = Master { $kind }
midi-mcu-master-strip = Master
# Which of the two vocabularies a mapping listens in. A mapping learned from an
# MCU controller used to be stuck in MCU, the form having no way to say otherwise.
# The address field, which completes and says when what is typed names nothing.
# The picker beside the address field, which walks the address a component at a
# time: which strip, then which of its controls.
address-field-pick = Pick a control
address-field-strip = Which strip
address-field-control = Which control
address-field-hint = The control this moves. Type or paste an address, or pick one from the list; an address that names nothing on this desk is marked.
midi-trigger-mode = Protocol
# What a connection or a trigger speaks. Shared by the controllers page and
# the mapping form, so one protocol is spelled one way.
midi-protocol-raw = Raw MIDI
midi-protocol-mcu = MCU Message
midi-trigger-mode-hint = Whether this mapping listens for a named MCU control or for a raw MIDI message. Both are remembered, so switching between them and back loses nothing.
midi-trigger-mcu-group = Block
midi-trigger-mcu-group-hint = Which part of the controller this listens to: the strips, the transport, or the keys beside them.
midi-trigger-mcu-kind = MCU control
midi-trigger-mcu-kind-hint = Which control on that part of the controller. Named rather than numbered, because on an MCU controller the assignment is the protocol's.
midi-trigger-mcu-strip = Which strip it is on
routing-add = What goes here
routing-add-input = Input
routing-add-output = Output
routing-add-midi = MIDI
routing-add-bus = Bus
routing-add-midi-bus = MIDI bus
# A crosspoint between a port and a controller, which is a connection rather than a
# route: what it holds is which protocol the controller reads that port as.
routing-void-control = One of these is a control port. What arrives on one moves mappings rather than being mixed, so there is no route to make here.
# The crossings the machine takes no part in. A device is not a channel of this
# desk, so what is refused is the pairing rather than the route: there is no
# route here to be refused.
routing-void-devices = Both of these are out in the graph. livemix wires what the machine publishes to its own ports, and two of the machine's own ports are wired to each other somewhere else.
routing-void-device = Only one of livemix's own ports meets the machine. A bus, a detector and an effect's output are all inside this desk, and what leaves it does so through a port.
routing-void-capture = This is an output of livemix, so nothing arrives on it. What the machine publishes is captured on an input.
routing-void-playback = This is an input of livemix, so nothing leaves by it. What this desk sends to the machine leaves through an output.
routing-void-side = A port is a source on one side of this matrix and a destination on the other, and this is the side it does not route from.
routing-void-key = This detector already reads this strip: that is what it hears when nothing is keyed into it.
routing-void-tap = An effect cannot deliver into the port it runs on, which would be a feedback path.
# A bus takes its sources part-way through the cycle, and only the input
# channels have been read by then.
routing-void-tap-bus = Only an effect on an input channel can feed a bus. A bus is mixed after the input channels are read and before everything else, so an effect anywhere later would not reach it.
routing-only-effect = Only this effect
routing-line-config = Settings
# On this desk's own port, the rules written on it. On a device, every rule that
# catches it, which may be written on any number of ports.
routing-line-rules = Rules on this port
routing-line-rules-device = Rules on device
routing-watch-midi-on = Watch this device in the MIDI monitor
routing-watch-midi-off = Stop watching this device in the MIDI monitor
routing-line-inspect = Inspect device
routing-line-remove = Remove
# Asked before a line is unmade, which cannot be pressed again to undo.
routing-line-remove-prompt = Remove `{ $name }`?
routing-line-remove-cost = Every route it carries goes with it, and it cannot be brought back.
# A bus stands on both axes, so unmaking one takes a row and a column.
routing-line-remove-bus-cost = Every route it carries goes with it, on both axes, and it cannot be brought back.
# The one kind on the bar that is not this desk: what the machine publishes,
# which is where a signal enters livemix and where it leaves. Two words rather
# than one, because a device is a source on the way in and a destination on the
# way out and the axis is what says which.
routing-show-sources = Devices feeding this desk
routing-show-sinks = Devices this desk feeds
routing-show-inputs = Inputs
routing-show-outputs = Outputs
routing-show-control = Controls
routing-show-feedback = Feedbacks
routing-show-buses = Buses
# What the same switch is *written* as. It stands in the corner of the matrix,
# in the block of channel names and no wider: a filter that pushes the names
# apart has damaged the drawing it belongs to. So the word above is the hover
# and the glyph is what says which kind; this is the label read beside it, cut
# to what fits a column of names.
routing-show-inputs-short = In
routing-show-outputs-short = Out
routing-show-control-short = Ctrl
routing-show-feedback-short = Fbk
routing-show-buses-short = Bus
# The same abbreviation on both sides: unlike a port, a device does not change
# what it is depending on which way the signal runs through it.
routing-show-devices-short = Dev
# What stands on a column switch the rows have emptied. The columns are derived
# from what the rows are showing, so a selection can leave a kind with no crossing
# it could make -- and the switch is disabled saying this rather than vanishing,
# since a bar that changes shape under the hand is harder to read than one with a
# dead control on it.
routing-unreachable = Nothing the rows are showing can reach these
# Who made the thing, which is a third question after what kind of thing it is
# and what it carries. Everything livemix provides is one side of this: the desk
# itself, and the instruments the program supplies. Anything the machine offers
# from outside -- a keyboard on a cable, another program's ports, another
# machine's -- is the other.
routing-show-internal = This desk and the instruments livemix supplies
routing-show-external = Devices that come from outside livemix
routing-show-internal-short = Int
routing-show-external-short = Ext
# What stands on a kind switch that is on but has nothing left to show, because
# everything of that kind is livemix's own and the side is set to hide it. The
# switch keeps its setting so that turning the origin back on brings back exactly
# what was there.
routing-origin-hidden = Hidden while this side is not showing what livemix supplies
# What one effect is called where it is named away from the channel it runs on,
# which is the menu alone: on an axis the head above it already says the strip.
routing-effect = { $kind } on { $host }
routing-in-chain = In the chain
routing-in-chain-hint = Whether the strip runs through this port. An input in the chain is fed by the strip; an output in the chain is what the strip carries on with, and where more than one is, they are added together. A port out of the chain is wired here instead.
# The chain itself, standing on an axis of the matrix so that a port can be
# joined to it the way it is joined to anything else. It carries whatever the
# strip carries, so it is as wide as the strip is.
routing-chain = In chain
routing-void-chain = The chain of a strip only reaches the effects standing in that strip. It is the signal running through them, not somewhere to send anything.
# The way from a row of the patchbay to what the device behind it actually says
# about itself. It opens the inspector already narrowed to that device, by a
# rule naming it, which is the rule a link to it would be made of.
# The external side of the patchbay, filtered. A desk with a sequencer bridge on
# it grows a row per endpoint per device, and somebody wiring audio should not
# have to read past a keyboard's aliases to reach an interface.
graph-signals-audio = Audio
graph-signals-midi = MIDI
# Beside the glyph on the switch itself; see `routing-show-inputs-short`. MIDI is
# already as short as it goes, so it is written out.
graph-signals-audio-short = Audio
graph-signals-midi-short = MIDI

graph-inspect = What this device publishes, and a rule that names it

## Link rules (rules.rs)

rules-add-hint = Add a rule to this channel. It starts matching nothing until you write one.
rules-none = Nothing is wired to this channel.
rules-channel-absent = Not on the port right now. These rules are kept for when it comes back.
rules-no-port = This port is gone. Pick another from a links window.
rules-narrowed-none = No rules match this. Clear the filter above to see them all.
rules-empty = Write a rule, for example: node.name = "Scarlett 2i2" and port.name ~ "^capture_"
rules-enabled-hint = Whether this rule is wired. Turned off, the rule is kept but nothing is connected.
rules-disabled = Turned off, so nothing here is connected.
rules-reapply-hint = Wire this rule again. Takes down every link it made and asks for them afresh, which is what to press when a rule reaches a port below and the patchbay shows no link for it.
rules-remove-hint = Remove this rule, and every link it made
rules-matches = Matches now ({ $count })
rules-matches-hint = The ports this rule reaches in the graph as it stands, worked out here exactly as the server works it out, with everything each of them publishes. Press the + beside a property to narrow the rule by it. A rule can name something that is not plugged in, which is the point of writing one: an empty list is not necessarily a mistake.
rules-matches-none = Nothing in the graph matches this right now.
rules-direction-input = Input: wired from graph outputs
rules-direction-output = Output: wired to graph inputs
rules-filter-port = Show only this port's rules
rules-showing-port = Rules on
rules-showing-device = Rules reaching
rules-showing-link = One rule on

## Graph inspector (inspector.rs)

inspector-hint = Every node livemix can see, the ports on it, and what each says about itself.
inspector-hint-detail = These are the properties a rule can name.
inspector-empty = Nothing is in the graph yet.
inspector-open-hint = Open to see what this publishes
inspector-properties = Properties
inspector-ports = Ports
inspector-no-ports = No audio ports.
inspector-add-condition = Narrow the rule by this property
inspector-whole-hint = Show this in the inspector, with everything around it
inspector-node-aside = id { $id }, { $ports } ports
inspector-port-aside = id { $id }, { $direction }

inspector-filter = Matching
inspector-filter-hint = Write a rule and the list narrows to what it catches, worked out here exactly as the server works it out. It is the same rule a link is made of, so what you try out is what would be stored.
inspector-filter-placeholder = node.name = "Scarlett 2i2"
inspector-filter-none = Nothing in the graph matches this rule.
# Giving that rule to a channel, which is what keeping one means: the rule is
# tried out here and lives on a channel, so the press that moves it there is
# joined to the field it was written in.
inspector-wire = Wire this rule to a channel
inspector-wire-prompt = Which channel this rule wires into
inspector-wire-hint = The channel picked here gets this rule, exactly as if it had been written in the rules window. Whatever the rule catches is connected to that channel, and stays connected as devices come and go.
inspector-wire-side = Which side of { $name }
inspector-wire-back = Back to the channels

inspector-bookkeeping = Identifiers
inspector-bookkeeping-hint = The properties that say which object this is to the audio server rather than anything about what it is: object.serial, object.path, factory.id, client.id, node.id and port.id. Every one of them is on a node and on each of its ports, so they push what actually tells two ports apart down under four lines that are the same everywhere. A rule can still be written against them, which is why they are hidden rather than gone.

## Expandable sections (expander.rs)

expander-open = Show the detail behind this
expander-close = Put the detail away

## Server log (logs.rs)

logs-empty = Nothing at this level, and nothing matching the search.
logs-count = Showing { $shown } of { $kept } lines
logs-missed = { $missed } earlier lines are no longer kept here. They are in the files.
logs-level = Level
logs-level-hint = How much the server writes down, and how much of it is shown. Each level also takes everything more serious than itself, so Error is only what went wrong and Trace is everything there is. It takes effect at once, it is remembered, and it is the machine's rather than this window's: everybody watching this server sees the same log. Turning it down does not unsay lines already written, so they stop being shown and come back if you turn it up again.
logs-level-cost = Below Info the audio thread writes lines too, which can cost the mixer cycles.
logs-level-cost-detail = Writing a line allocates and takes a lock, and those are the two things an audio thread must not do if it is to make every deadline. At Info and above it never reaches that code at all, which is why a normal run pays nothing for any of this. Debug and Trace are worth it while you are chasing a fault and worth turning back down afterwards, especially on a machine that is playing to an audience.
logs-level-error = Error
logs-level-warn = Warning
logs-level-info = Info
logs-level-debug = Debug
logs-level-trace = Trace
logs-search = Search
logs-search-hint = Only the lines holding this, in the message or in the part of livemix that wrote it
logs-follow = Follow
logs-follow-hint = Stay at the foot of the log as lines arrive. Scrolling away stops it; scrolling back to the bottom starts it again.
logs-folder = Open folder
logs-folder-hint = Show the log files in a file browser, on the machine the server is running on

## The Traffic window (midi_monitor.rs)
##
## Two halves: what every source is doing now, and every message it has sent.

# The device list at the head of the traffic window. What is *there*, as
# against the traffic below it, which is what has *arrived*.
# The one control for naming a device, used by the settings page and by the
# traffic window. A press that opens a menu rather than a run of rows with a
# button on each: the list is as long as the machine has hardware.
midi-add-device = Add device
midi-add-device-hint = Name a device this machine is offering, and the rule that reaches it is written here.
midi-add-device-none = Everything this machine offers is already named here. A device that is not listed can still be reached by writing the rule yourself.
# The two headings the list is separated under, drawn only when there is
# something on both sides of the line: a machine with nothing but hardware to
# offer reads better as one list than as one list under a heading.
midi-add-device-own = Provided by livemix
midi-add-device-hardware = Hardware

# What this window is listening to, which is now two things: the ports
# controllers own, and the channels somebody attached from a strip.
midi-devices-title = Listening to
midi-devices-none = Nothing to listen to yet. Join a MIDI input to a controller, or watch a MIDI channel from its strip.
midi-devices-detach-hint = Stop watching this channel
midi-devices-listening = Listening
midi-devices-unplugged = Not plugged in
midi-devices-linked = Fed from another machine over a link

midi-monitor-no-controls = Heard from, but nothing that names a control.
midi-monitor-empty = No events from controller.
midi-monitor-empty-all = No events.
midi-monitor-count = Showing { $shown } of { $kept } events
midi-monitor-missed = { $missed } earlier messages are no longer kept.
midi-monitor-source-count = { $count } messages
midi-monitor-only-hint = Filter on this controller. Press again to clear.
midi-monitor-clear = Clear log
midi-monitor-clear-hint = Clear all events from the log.
midi-monitor-all = All controllers
midi-monitor-all-hint = Stop narrowing the list to one controller
# On a log line, naming what the desk did with the message.
midi-answered-hint = This message moved this control. Press to open the mapping.
midi-answered-off-hint = This mapping listens for this message and is switched off, so nothing moved. Press to open it.
midi-monitor-logging = Logging
midi-monitor-logging-hint = Whether the desk writes down what crosses its control ports at all. Switched off, this window stays empty and nothing is kept, on this machine and in every window watching it. Follow beside it is a different question: that one only stops the list scrolling.
midi-monitor-follow = Follow
midi-monitor-follow-hint = Stay at the foot of the list as messages arrive. Scrolling away stops it; scrolling back to the bottom starts it again.
midi-monitor-system = System message { $status }
midi-monitor-unreadable = Not MIDI 1.0
midi-monitor-raw = Raw MIDI
midi-monitor-raw-hint = Read every message as plain MIDI, even from a controller that speaks Mackie Control. What arrived is unchanged either way, and the bytes are shown either way.

# How one control is named: the channel as a person's manual counts it, then
# what the control is.
midi-control-controller = Ch { $channel }, CC { $number }
midi-control-note = Ch { $channel }, Note { $number }
midi-control-aftertouch = Ch { $channel }, Touch { $number }
midi-control-pressure = Ch { $channel }, Pressure
midi-control-bend = Ch { $channel }, Bend
midi-control-program = Ch { $channel }, Program

## Patchbay toggles (toggle.rs)

toggle-by-rule = Connected by a rule that names other ports too. Open the rules to change it.
toggle-unadopted = Connected by something other than livemix, so it will not be put back once this device goes. Click to write the rule that makes it livemix's.
toggle-connected = Connected: click to disconnect
toggle-disconnected = Not connected: click to connect

## Toolbar / shared

toolbar-error = Error
dismiss = Dismiss
confirm-hint = This cannot be pressed again to undo it. Press anywhere else to leave it alone.
settings-reset-hint = Double-click to restore the default

# What some audio is, wherever it is shown: a take's file, and the signal a lane
# records. One set of names, because they are one set of facts.
format-rate = Rate
format-rate-value = { $rate } Hz
format-channels = Channels
format-samples = Samples
format-float32 = 32-bit float
format-int16 = 16-bit int
format-int24 = 24-bit int
format-int32 = 32-bit int

# The two states of every on/off setting, wherever one is drawn. One pair rather
# than a pair per page: what "on" means is the row's own label and its hint, and
# a setting that spelled its two states out in sentences was a page read as
# prose.
settings-on = On
settings-off = Off

## Errors (error.rs Message)

err-websocket = WebSocket Error
err-missing-window = Missing window
err-reading-viewport = Reading viewport
err-positioning-menu = Positioning menu
err-decoding-state = Decoding state update
err-decoding-samples = Decoding output samples
err-updating-plugins = Updating plugin chain
err-updating-config = Updating channel configuration
err-updating-mix = Updating mix state
err-updating-port = Updating port
err-updating-bus = Updating bus
err-updating-routing = Updating routing
err-updating-graph-links = Updating graph links
err-saving-layout = Saving mixer layout
err-updating-session = Updating session
err-forcing-quantum = Setting the graph quantum
err-importing = Importing a take
err-painting = Drawing a take
err-reading-logs = Reading the log
err-reading-retired = Reading the set-aside takes
err-playing-note = Playing a note
err-reading-midi = Reading MIDI traffic
tracks-snap = Land on the playhead, on takes, and on the grid
tracks-grid = Grid
tracks-grid-none-hint = Nothing to land on but the playhead and other takes
tracks-grid-off = No grid
tracks-grid-seconds = Clock time
# The one button the spacings are behind, and what it is called when nothing has
# been chosen. It reads the spacing in force — `250ms`, `1s` — and a spacing is a
# number with a unit on it, which is the same in every language, so what is
# translated is only the question.
tracks-grid-spacing = Every
tracks-grid-spacing-hint = How far apart the lines are. The stops are the ones worth reaching for; anything else is typed into the field under them, and three quarters of a second is an ordinary thing to place against.
# The field under the stops, which is a tooltip now rather than a label: it
# stands in the menu the stops are in, under a heading that already asks the
# question, and the field says the unit beside itself.
tracks-grid-custom = Any other interval
tracks-grid-beats = Beats
tracks-tempo-use = Use a tempo
tracks-tempo-bpm = Tempo
tracks-tempo-meter = Time signature
tracks-take-menu = This take
tracks-playhead-to-start = Put the playhead where this take begins
tracks-playhead-to-start-label = Start
tracks-playhead-to-end = Put the playhead where this take ends
tracks-playhead-to-end-label = End
transport-clock-hint = Where the playhead is. Click to type a time and go there, or right-click for what a take lands on.
# The same position said in bars and beats, beside the clock and only while the
# grid is musical. Counted from one, because that is how music is counted: the
# downbeat of the first bar is *one one*.
transport-bars-hint = Where the playhead is, in bars and beats. Right-click for the tempo and what a take lands on.
tracks-source-prompt = Which channel this track records
tracks-source-inputs = Inputs
tracks-source-outputs = Outputs
tracks-source-buses = Buses

# The introduction livemix puts up the first time it is opened, and the notes it
# puts up when it has grown something worth pointing at. The section's own title
# is the heading; these say what kind of thing is being read.
help-heading = Getting started
help-hint-heading = What's new
help-reference-heading = Manual
help-page = Page
help-done = Don't show this again
help-later = Close
help-back = The page before this one
help-next = The next page
help-search = Search
help-search-hint = Search every page of the manual. Enter goes to the next occurrence.
help-search-clear = Clear the search
help-previous = The occurrence before this one
help-forward = The next occurrence

window-close-others = Close the others

## Set-aside takes (settings.rs)

retired-title = Removed takes
retired-hint = Recordings livemix has set aside, and what set each one aside.
retired-hint-detail = livemix never deletes a take's audio. When it finds a recording that nothing on any lane and no step of the edit history names any more, it moves the audio here and writes down what took it and when, so that a take going missing is something you can read about afterwards instead of something you have to make happen again. Nothing here is removed until you say so, and putting one back gives it a lane of its own to sit on so you can hear it and move it where it belongs.
retired-directory = Kept in
retired-none = Nothing has been set aside.
retired-pass-startup = At startup
retired-pass-after-recording = After recording
retired-pass-forgotten = Too old to undo
retired-when-unknown = Unknown
retired-restore-action = Put back on a new lane
retired-remove-action = Remove from disk
retired-remove-prompt = Remove `{ $name }` from disk?
retired-remove-cost = The audio is deleted for good and cannot be brought back.
retired-remove-all-action = Remove all from disk
retired-remove-all-prompt = Remove all { $count } set-aside takes from disk?

# One mapping's own window: the form the row is too narrow to hold.
tracks-fade-in = Fade in
tracks-fade-out = Fade out
tracks-fade-reset = Remove this fade
tracks-fade-shape = How it travels
midi-config-learn = Learn
midi-config-learn-hint = Wait for the next thing a controller sends and write it into this mapping. Only what it listens for changes; the control it moves, how it reads the value and how far it reaches are left as they are. Press again to stop waiting.
midi-config-learn-press = Listen
midi-config-learn-waiting = Waiting
midi-config-control = Control
midi-config-enabled = Enabled
midi-config-address = Address
midi-config-show-hint = Open the window this control is in.
midi-config-missing = Nothing on this desk answers to that address any more. The mapping is kept, since the thing it named may come back.
midi-config-gone = This mapping has been forgotten.
midi-config-listens = Listens to
midi-config-controller = Controller
midi-config-kind = Message
midi-config-channel = Channel
midi-config-number = Number
midi-config-note = Note
midi-config-reading = Read as
# How much of the control's travel the mapping reaches. The numbers are on the
# control's own scale rather than on the controller's, because that is the scale
# the strip under the control is drawn against.
midi-config-range = Reaches
midi-config-range-low = From
midi-config-range-high = To
midi-config-range-low-hint = Where the bottom of the hardware puts this control.
midi-config-range-high-hint = Where the top of the hardware puts this control.
midi-config-range-whole = Use the whole travel
midi-config-invert = Inverted
midi-config-invert-hint = The two ends the other way round, so the control closes as the hardware opens.

# What a strip is built out of. Every part of a strip is one of these, and a
# layout puts them in rows and columns; the name band is not on the list,
# because a right-click on it is how the strip's own menu is reached and a
# strip that had put it away would have no way back.
strip-widget-link = Group assignment
strip-widget-taps = Tap points
strip-widget-chain = Effects
strip-widget-switches = Mute and solo
strip-widget-arm = Record arm
strip-widget-polarity = Polarity
strip-widget-trim = Trim
strip-widget-balance = Balance
strip-widget-fader = Fader
strip-widget-analyze = Analyzer
# The editor itself. A row is a line across the strip and a column is a place in
# that line; a cell holding nothing keeps the space, so the parts either side of
# it stay where they were put.
strip-layout-cell = What stands here
strip-layout-nothing = Nothing
strip-layout-empty = Nothing is on this strip yet. Add a row to start putting things on it.
strip-layout-add-row = Add a row
strip-layout-add-column = Split this row into another column
strip-layout-remove-column = Remove this column
strip-layout-row = Row { $row }
# Appended to the above, like strip-name-drag: a row is put in order by pulling
# its handle as well as by the two arrows behind it.
strip-layout-row-drag = { " " }(drag to reorder)
strip-layout-row-up = Move up
strip-layout-row-down = Move down
strip-layout-row-remove = Remove this row
# Layouts the whole desk shares. Kept apart from a strip's own rows so that one
# arrangement can be given to a whole desk at once, and changed in one place
# afterwards.
strip-templates-title = Strip layouts
strip-templates-hint = Layouts a strip can borrow instead of building its own.
strip-templates-hint-detail = A layout is rows of columns with a part of a strip in each cell. Made here, it can be borrowed by any number of strips, and changing it changes all of them at once. A layout says nothing about width: every strip keeps its own, so the same layout suits a narrow channel and a wide master. A strip is pointed at one from its own settings.
strip-templates-none = No layouts yet.
strip-template-add = Add a layout
strip-template-name = Name
strip-template-untitled = Layout
strip-template-open = Edit this layout
strip-template-remove = Remove
strip-template-remove-prompt = Remove this layout?
strip-template-remove-cost = Every strip borrowing { $name } goes back to its own rows.

## Keys and gestures (shortcuts.rs)

shortcuts-title = Keys and gestures
shortcuts-hint = Everything you can do without pressing a button you can see.
shortcuts-hint-detail = Each line says what happens and what asks for it. A press is the left mouse button unless it says otherwise, and a drag means holding that button down while you move. These cannot be changed yet.
shortcuts-search = Search
shortcuts-search-hint = Show only the lines matching what you type, whether it is in the wording, the keys or the group.
shortcuts-search-clear = Clear the search
shortcuts-none = Nothing matches what you typed.

shortcuts-area-transport = Playing and recording
shortcuts-area-timeline = Takes and lanes
shortcuts-area-notes = Notes
shortcuts-area-mixer = Faders and knobs
shortcuts-area-effects = Effects
shortcuts-area-windows = Windows
shortcuts-area-menus = Menus

shortcuts-held-ctrl = Ctrl
shortcuts-held-shift = Shift
shortcuts-held-alt = Alt

shortcuts-act-press = Press
shortcuts-act-double-press = Press twice
shortcuts-act-right-press = Right press
shortcuts-act-middle-press = Middle press
shortcuts-act-drag = Drag
shortcuts-act-wheel = Wheel
shortcuts-act-wheel-across = Wheel sideways

# What a gesture is made on, where saying what is held and what is done is
# not enough to tell two gestures apart.
shortcuts-on-empty-space = on empty space
shortcuts-on-take = on a take
shortcuts-on-take-edge = on a take's edge
shortcuts-on-lane-head = on a lane's head

shortcuts-key-space = Space
shortcuts-key-home = Home
shortcuts-key-end = End
shortcuts-key-delete = Delete
shortcuts-key-backspace = Backspace
shortcuts-key-escape = Escape
shortcuts-key-up = Arrow up
shortcuts-key-down = Arrow down
shortcuts-key-arrows = Arrow keys
shortcuts-key-page-up = Page up
shortcuts-key-page-down = Page down

shortcuts-play = Start playing, or stop if it is already playing
shortcuts-record = Start recording, or stop if it is already recording
shortcuts-to-start = Go to the beginning
shortcuts-to-end = Go to the end of the last take
shortcuts-undo = Undo the last change
shortcuts-redo = Do the change again after undoing it
shortcuts-pick-take = Pick out a take
shortcuts-add-take = Add a take to what is already picked out
shortcuts-sweep-takes = Sweep across empty space to pick out everything it covers
shortcuts-move-take = Move a take along the timeline, or onto another lane
shortcuts-trim-take = Take hold of a take's edge to change where it starts or ends
shortcuts-move-lane = Take hold of a lane by its head to put it in a different order
shortcuts-seek = Press the ruler to put the playhead there
shortcuts-cut = With the cut tool chosen, cut whatever is under the pointer
shortcuts-zoom-time = Zoom the timeline in and out around the pointer
shortcuts-pan-time = Slide the timeline sideways
shortcuts-remove = Remove whatever is picked out
shortcuts-copy = Copy whatever is picked out
shortcuts-paste = Put down a copy at the playhead
shortcuts-restack = Move a take to the lane above or below
shortcuts-let-go = Let go of everything that is picked out
shortcuts-draw-note = Draw a note where there is none, on a take that plays notes
shortcuts-move-note = Move a note in time and in pitch
shortcuts-trim-note = Take hold of a note's edge to change where it starts or how long it lasts
shortcuts-add-note = Add a note to what is already picked out
shortcuts-velocity = Change how hard a note is played
shortcuts-sweep-notes = Sweep a box over the notes to pick out everything it covers
shortcuts-pick-all-notes = Pick out every note in the take
shortcuts-zoom-pitch = Zoom the keyboard in and out
shortcuts-pan-pitch = Slide the keyboard up and down
shortcuts-set-level = Set a fader or turn a knob
shortcuts-fine = Turn a knob more slowly, for a small change
shortcuts-reset = Put a fader or a knob back where it rests
shortcuts-reset-fader = Put a fader back where it rests
shortcuts-fader-bottom = Take a fader all the way down
shortcuts-nudge = Move a fader or a knob one step
shortcuts-nudge-fine = Move a fader or a knob by a smaller step
shortcuts-step-keys = Move the fader holding the keyboard one step
shortcuts-page-keys = Move the fader holding the keyboard by a larger step
shortcuts-move-range = Slide the span a MIDI control covers, keeping it as wide as it was
shortcuts-move-effect = Move an effect to another place in the chain
shortcuts-copy-effect = Drop a copy of an effect instead of moving it
shortcuts-reset-setting = Put one of an effect's settings back where it rests
shortcuts-band-move = Set an equalizer band's frequency and how much it lifts or cuts
shortcuts-band-width = Make an equalizer band wider or narrower
shortcuts-band-toggle = Switch an equalizer band on or off
shortcuts-band-add = Press the analyzer to add an equalizer band there
shortcuts-move-window = Move a window by its title bar
shortcuts-move-tab = Take a window somewhere else by its tab
shortcuts-maximize = Fill the screen with a window, or put it back
shortcuts-close-window = Close a window from its title bar or its tab
shortcuts-share-room = Take hold of the seam between two windows to change how they share the room
shortcuts-share-evenly = Share the room evenly again
shortcuts-move-cell = While the surface is being edited, move a control to another square
shortcuts-resize-cell = While the surface is being edited, take a control's corner to resize it
shortcuts-open-menu = Open the menu belonging to whatever is under the pointer
shortcuts-walk-menu = Move through the rows of an open menu
shortcuts-close-menu = Close an open menu
