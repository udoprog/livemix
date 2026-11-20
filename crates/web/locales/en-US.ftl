# English (en-US): the source language and the fallback for any key a
# translation is missing. Keys are grouped by the component that uses them.

## Toolbar (main.rs)

toolbar-connected = Connected
toolbar-disconnected = Disconnected
toolbar-format = Connection format: { $format }. Remove ?format=json from the browser address to use the default.
# Shown in place of the workspace until the server has stated both the machine
# and the session this browser is looking through.
loading = Loading...
protocol-mismatch = The desk has changed since this page was opened. Reload to keep mixing.
protocol-reload = Reload page
toolbar-dsp-open = Audio processing times and health
toolbar-dsp-tight = Slowest recent cycle: { $percent }% of { $budget }. Little headroom remains. Click for details.
toolbar-dsp-over = Slowest recent cycle: { $percent }% of { $budget }. Processing missed its deadline. Increase the buffer size or reduce the processing load.
toolbar-dsp-glitches = { $count } cycles dropped in the last minute. Click for details.
toolbar-mixers = Open and manage mixers
toolbar-add-mix = Add a mixer showing all strips
toolbar-settings = Open settings
toolbar-routing = Connect devices, channels, buses and effects
toolbar-rules = Edit automatic device connections

# The one menu the windows above are opened from. The names here are what is
# opened; the hints beside them (the `toolbar-*` lines) are what it is for.
windows-open = Open a window
windows-prompt = Windows
windows-hint = Open mixers, routing, controllers and diagnostics.
# The five headings. Each one says what its rows have in common, which is the
# job a heading does: the run of them used to be a heading over the desk, a
# heading over a single row, and a heading over everything else there was.
windows-desk = Mixing
windows-routing = Routing
windows-control = Controllers
windows-underneath = Diagnostics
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
send-hint = Choose a destination session.
send-help = Copy keeps this arrangement in both sessions. Move removes it from this session. Mixer values remain shared.
send-copy = Copy to { $session }
send-copied = Copied into { $session }
send-move = Move to { $session }
send-none = No other sessions. Add one from the session menu.
# The one row in this menu that is not a window: the introduction is drawn over
# the workspace, so there is nothing to toggle and nothing to mark as open.
windows-help = Help
toolbar-help = Getting started and the manual
toolbar-clock = Change the buffer size
toolbar-clock-at = Buffer size: { $frames }. Click to change it.

## Sessions (session_selector.rs, session_config.rs)

session-prompt = Session
session-select-hint = Switch saved layouts. All sessions share the same audio mix.
session-unnamed = Unnamed
session-name-reset = Clear the session name
session-people = { $count ->
        [one] { $count } person here
       *[other] { $count } people here
    }
session-people-label = In this session
session-people-hint = Browsers currently connected to this session.
session-add = New session
session-add-hint = Create and join a session with an empty mixer.
session-configure-hint = Settings for { $name }
session-empty = Choose a session's settings from the session menu.
session-hint = Sessions save window layouts and visible strips.
session-hint-detail = Mixer values are shared across all sessions.
session-name-hint = The name and colour that identify this session. Clear the colour to remove the swatch.
session-colour-title = Session colour
session-remove-prompt = Remove?
session-remove-hint = Remove this session
session-remove-cascade = This deletes the session's layout and moves its connected browsers to the default session.

## DSP health (dsp.rs)

dsp-unknown = Waiting for measurements
dsp-percent = { $percent }%
dsp-headroom = Headroom
dsp-headroom-hint = Processing time remaining before the audio deadline, based on the slowest recent cycle.
dsp-headroom-over = The slowest recent cycle used { $percent }% of the { $budget } it had, so it did not finish in time.
dsp-headroom-over-detail = Increase the buffer size, remove plugins or turn off analyzers.
dsp-headroom-unknown = Waiting for buffer size, sample rate and cycle timing.
dsp-headroom-unknown-detail = Headroom is calculated once all three are available.
dsp-budget = Cycle budget
dsp-budget-value = { $time }: { $frames } frames at { $rate } Hz
dsp-min = Fastest cycle
dsp-avg = Average cycle
dsp-max = Slowest cycle
dsp-deviation = Cycle spread
dsp-chart = Cycle times, newest at right. Columns show the fastest and slowest cycles; boxes show one standard deviation around the average. The dashed line marks the deadline. Red bars show faults.
dsp-chart-hint = Drag to zoom into a time range.
dsp-chart-hint-detail = Hover a column to inspect it. Move away for the whole range. Double-click to return to the last minute.
dsp-zoom = Zoom
dsp-zoom-1m = 1m
dsp-zoom-5m = 5m
dsp-zoom-15m = 15m
dsp-zoom-30m = 30m
dsp-zoom-60m = 1h
dsp-zoom-live = Live
dsp-zoom-live-hint = Follow the latest measurements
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
dsp-cycles-section-hint = Processing times for the selected range.
dsp-cycles-summary = { $min } to { $max } over { $count } cycles
dsp-device-summary = { $running }, { $slack } spare, { $faults ->
    [0] no faults
   *[other] { $faults } faults
}
dsp-device-configure = Configure this device
dsp-region = Showing
dsp-region-hint = Hover a column to inspect its measurements. Otherwise, values cover the visible time range.
dsp-region-empty = Nothing was measured here. livemix or the graph was not running.
dsp-span = { $from } to { $to }
dsp-span-now = now
dsp-span-ago = { $time } ago
dsp-cycles = Cycles measured
dsp-recent = Glitches, last minute
dsp-recent-hint = Dropped cycles in the last minute. Older faults expire automatically.
dsp-health = Health
dsp-health-hint = Faults over the displayed time range, grouped by mixer, clock and disk. Expand for individual counters.
dsp-health-input-xruns = Input xruns
dsp-health-input-xruns-hint = An active source had no audio ready. Silence was mixed instead.
dsp-health-output-xruns = Output xruns
dsp-health-output-xruns-hint = An output could not receive audio in time. On PipeWire, no output buffer was free; on device backends, playback ran dry.
dsp-health-input-inactive = Input inactive
dsp-health-input-inactive-hint = A source has not started delivering audio or is still negotiating buffers. Brief counts at startup are expected.
dsp-health-input-size = Input size mismatch
dsp-health-input-size-hint = A source block differed from the cycle length and was truncated or padded. Check sample rates and buffer sizes.
dsp-health-output-size = Output size mismatch
dsp-health-output-size-hint = An output buffer could not hold a full cycle. The remaining audio was dropped.
dsp-health-output-stalled = Peer stalled
dsp-health-output-stalled-hint = A downstream receiver did not read audio before it was overwritten. Check whether the receiver can keep up.
dsp-health-track-overruns = Recording dropped
dsp-health-track-overruns-hint = Recording data was dropped because disk writing fell behind. The live mix continues; check storage speed and load.
dsp-health-track-underruns = Playback starved
dsp-health-track-underruns-hint = Recorded audio was not ready, so playback used silence. Brief counts after seeking are expected; sustained counts suggest slow storage.
dsp-health-drift-dropped = Clock ahead
dsp-health-drift-dropped-hint = Capture frames discarded because a device ran ahead and filled its buffer. Sustained counts suggest a device or scheduling problem.
dsp-health-drift-starved = Clock behind
dsp-health-drift-starved-hint = Capture frames missing because a device fell behind. Sustained counts suggest a device or scheduling problem.
# The per-device breakdown, on a backend that opens its own devices. The
# counters above are the desk's; these say which endpoint produced them, which is
# the only form of the reading somebody can act on when every device has a buffer
# size of its own.
dsp-devices = Devices
dsp-devices-hint = Device counters since each device was opened. Changing its buffer size resets them.
dsp-device-slack = Closest to empty
dsp-device-slack-hint = Lowest buffered duration since opening this device. A value near zero suggests increasing its buffer.
dsp-device-short = Not fed in time
dsp-device-short-hint = Playback frames the mixer could not produce in time. Increase the mixer's block size or reduce processing load.
dsp-device-late = Ran empty
dsp-device-late-hint = Times playback ran empty before its thread was scheduled. Increase this device's buffer size.
dsp-device-discontinuities = Read too late
dsp-device-discontinuities-hint = Capture overruns reported by the device. Increase this device's buffer size.
dsp-device-missed = Missed cycles
dsp-device-missed-hint = Cycles with insufficient capture data. Increase the device buffer or reduce the mixer's block size.
dsp-device-dropped = Overran
dsp-device-dropped-hint = Old capture frames discarded when the device buffer filled.
dsp-device-starved = Underran
dsp-device-starved-hint = Missing capture frames. Sustained counts suggest a stalled device or missed wakeups.
dsp-health-output-inactive = Output inactive
dsp-health-cycles-skipped = Cycles skipped
dsp-health-cycles-skipped-hint = Cycles skipped because the clock was unavailable or the graph's buffer size exceeded livemix's limit.
dsp-health-output-inactive-hint = Output format or buffers are not ready. Brief counts during connection are expected.
mix-add-signal = Signal
mix-add-signal-audio = Audio
mix-add-signal-midi = MIDI
transport-panic-hint = Stop all MIDI notes and release sustain. Use for stuck notes.
dsp-health-output-events-dropped = MIDI dropped
dsp-health-output-events-dropped-hint = MIDI messages lost at an output because they were too large or its pending queue was full.

## Mixer (mix.rs, including its toolbar)

mix-edit-hint = Unlock to add, remove and hide strips
mix-editing-hint = Lock the mixer
mix-page-hint = Show strips { $from } to { $to }
# Appended to the above, like strip-name-drag: a strip can be dragged into place
# whether or not the mixer is unlocked.
mix-page-drop = { " " }(drop a strip here to put it last on this page)
# What this mixer shows, behind the View button on its own toolbar. The switches
# are for the whole window, so they stand with the window's other menus rather
# than on a band across the top of the strips, where they cost every strip the
# height they took.
mix-view = View
mix-view-hint = Choose what this mixer shows
mix-view-groups = Groups
# How many strips a group shows. It was `mixer-page-size-*`, named after the
# Mixer settings *page*, which is gone: what a mixer shows is the mixer's own.
mix-page-size = Strips per page
mix-page-all = All
mix-group-inputs = Inputs
mix-group-outputs = Outputs
mix-group-buses = Buses
mix-group-connect = Assigned to { $dca }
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
mix-showing-all-hint = Include strips without a route
mix-name-hint = Mixer name and colour, shown on its tab
mix-name-reset = Clear the mixer name
mix-settings-hint = Open this mixer's settings
mix-file = File
mix-file-hint = Export this mixer with the rest of the desk, or import one in its place.
mix-export = Export mixer
mix-export-hint = Save this mixer and the rest of the desk to a file.
mix-import = Import mixer
mix-import-hint = Bring a saved mixer into this one from a file.
mix-import-replace-hint = Replace this mixer, and each other chosen part of the desk, with the one in the file. A file of several mixers replaces those mixers instead.
mix-group-dcas = DCAs
mix-group-config = Configuration strip
config-strip-latency = Latency
# The control ports and the feedback ports, in one run and folded away unless
# somebody unfolds it. Named for what is on the other end rather than for the
# ports, since that is what a person is looking for.
mix-add = Add
mix-add-port-hint-input = Add an input port
mix-add-port-hint-output = Add an output port
mix-add-bus-hint = Add a stereo bus
mix-add-dca-hint = Add a DCA to control several strips together
# What a mixer nobody has named is called. Not numbered: an identifier is drawn
# rather than counted, so there is no order to number by that would not rename a
# tab because a different one was opened.
mix-untitled = Mixer
# **What tells two unnamed mixers apart.** Every mixer has a colour from the
# moment it is made, worked out from its own identifier — so the run of them in
# the windows menu is legible before anybody has named anything, which is the
# case that was broken. Clearing it puts it back to that one rather than to no
# colour at all. Same argument, same wording, as `surface-color`.
mix-color = Mixer colour

# The windows menu's run of mixers. A mixer outlives the window it is drawn in,
# so this is where a closed one is opened again and where one is unmade for good.
mixers-title = Mixers
mixers-hint = Mixers in this session, including closed windows.
mixers-none = No mixers. Use + to add one.
mixers-open-hint = Show this mixer
mixers-configure-hint = Edit name and colour
mixers-send-hint = Copy or move to another session
mixers-send-title = Send: { $name }
mixers-forget-hint = Remove this mixer
mixers-forget-prompt = Remove?
# What it costs, which is what makes the question worth asking. Nothing on the
# desk moves: a mixer is a *view* of the one mix everybody is sharing, so what
# goes is the arrangement and not a strip, a route or a level.
mixers-forget-cascade = This deletes the mixer's name, colour and strip arrangement. Channels, routes and levels are kept.
# A mixer opened onto one strip's routes, or one DCA's assignments, which is a
# panel beside the mixer rather than another view of it. Titled with the word
# on the button that opened it; see `mix-showing-sends`.
window-mix-sends = Sends: { $name }
window-mix-receives = Feeds: { $name }
window-mix-connect = Assignments: { $name }
window-mix-settings = Mixer settings
window-mix-settings-target = Mixer settings: { $name }

## Surface (surface.rs, control.rs, control_menu.rs)

# A grid of live references to controls that live elsewhere. Nothing on one is a
# copy: a fader here and the fader on its strip are the same fader.
window-surface = Surface
window-surface-settings = Surface settings
window-surface-settings-target = Surface settings: { $name }
surface-untitled = Surface
toolbar-surfaces = Open and manage control surfaces
toolbar-add-surface = Add a grid of mixer controls
surface-edit-hint = Unlock the surface: move, resize and remove controls
surface-editing-hint = Lock to use the controls
# What a greyed control on a surface says in place of its own reading. A control
# here is borrowed from somewhere else, so the reason it cannot be worked is
# never something the control itself knows.
surface-arranging = Lock the surface to use this control.
surface-waiting = Waiting for the server.
control-dca-unmetered = DCAs have no signal to meter. Read the meters on their assigned strips.
surface-settings-hint = Open this surface's settings
surface-name-hint = Surface name and colour, shown on its tab
surface-empty = Right-click a control to add it here.
surface-resize = Drag to resize
surface-remove = Remove this control from the surface
# **What tells two untitled surfaces apart.** Every surface has a colour from the
# moment it is made, worked out from its own identifier — so the run of them in
# the control menu is legible before anybody has named anything, which is the
# case that was broken. Clearing it puts it back to that one rather than to no
# colour at all.
surface-color = Surface colour
surface-name-reset = Clear the surface name
# How wide and tall the whole surface is. It is the surface's own shape rather
# than any one control's, so it stands with the window's menus instead of on a
# band across the top of the grid.
surface-view = View
surface-view-hint = Choose the shape of the surface
surface-grid = Grid
surface-columns = Columns
surface-rows = Rows

# The windows menu's run of surfaces, beside its run of mixers and
# worded the same way. A surface outlives the window it is drawn in, so this is
# where a closed one is opened again and where one is unmade for good. It was a
# page of the settings window; a mixer needed the same list, and two lists of
# made things belong beside each other in the menu both are opened from rather
# than one in a menu and one behind a settings tab.
surfaces-title = Surfaces
surfaces-hint = Control surfaces in this session, including closed windows.
surfaces-none = No surfaces. Use + or right-click a control to add one.
surfaces-open-hint = Show this surface
surfaces-configure-hint = Edit name and colour
surfaces-send-hint = Copy or move to another session
surfaces-send-title = Send: { $name }
surfaces-forget-hint = Remove this surface
surfaces-forget-prompt = Remove?
surfaces-forget-cascade = This deletes the surface's grid. The controls it displayed are kept.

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
control-output-gain = Output gain
control-balance = Balance
control-analyze = Analyzer
control-tap = Meter tap
control-record = Record arm
control-polarity = Polarity of { $channel }
# And what each one does, for the mark beside the menu's heading. Only written
# here where the strip had no sentence of its own to lend.
control-mute-hint = Silence this strip after its fader.
control-solo-hint = Listen to this strip at the solo tap. Processing, recording and MIDI continue. Only outputs marked as monitors carry the solo signal.
control-polarity-hint = Invert this input channel's polarity, for example to correct opposing microphone polarity.
control-tap-hint = Choose where the meter and analyzer read the signal.
control-source-tap-hint = Choose where this route reads its source. Later effects and playback are excluded.
control-record-hint = Arm or disarm all tracks recording this strip.
control-param-hint = Adjust this effect parameter.
control-add-to = Add to { $name }
control-add-to-new = Add to a new surface
control-add-to-new-hint = Create a surface with this control.
control-remove-from = Remove from { $name }
control-reset = Reset to default
control-reset-hint = Restore this control's default value.
control-copy-address = Copy address
control-systray-add = Add to system tray
control-systray-add-hint = Show this control in the system tray menu.
control-systray-remove = Remove from system tray
control-systray-remove-hint = Stop showing this control in the system tray menu.
# Arming, and the same button once it is armed. Learning waits for a controller
# to send something and binds that to this control; it times out on its
# own, so "cancel" is a way to stop early rather than the only way out.
# The panic: what it is called where nothing around it says, and what it does
# for the mark beside the menu's heading. The bar's own hint says the same thing
# at length; the hint here is the one line a menu has room for.
control-midi-panic = Panic
control-midi-panic-hint = Stop notes and release sustain on all MIDI destinations.
# The transport, each button named and then explained. Play and stop report
# which of the two the desk is in, so a button on a controller can be lit by it;
# a rewind is a press and has nothing to report. Record is the transport's, and
# is a different control from the strip's record arm above.
control-play = Play
control-play-hint = Start playback.
control-stop = Stop
control-stop-hint = Stop playback. Return to the starting position if Return on stop is enabled.
control-transport-record = Record
control-transport-record-hint = Enable recording. During playback, switch on to punch in or off to punch out.
control-rewind = Rewind
control-rewind-hint = Return to the start.
control-return-on-stop = Return on stop
control-return-on-stop-hint = Return to the playback start position when stopped.
# One lane of the track editor. The lane's own mute and solo are about the takes
# on it and reach no strip.
control-track-arm = Arm
control-track-mute = Mute
control-track-solo = Solo
control-track-gain = Level
control-track-hint = Control this track's takes. Track mute and solo do not affect live input.
# An effect's power switch, wherever it is drawn: the strip's chain rail, the
# effects editor, and the effect's own line on the routing matrix.
control-effect-enabled = Enabled
control-effect-enabled-hint = Enable or bypass this effect.
# One crossing of the routing matrix. Named by what it joins rather than by a
# word, since that is the only thing that tells one crossing from the next.
control-crossing = Crossing
control-crossing-hint = Connect or disconnect this route. Connections shared by a broader rule must be edited in Rules.
# On a control that already answers to something. The count is the point of the
# row: two knobs bound to one fader is what somebody opens the window to find.
# Handing the range strip over to be edited, and giving it back. A range is only
# offered where the control has a travel and something is mapped to it.
control-midi-range = Edit range
control-midi-range-hint = Adjust the mapping's range beside this control.
control-midi-range-done = Done
control-midi-range-done-hint = Finish editing the range.
control-midi-range-reading = { $mapping } reaches { $low } to { $high }.
control-midi-mapping-open-hint = Edit this mapping.
control-midi-controller-hint = Show this controller's mappings.
control-midi-mapping-clear-hint = Remove this mapping.
control-midi-mapping-orphan = Removed controller
# The strip itself, in the two states it has.
midi-range-hint = Mapping range. Right-click the control and choose Edit range to adjust it.
midi-range-editing-hint = Scroll to resize the range; drag to move it. Click elsewhere to finish.
control-midi-mappings = MIDI mappings
control-midi-learn = Learn
control-midi-learn-hint = Move a hardware control to map it here.
control-midi-learn-cancel = Cancel
control-midi-learn-cancel-hint = Cancel learning and keep the existing mapping.
# The heading the MIDI rows sit under, which is what lets each of them drop the
# word from its own label.
control-midi = MIDI
control-midi-clear-prompt = Remove this mapping?
control-midi-clear-cost = This mapping will no longer control the mixer.
control-midi-clear-action = Remove
# What a cell draws the control as. "Default" is not a kind of its own: it clears
# the cell's own choice, so the control goes back to answering for itself.
control-widget = Display as
control-widget-default = Default
control-widget-fader = Fader
control-widget-slider = Slider
control-widget-knob = Knob
control-widget-toggle = Switch
control-widget-button = Button
control-widget-menu = Menu
control-widget-readout = Readout
control-widget-meter = Meter

## Mixer strip (strip.rs)

strip-name-feeding = { $name } feeding { $bus }
strip-name-drag = { " " }(drag to reorder)
# The menu holding everything about a strip that is set once and left, so that
# what stands in the column itself is what a hand goes to while a mix is
# running.
strip-menu = { " " }(right-click, or double-click, for settings)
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
strip-resize = Width: { $units } units. Drag to resize.
strip-polarity-title = Polarity
# Holds whichever of the two the strip has: an input port is trimmed, a stereo
# one is balanced, a stereo bus is balanced and not trimmed. So not "Trim and
# balance" — and not a restatement of the labels on the knobs themselves.
strip-levels-title = Levels
strip-config = Settings
# Where this is wired, asked as the two questions the matrix answers on its two
# axes. Worded the way the controllers page words its own pair, since it is the
# same press: the thing is pinned on one axis and what it can meet stands on the
# other.
strip-routes-in = Show incoming connections in Routing
strip-routes-in-name = Links in
strip-routes-out = Show outgoing connections in Routing
strip-routes-out-name = Links out
strip-routes-chain = Show this strip's effects in Routing
strip-routes-chain-name = Effects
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
tracks-join = Crossfade the two overlapping takes
tracks-join-label = Crossfade
tracks-part = Separate this crossfade into its original parts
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
tracks-height = Height
tracks-height-small = Small
tracks-height-medium = Medium
tracks-height-large = Large
tracks-notes = Notes
tracks-notes-all = Select all notes in this take
tracks-notes-all-label = Select all
tracks-notes-remove = Delete selected notes
tracks-notes-remove-label = Delete
tracks-notes-louder = Increase selected notes' velocity
tracks-notes-louder-label = Louder
tracks-notes-softer = Decrease selected notes' velocity
tracks-notes-softer-label = Softer
tracks-notes-fit = Fit the view to this track's note range
tracks-notes-fit-name = Fit notes

# The editor: the same roll given a pane of its own under the list, where there
# is room to work. Double-clicking a track opens it, and the line between the
# list and the pane is dragged to divide the window between them.
tracks-editor-open = Edit this track's MIDI takes
tracks-take-edit-notes = Edit this take's notes
tracks-take-edit-notes-label = Edit notes
tracks-editor-open-label = Edit notes
tracks-editor-close = Close the note editor
tracks-editor-seam = Drag to resize the note editor; double-click to restore its usual height
tracks-editor-empty = Double-click to draw a note, or adjust the timeline to show an existing take.

# The head beside the roll. It says what the pane is showing: one take's
# recording, place and contents when the pane was opened on a take, and the
# track's own controls when it was opened on the whole track.
tracks-editor-take-at = Start
tracks-editor-take-length = Length
tracks-editor-take-notes = Notes
tracks-editor-notes-hint = { $count ->
        [one] One note in this take
       *[other] { $count } notes in this take
    }
tracks-editor-notes-picked = { $picked } of { $count } selected
tracks-note-continuation = This note starts in another part. Edit it where it starts.
tracks-note-shortened = That note was cut to fit the end of its take. Drag the take's end out to make room.

# Quantize. What is selected is what it aligns, so that is what the press says.
# Where a note begins and how long it is held are two things about it, and the
# two beside the press are which of them it moves.
tracks-editor-quantize-starts = Align where notes begin
tracks-editor-quantize-lengths = Align how long notes are held. A note shorter than one step is held for one step.
tracks-editor-quantize-nothing = Turn on Starts or Lengths to choose what this aligns.
tracks-editor-quantize-all = Align all visible notes to the { $interval } grid
tracks-editor-quantize-picked = Align selected notes to the { $interval } grid
tracks-editor-quantize-no-grid = Choose a grid spacing in the transport bar first.

# The editor's own bar. Its two tools carry the same words as the bar above the
# list, because a tool is about whatever the surface it stands over is made of:
# drag selects and moves either way, and paint makes a take up there and a note
# down here. The hints are where that is said in words.
tracks-roll-tool = Note editing tool
tracks-roll-tool-drag = Drag
tracks-roll-tool-drag-hint = Select, move and resize notes. Drag empty space to select; double-click a take to open it.
tracks-roll-tool-paint = Paint
tracks-roll-tool-paint-hint = Click to paint a note. Drag to set how long it is before you let go.
tracks-roll-key = Hold to record a note at the playhead. The playhead must be inside a visible take.
tracks-roll-out = Zoom out in pitch
tracks-roll-in = Zoom in on pitch
tracks-roll-up = Scroll to higher notes
tracks-roll-down = Scroll to lower notes

# Stepping back and forward through take edits. The history is the desk's own
# and covers every edit to a take, notes included, so one press walks back
# through a note that was moved and a take that was moved alike.
tracks-undo = Undo the last edit
tracks-redo = Redo the last edit

strip-watch-midi = Show this channel's MIDI messages in Traffic
strip-watch-midi-bus = Show this bus's MIDI messages in Traffic
strip-watch-midi-on = Watch in Traffic
strip-watch-midi-off = Stop watching

strip-rules = Edit this channel's connection rules
strip-rules-name = Rules
strip-raw = Inspect this strip's stored settings
# The menu a strip opens wherever it is named outside the mixer: the solo
# monitors, the latency list, the mappings. Every row is somewhere to go.
strip-ref-open = Show where to find this
strip-ref-config = Settings
strip-ref-traffic = In Traffic
strip-ref-raw = Stored settings
strip-remove = Remove
strip-remove-prompt = Remove?
strip-remove-hint = Remove { $name } from the desk
strip-remove-cascade = This also removes { $name }'s routes and effects.
# The two directions a strip is looked along: what feeds it, named Feeds, and
# what it sends, named Sends. Not one question worded twice any longer — each
# is its own word, chosen to read on its own rather than paired against the
# other. A DCA is neither fed nor feeding — what it has is the strips it
# connects to — so it keeps its own word, Connect, rather than being called a
# bus.
strip-receives-name = Feeds
strip-sends-name = Sends
strip-connect-name = Assignments
strip-receives-show = Open a mixer of the strips that feed this one
strip-sends-show = Open a mixer of the strips this one sends to
strip-connect-show = Open a mixer of this DCA's assigned strips
# The same three where that side has nothing on it, drawn and not pressable so
# that every strip is the same shape. What is on the far side there is the
# graph, which the patchbay shows — said the same way round as the pair above,
# so the two refusals read as one rule seen from either end.
strip-receives-none = Input feeds come from devices. View them in Routing.
strip-sends-none = Outputs send to devices. View them in Routing.
strip-sends-none-dca = A DCA has assignments, not sends.
strip-fx = Plugin chain: { $count ->
        [one] { $count } enabled effect
       *[other] { $count } enabled effects
    }. Click to open the editor.
strip-fx-label = FX
strip-chain-slot-engaged = { $effect }: { $position }. Click to open its settings, or the power button to bypass it.
strip-chain-slot-bypassed = { $effect }: { $position }. Click to open its settings, or the power button to engage it.
strip-chain-slot-arranging = { $effect }: { $position }. Click to open its settings, or the bin to remove it.
strip-chain-before-fader = runs before the fader (red tint)
strip-chain-after-fader = runs after the fader (green tint)
strip-chain-fader = FADER
# The fader's place in a strip's chain of plugins, marked among the plugins' own
# tags and held to the same room: three capital letters at a strip's default
# width, so keep it to about that.
strip-chain-fader-tag = FDR
strip-chain-fader-hint = The strip's fader
strip-trim = Input trim, applied ahead of the meter and the fader
strip-trim-label = TRIM
# The other end of the desk from the trim above, and the reason it says what it
# is applied after: the two knobs look alike and sit in the same place, so each
# has to say where in the signal it acts.
strip-output-gain = Output gain, applied last of all on the way out to the device
strip-output-gain-label = OUT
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
# The same, said as short as a switch's own label can hold rather than as the
# sentence above reads them. Not "M" for the no-side case: that letter is the
# mute button's everywhere else in the app (strip-mute-label), and this control
# stands right beside a mute button in the settings panel.
strip-polarity-channel-mono-short = MONO
strip-polarity-channel-left-short = L
strip-polarity-channel-right-short = R
strip-polarity-channel-n-short = { $index }

strip-mute = Mute
strip-mute-label = M
strip-solo = Solo
strip-solo-label = S
strip-analyze = Toggle realtime analyzer (RTA)
strip-record = Arm this channel for recording
strip-record-label = R
# What a strip's controls say while the channel carries nothing at all: no audio
# channels, and MIDI support off. They are greyed rather than taken away, so the
# strip keeps its shape and stays there to be set up.
strip-carries-nothing = This channel is not set up to carry anything. Give it audio channels or switch MIDI support on.
# The heading of the section holding the meter's tap, and the button in it. One
# key for both: the section and the menu the button opens are the same question
# asked twice, and two spellings of it would be two things to keep in step.
#
# **A heading says the question, not the thing.** With the value beneath it the
# pair reads as a sentence — *metered from post-fader* — and it lines up with the
# route's tap below it, which is the same shape asked about something else. It
# said "Read from" over both of them, which named neither and covered both.
strip-meter-tap-title = Meter tap
# The other tap on a route strip, and its own section. A different question from
# the meter's and worth its own heading: that one is where this strip's level is
# *read*, this one is which point of the source strip actually travels — which is
# to say whether the far end hears anything at all. Under one heading with the
# meter's they were two identical buttons with nothing saying which was which.
strip-source-tap-heading = Source tap
strip-source-tap-title = Source tap
strip-source-tap-hint = Read the source at this point. Later effects and playback are excluded.
# The two readings on one line under the switches: where the fader has been
# pushed, and how loud that came out. Neither says dB — the fader's own scale
# does, an inch below — so these are what say which is which.
strip-gain-unity = Fader level in dB. Click for 0 dB; right-click to enter a level.
strip-gain-type = Type a level
strip-peak = Peak level in dB. Click to clear.
# What a channel of notes shows where a channel of samples shows its fader
# position and its peak: the last thing that was played on it, and how much of
# it there was. It stands in the same two rows so that everything below lines up
# across the desk.
strip-midi-last = Last MIDI message
strip-midi-amount = Last velocity or controller value
strip-midi-idle = -
strip-midi-off = off
strip-midi-touch = Touch { $note }
strip-midi-control = CC { $number }
strip-midi-bend = Bend
strip-midi-program = Program
strip-midi-pressure = Pressure
strip-hide-hint = Hide in this mixer. Unlock the mixer to show it again.
strip-show-hint = Show this strip in this mixer again
# Wiring one of the routes in a run, said in the run's own words: this is the
# button that makes what "Sends" and "Feeds" list.
strip-link-hint = Feed this bus using the default channel map
strip-unlink-hint = Stop feeding this bus
strip-connected = Connected
strip-disconnected = Disconnected
strip-connected-hint = Connected: this strip's connections are made. Press to drop them; the fader, mute and effects keep working.
strip-disconnected-hint = Disconnected: this strip's connections are dropped. Press to make them again, just as they were.
help-read-more = Click to read more in the manual.



## DCAs (dcas.rs)

dca-none = No DCAs yet. Unlock the mixer to add one.
dca-unassigned = No DCA assigned. Use + to assign one.
dca-connect-none = No strips assigned. Add this DCA in a strip's settings.
dca-unassign = Remove { $name } assignment
dca-assign = Assign to DCA
dca-assign-hint = Assign this strip to a DCA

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
kind-hint = None disables audio. Mono has one audio channel; Stereo has two.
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
meters-attack-hint = How quickly the meter rises. Faster settings show more transients.
meters-release = Release
meters-release-hint = Time for the meter to fall through its full scale.
meters-peak = Peak hold
meters-peak-hint = How long the peak marker holds before falling.
meters-headroom = Headroom
meters-headroom-hint = Level below full scale where meters and analyzers turn amber.
meters-silence = Floor
meters-silence-hint = Lowest displayed level. Raise it to give louder signals more meter space.
meters-global-hint = Applies to all mixer meters.

## Analyzer settings (rta.rs, settings.rs)

analyzer-title = Analyzer
analyzer-global-hint = Applies to all analyzers.
analyzer-global-hint-detail = Each analyzer window can override its display range.
analyzer-range = Range
analyzer-range-hint = Display depth below full scale, from 30 to 144 dB. A larger range reveals quieter signals.
analyzer-scheme = Colours
analyzer-scheme-hint = Plot colours. Each scheme uses the meter headroom threshold.
analyzer-scheme-level = Level
analyzer-scheme-heat = Heat
analyzer-scheme-mono = Mono
analyzer-attack = Attack
analyzer-attack-hint = Time for a band to rise through the plot's full range. Faster settings show more transients.
analyzer-release = Release
analyzer-release-hint = Time for a band to fall through the plot's full range.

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
clock-fixed-hint = This backend processes audio without playing it to a device.
clock-fixed-hint-detail = Metering, effects and recording still work. Select another backend for device output.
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
clock-limits-value-open = { $min } to { $max } frames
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
clock-wanted-hint = { $frames } frames at the current rate adds { $ms } ms per buffer.
clock-wanted-hint-no-rate = Waiting for the sample rate.
clock-wanted-rate = Sample rate
clock-wanted-rate-hint = Requested sample rate. Auto uses the system rate. Matching your source material avoids rate conversion.
clock-rate-refused = Running at { $running } Hz rather than { $rate }.
clock-rate-refused-detail = Another application may be holding the graph at { $running } Hz. The setting is saved; try applying it after that application stops.
# The same under a backend that opens its own devices, where the refusal has a
# specific and common cause worth naming.
clock-rate-refused-device = Running at { $running } Hz rather than { $rate }: another application holds the engine.
clock-rate-refused-device-detail = Close other applications using the Windows audio engine to allow the rate to change. The setting is saved.
clock-auto = Auto
clock-auto-hint = Let the graph negotiate its buffer size. Apply to release a forced size.
# The same choice under a backend that opens its own devices, where it is not
# "leave it alone" at all: livemix asks each device for the smallest period it
# will take that is still a few milliseconds long.
clock-auto-hint-device = Let livemix choose a short period supported by each device.
# Said only where rounding is what actually happened — the size asked for is one
# the device counts past rather than lands on. A size that is a multiple of the
# unit and still not running is clock-device-refused below, which is a different
# thing to have gone wrong.
clock-rounded = Running at { $running } frames rather than { $frames }: rounded to a multiple of { $fundamental }.
clock-rounded-detail = Choose a multiple of { $fundamental } frames to avoid rounding down.
# The other way a device ends up somewhere it was not asked for: the size is one
# it takes, and it is not the one in force. The engine's period belongs to
# whoever opened the device first, exactly as its rate does above.
clock-device-refused = Running at { $running } frames rather than { $frames }: another application holds the device.
clock-device-refused-detail = Close other applications using this device. The saved size of { $frames } frames is used when livemix next opens it.
clock-out-of-range = { $frames } frames is outside what this machine will run ({ $min } to { $max }).
clock-out-of-range-detail = The nearest supported size is used. Your requested size remains saved.
clock-custom = Enter a buffer size in frames. Devices may round it to a supported size.
# The devices, under everything that is the desk's, on a backend that opens its
# own. A picker rather than a row per device: a machine has as many endpoints as
# it has, and the form is one control per row.
clock-devices = Devices
clock-devices-hint = View and set buffer sizes for individual devices.
clock-device = Device
clock-device-hint = Select the device to inspect. Devices without an override use the mixer's buffer setting.
clock-device-pick = Choose a device
clock-device-none = No audio devices available.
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
clock-device-out-of-range-detail = The nearest supported size is used. Your requested size remains saved.
# Which way audio goes through a device, in the picker. A sound card is
# published twice — once to play into and once to read from — and Windows gives
# both the same friendly name, so the list has the same row twice without this.
clock-device-playback = { $device } (playback)
clock-device-capture = { $device } (capture)
# The size shown on a device's row in the picker, where it has one of its own.
clock-device-at = { $device } ({ $frames } frames)
clock-device-size = Buffer size
clock-device-size-hint = Buffer size for { $device }. Smaller buffers reduce latency; larger buffers allow more time to process audio.
clock-device-desk = Mixer buffer size
# The range this device reports it will run, in the unit it counts in. This
# device's own answer, asked of it by name — every device on the machine has one
# and they routinely differ.
clock-device-range = Period range
clock-enforce = Enforce while running
clock-enforce-hint = Reapply this size at startup and whenever another application changes it.
clock-apply = Apply once
clock-apply-hint = Apply this buffer size now. Auto releases the graph to negotiate its own size.
clock-global-hint = On { $backend }, all applications share the graph's buffer size.
clock-global-hint-detail = Smaller buffers reduce latency but leave less processing time. Other applications can change this size. A forced size remains after livemix exits; apply Auto to release it.
# The same page under a backend that opens its own devices. There is no graph to
# share, so none of what the line above warns about can happen — and the two
# controls it justifies are off, each saying so beside itself.
clock-own-hint = On { $backend }, livemix sets its own processing block size.
clock-own-hint-detail = Smaller blocks reduce latency but leave less processing time. Changing this size reopens connected audio devices.
# Before any backend has reported. The page is drawn in the graph's vocabulary
# meanwhile, which is what livemix ships expecting, so it says so rather than
# letting the reader take it for an answer.
clock-backend-pending-hint = Waiting for the audio backend.
clock-backend-pending-hint-detail = Buffer controls will update when the backend reports its capabilities.
clock-unavailable = Cannot change the graph's buffer size.
clock-unavailable-detail = The daemon provides no writable settings. Your requested size is saved and can be enforced when access becomes available.
clock-enforce-unavailable = Enforcement is not needed on this backend.
clock-enforce-unavailable-detail = { $backend } applies buffer settings when it opens each device.
clock-apply-unavailable = Changes apply automatically.
clock-apply-unavailable-detail = { $backend } reopens devices when their buffer settings change.
clock-realtime = Realtime audio thread
clock-realtime-hint = Request higher scheduling priority to reduce audio dropouts while the system is busy. Availability depends on system permissions.
clock-realtime-state = Scheduling
clock-realtime-normal = Ordinary priority
clock-realtime-direct = Realtime priority
clock-realtime-rtkit = Realtime priority, granted by rtkit
# Windows, where the answer is not a priority number at all: MMCSS undertakes to
# serve the thread a share of each scheduling period rather than merely putting
# it at the front of a queue.
clock-realtime-pro-audio = Scheduled as Pro Audio by MMCSS
clock-realtime-denied = Ordinary priority: realtime request denied
clock-latency-compensation = Latency compensation
clock-latency-compensation-hint = Tell apps how long the sound takes to reach each output's device, so a video player can hold back the picture to stay in sync. Wireless speakers and headphones can take a fifth of a second or more. Each output can override this in its settings.
clock-realtime-denied-detail = On Linux, check your account's realtime priority limit and whether rtkit is running.
clock-async-outputs = Extra safety buffer
clock-async-outputs-hint = Give the mix one more buffer of time before its sound is due. Use it if audio drops out with many effects or tracks. It adds one buffer of delay to everything that passes through livemix.

clock-backend = Audio backend
clock-backend-hint = Audio system used by livemix. Changing it restarts audio processing; mixer settings and routes are kept.
clock-backend-state = Running
clock-backend-none = No backend running
clock-backend-absent = This copy of livemix was not built with the { $backend } backend.
clock-backend-absent-detail = Choose another backend or install a build that includes it.
clock-backend-unavailable = The { $backend } backend is not running.
clock-backend-unavailable-detail = The setting is saved. livemix retries when the required service or device becomes available.
clock-backend-null = None
clock-backend-pipewire = PipeWire
clock-backend-wasapi = WASAPI

## Audio (settings.rs)
#
# One page: which stack livemix runs on, and then what that stack's buffers are
# doing. The second question is only answerable once the first is, which is why
# they are read together rather than a tab apart.

audio-title = Audio
latency-title = Latency
latency-highest = Use highest latency
latency-highest-hint = Tell apps the longest reported delay of the selected devices reached by each input, instead of a range. This lets video match the slowest selected device. Enable automatic delay on each faster output to hold its audio back as well. Takes effect immediately.
latency-devices = Devices used for compensation
latency-devices-hint = Choose which connected devices contribute to the delay reported to apps. Turn off devices you do not want video to follow. This does not change where audio plays or its volume. The power button disables a device altogether: it no longer counts, whatever its switch says, and it is left out of the tray menu and the mixer. Its switch keeps its position for when it is enabled again. Choices are remembered when devices reconnect. With multiple devices selected, their delays form a range unless Use highest latency is on.
latency-device-use = Use { $device } for latency compensation
latency-device-enabled = Enable { $device }
latency-no-devices = No connected output devices.
latency-hint = How long sound takes to reach each output's devices, and what apps are told of it.
latency-hint-detail = A video player that knows how long its sound takes to be heard can hold back the picture to match. Wireless speakers and headphones often take a fifth of a second or more. What apps are told of an output is what its devices report plus its output delay, and an input tells apps what the outputs it plays through tell them. Some effects also hold the sound back a little, such as saturation or a limiter looking ahead; that delay is shown on the strip but is not part of what apps are told, and other paths are not delayed to match.
latency-outputs = Outputs
latency-inputs = Inputs
latency-no-outputs = No outputs.
latency-no-inputs = No inputs.
latency-device = { $time } at the device
latency-device-unknown = no device
latency-unknown = not known yet
latency-told = apps told { $time }
latency-effects = effects add { $time }
latency-not-told = apps not told
latency-nothing = Nothing
latency-settings-hint = Open this strip's settings
latency-range = { $min } to { $max } ms
backend-hint = Select an audio backend and configure its buffers.
backend-hint-detail = The backend determines which device and buffer controls are available.
backend-unknown = Waiting for available audio backends.
backend-unknown-detail = If this persists, check the server connection.

## Startup (settings.rs)

keyboard-off = The virtual instrument is turned off.
keyboard-off-detail = Enable it in Settings > Audio, then connect Virtual Instrument to a MIDI input in Routing.
keyboard-keys = Two octaves from C{ $octave }. Play with the shown keys or mouse. Z/X change octave.
keyboard-lower = Down an octave
keyboard-raise = Up an octave
keyboard-channel = Channel
keyboard-channel-hint = MIDI channel sent by the keyboard, from 1 to 16. Saved for this window.
keyboard-velocity = Velocity
keyboard-velocity-hint = Note velocity for mouse and keyboard input, from 1 to 127.

virtual-instrument = Virtual instrument
virtual-instrument-hint = Play MIDI notes with the on-screen keyboard.
virtual-instrument-hint-detail = Route, record and monitor it like a connected MIDI keyboard.
virtual-instrument-enabled = Enabled
virtual-instrument-enabled-hint = Make Virtual Instrument available in Routing. Connect it to a MIDI input, then send that input to a bus with a synthesizer.

startup-title = Startup
startup-enabled = Start when you log in
startup-enabled-hint = Start livemix at login with this server's address and database.
startup-hint = Manage livemix in your desktop's startup applications.
startup-hint-detail = Changes made in your desktop's startup settings appear here too.
startup-unsupported = Automatic startup is unavailable on this system.
startup-unsupported-detail = Configure it through your desktop's startup settings.

## System tray (systray_list.rs)

systray-title = System tray
systray-hint = Show controls in the system tray menu.
systray-hint-detail = Switches can be turned on and off, levels are set with a slider (or Raise and Lower where the tray menu has no slider), and choices offer a list. You can also add a control from its right-click menu.
systray-none = No controls are shown in the system tray.
systray-missing = Not on the desk
systray-up = Move up
systray-down = Move down
systray-remove = Remove { $name } from the system tray
systray-add = Add a control
systray-add-hint = Choose a control to show in the system tray menu.
systray-pin = Add this control
systray-pin-cancel = Cancel

## Network (settings.rs)

# The page is named for the network rather than for the peers listed on it: the
# links are most of what is here, but the transport they are carried over is
# here too, and somebody looking for which port signal arrives on was not
# looking for a list of machines. The keys below stay spelled `peers-` because
# that is still what each one of them is about.
network-title = Network
peers-hint = Connect to other livemix instances.
peers-hint-detail = Add the remote address and key on either machine. One connection allows routing in both directions.
# Said on the page rather than only in the manual. A credential trusted for more
# than it is worth is worse than none: nobody puts a lock on a door they know is
# open, and nobody leaves one open they think is locked.
peers-trust = Peer connections are not encrypted.
peers-trust-detail = Keys prevent accidental or unauthorized connections but travel in clear text, as does the signal. Use peers only on a trusted local network.
# The fast path, switched on where datagrams arrive.
# The jitter buffer, which only does anything where datagrams are, and so is
# disabled rather than hidden while UDP is off.
peers-jitter = Jitter buffer
peers-jitter-hint = Blocks to wait for late UDP packets. More buffering tolerates network jitter at the cost of latency.
peers-jitter-none = None
peers-fast = Datagrams
peers-fast-hint = Signal uses UDP. If no packets arrive, the connection falls back to WebSocket.
peers-faults = { $count } lost
peers-faults-hint = Since connection: { $lost } missing, { $late } late, { $dropped } dropped locally. Frequent UDP losses may need a larger jitter buffer.
peers-udp = Enable UDP
peers-udp-hint = Use UDP for lower latency. Lost packets can cause gaps; if UDP is unreachable, peers fall back to WebSocket.
peers-udp-host = UDP address
peers-udp-host-hint = Network interface accepting UDP signal. Use All interfaces, or select the interface for your audio network. Applies immediately.
peers-udp-port = UDP port
peers-udp-port-hint = Port accepting UDP signal. Allow it through the firewall. Changes apply immediately while UDP is enabled.
# There was a line here saying the address and port came into force at the next
# start. It was true when the socket was bound once as livemix started and it is
# not any more: the setting applies as it is set. What replaces it is the one
# thing that can now go wrong, said only when it has: the socket is opened when
# the setting is, so an address this machine does not have stops datagrams
# rather than waiting for a restart, and without this the page would look
# exactly like a machine that is working.
peers-udp-unbound = UDP could not open the selected address and port.
peers-udp-unbound-detail = Check for an unavailable interface or a port already in use. Peers use WebSocket until UDP is available. See Log for details.
peers-own-key = This machine's key
peers-own-key-hint = Copy this key to the other machine's peer settings.
peers-copy-key = Copy
peers-joined = Connected peers
peers-remove = Remove this peer
peers-add-address = Address
peers-add-address-hint = Remote host and port, for example mixer:8140. Find it in that machine's Address settings.
peers-add-key = Key
peers-add-key-hint = Key from the remote machine's Network settings.
peers-add-name = Name
peers-add-name-hint = Optional local name. Leave empty to use the remote machine's name.
peers-add = Add a peer
peers-add-cancel = Cancel
peers-none = No peers configured.
peers-remove-prompt = Remove this peer?
peers-remove-cost = This disconnects the peer and removes its saved address and key. Both are needed to reconnect.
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
server-hint = Address for browser and peer connections. Changes apply immediately.
server-hint-overridden = Address for browser and peer connections.
server-hint-detail = Existing connections stay open. New connections use the new address. If it cannot be opened, livemix keeps the current address.
server-address = Listen on
server-address-hint = Network interfaces accepting connections. Double-click to restore the startup address.
# The address menu (address_menu.rs), which is shared: the same list is what
# picks the address browsers reach livemix at and the address UDP arrives on, so
# these are not spelled `server-`.
address-local = Only this machine
address-any = All interfaces
address-custom = Custom
server-port = Port
server-port-hint = Auto selects a free port when the address is applied or livemix starts. Choose Fixed for an address you can bookmark.
server-port-auto = Chosen automatically
server-port-fixed = Fixed
server-remote-warning = livemix has no authentication. Only use this address on a network you trust.
server-remote-warning-detail = There is no password of any kind. On this address, anything that can reach this machine can mix, mute and reconfigure your audio.
server-bound = Listening on
server-bound-overridden-hint = Set by the --listen command line option, so it cannot be changed here. Start livemix without it to use the address saved here.
server-unset = Using the address supplied at startup.
server-unset-detail = Changing these fields applies an address now and saves it for future starts.
server-logs = Log folder
server-logs-hint = Open log files on the server's machine. The current run is in livemix.log; previous logs are kept beside it.
server-logs-copy = Copy
server-logs-open = Open
# The one setting that changes what somebody opening this machine is shown.
server-http-api = HTTP API
server-http-api-hint = Let scripts and other programs read and change the mixer's controls over HTTP, at /api/ on this address. Applies immediately. Like the browser interface, it has no password.
server-satellite = Satellite mode
server-satellite-hint = Open on Routing to share this machine's devices with another livemix. Takes effect after restart.
server-pending = Not yet applied
server-pending-hint = Restart to apply the saved settings. Audio is briefly interrupted.
server-apply = Apply and restart
server-follow = livemix will restart, and this page will follow it to { $url }.
server-follow-random = Restarting on an automatically selected port. Reopen from the tray icon or run livemix.
server-follow-command-line = Restarting with the startup address. Reopen from the tray icon or run livemix.
server-restarting = Waiting for livemix at { $url }...
server-restarting-lost = livemix is restarting. Open it again from the tray icon, or by running livemix.

## Persisting configuration (banner.rs)

persist-locked = Changes are not being saved right now.
persist-locked-detail = The configuration file is locked, maybe by another copy of livemix running on this machine. Saving resumes automatically once it is free.
persist-full = Changes are not being saved right now.
persist-full-detail = The disk holding the configuration file is full. Free up some space; saving resumes automatically.
persist-other = Changes are not being saved right now.
persist-other-detail = Something went wrong saving the configuration file. See Log for details. Saving resumes automatically once it works again.

## Solo (settings.rs)

solo-title = Solo
solo-hint = Solo sums selected audio for listening, without changing the running mix.
solo-hint-detail = Normal processing and recording continue, and MIDI is unchanged. Only outputs marked as monitors play the solo signal; other outputs keep playing normally. With no monitor marked, solo is not heard at all. Clear solo restores normal output audio.
solo-selection = Selection
solo-delivery = Delivery
solo-exclusive = Exclusive solo
solo-exclusive-hint = Selecting a new solo clears the previous selection.
solo-level = Listening level
solo-level-hint = Level of the combined solo signal at the listening outputs. Does not change source levels or recordings.
solo-sum = Sum with monitor mix
solo-sum-hint = Play the solo signal together with the monitor's normal mix. When off, the solo signal replaces it.
solo-duck = Duck level
solo-duck-hint = How far the monitor's normal mix drops while it is summed with the solo signal. Has no effect unless summing is on.
solo-tap = Source tap
solo-tap-hint = Hear the actual signal at this tap, including earlier effects. Pre-fader excludes mute; post-fader includes mute.
solo-monitors = Monitors
solo-monitors-hint = Set Monitor in an output's settings to use it for solo listening. Without one, solo cannot be heard at all.
solo-monitor-listening = Configured monitors hear solo; other audio outputs keep playing normally.
solo-no-monitors = No audio monitor is configured, so solo will not be heard at all.
solo-no-monitors-detail = Mark at least one output as a Monitor in its settings to hear solo. MIDI continues normally.

## Appearance (settings.rs)

appearance-title = Appearance
appearance-hint = How the desk looks: its colours, and what the toolbar carries.
appearance-hint-detail = Window positions and sizes are not set here. They are saved with the session as you move windows, and File above puts them back.

## Window layout (settings.rs, the File menu)

desk-export = Export desk
desk-export-hint = Save how this desk is set up to a file.
desk-export-title = Export desk
desk-export-lead = Choose what goes in the file.
desk-export-save = Export
desk-export-save-hint = Save the chosen parts as desk.json
desk-export-failed = Could not write the desk file.
desk-try-again = Try again
desk-import = Import desk
desk-import-hint = Bring a saved desk file into this desk.
desk-import-title = Import desk
desk-import-lead = This file holds the parts below. Choose which to bring in.
desk-import-add = Add
desk-import-add-hint = Add the chosen parts beside what the desk has. Names already in use get a number after them.
desk-import-replace = Replace
desk-import-replace-hint = Replace each chosen part of the desk with the one in the file.
desk-import-again = Choose another file
desk-import-malformed = This is not a desk file livemix can read.
desk-import-newer = This desk file is from a newer livemix.
desk-import-empty = This desk file holds nothing to import.
desk-import-done = The file is in the desk now.
desk-import-undo = Undo
desk-import-undo-hint = Put the whole desk back the way it was just before this import.
desk-import-finish = Done
desk-undo-failed = Could not put the desk back.
desk-section-strips = Strips and routing
desk-section-strips-hint = Input and output strips, and every route between them, into buses and out to devices.
desk-section-buses = Buses and DCAs
desk-section-buses-hint = Buses, DCAs, and which strips each DCA controls.
desk-section-plugins = Plugins
desk-section-plugins-hint = The plugins on every strip and bus, with their settings.
desk-section-controllers = Controllers and mappings
desk-section-controllers-hint = Controllers, and which of their knobs and keys move what on the desk.
desk-section-layouts = Layouts and surfaces
desk-section-layouts-hint = Strip layouts, and the control surfaces of this session.
desk-section-mixers = Mixers
desk-section-mixers-hint = The mixers of this session: their names, colours and which strips each shows. Choose which ones below.
desk-section-settings = Settings
desk-section-settings-hint = Meters, analyzer, solo, audio and recording settings, and this session's appearance. Where livemix listens and its links to other machines stay as they are.
layout-reset = Reset layout
layout-reset-hint = Close all windows and restore default dock sizes.

toolbar-title = Toolbar
toolbar-hint = Choose which controls appear in the toolbar.
toolbar-hint-detail = The windows menu and warnings remain visible. Hiding transport buttons leaves keyboard shortcuts active.
toolbar-item-connection = Connection
toolbar-item-connection-hint = Server connection status and message format.
toolbar-item-clock = Buffer size
toolbar-item-clock-hint = Current buffer size and quick selection.
toolbar-item-dsp = Audio health
toolbar-item-dsp-hint = Processing load and recent audio dropouts.
toolbar-item-transport = Transport
toolbar-item-transport-hint = Playback, recording and playhead position.
toolbar-item-solo = Clear solo
toolbar-item-solo-hint = Show Clear solo while any strip is soloed.
toolbar-item-session = Session
toolbar-item-session-hint = Current session and session picker.
toolbar-item-language = Language
toolbar-item-language-hint = Interface language.

# Which desk the workspace is read on. It shares the Appearance page with the
# toolbar switches rather than standing on one of its own: both say how the desk
# looks, and both are the session's.
theme = Theme
theme-hint = Colour theme for this session.
theme-default = System
theme-dark = Dark
theme-light = Light

## Stored settings (raw.rs)

raw-global-hint = Stored machine settings. Shared across all sessions.
raw-session-hint = Stored settings for this session.
raw-session-hint-detail = Shared by everyone connected to this session.
raw-thing-hint = Stored settings.
raw-thing-hint-detail = Edit a value and save its row to apply it.
raw-empty = Nothing stored.
raw-gone = This item has been removed.
raw-save-hint = Store { $key }
raw-remove-hint = Delete { $key }
raw-reset-hint = Reset { $key } to its default
raw-remove-prompt = Delete { $key }?
raw-remove-cost = The stored value is removed and { $key } is left unset.
raw-reset-cost = { $key } always has a value, so it goes back to its default.
raw-remove = Delete
raw-invalid = Enter valid JSON.
raw-expand-hint = Expand JSON
raw-collapse-hint = Collapse JSON
raw-conflict = Changed elsewhere. Accept the new value or overwrite it with your edit.
raw-accept-hint = Discard your edit and use the new value
raw-override-hint = Overwrite with your edit
raw-json-hint = Edit as text
raw-typed-hint = Edit with a control
raw-misfit = This value is not one this setting normally holds, so it is shown as text.
raw-unset = Not set
raw-choice-prompt = Choose a value
raw-clear-hint = Clear { $key }
raw-variant-prompt = Choose a kind
raw-form-entry = Entry { $number }
raw-form-add = Add an entry
raw-form-fill = Add { $field }
raw-form-up-hint = Move up
raw-form-down-hint = Move down
raw-form-remove-hint = Remove this entry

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
# What this analyzer shows and how it reads, behind the View button on its own
# toolbar. The readings stood on a band above the plot and the settings in a
# panel below it, and both of those took height the plot is read in.
rta-view = View
rta-view-hint = Choose what the analyzer shows and how it reads
rta-view-readings = Display
rta-view-bars = Bars
rta-view-spectrogram = Spectrogram
rta-view-only = Keep at least one plot visible
rta-split = Drag to resize the plots; double-click for equal heights
rta-now = now

## Strip settings window (config.rs)

config-noun-port = port
config-noun-bus = bus
# A route from an input into a bus, which is the word the manual's glossary
# uses for it. The session menus' "Send: <name>" is a different thing -- an
# arrangement handed to another session -- and does not share this key.
config-noun-send = send
config-noun-dca = DCA
config-noun-controller = controller
# A device out in the graph, which this desk did not make and does not own. What
# it is called here is an opinion about somebody else's thing, which is why the
# field is an override rather than a name.
config-noun-node = device
config-name-reset = Clear the name and use the default one
config-node-name-hint = Leave the name empty to use the device's published name.
config-noun-track = track
config-track-name-hint = Leave the name empty to use the name of what the track taps.
config-route-name = { $from } to { $to }
config-empty = Right-click a strip's name and choose Settings.
config-gone = This { $noun } has been removed.
config-track-title = Track
config-track-audio-layout = Audio layout
config-track-audio-layout-hint = How many audio channels this track plays. None turns off audio playback and keeps MIDI.
track-recording-source = Recording source
track-recording-point = Recording insertion point
track-recording-hint = Choose where this lane records from and where along that channel its recording is picked up.
track-recording-deaf-hint = Choose where this lane records from and where along that channel its recording is picked up. The player feeds this channel past this point, so none of it reaches the recording. Pick a point after the player's feed, or move that feed earlier.
track-playback-destination = Playback destination
track-playback-point = Playback insertion point
track-playback-hint = Choose where this lane plays and where its audio joins the channel.
config-track-capture = Capture
config-track-capture-hint = What this lane records from its channel.
config-track-import = Import

# The run of square buttons at the top of a settings window, one press per
# window most nearly about the thing being edited: the row as a whole, and what
# each of its squares says.
config-related-label = Related windows
config-routes-in-hint = Open a matrix of what feeds this { $noun }
config-routes-out-hint = Open a matrix of where this { $noun } sends
config-related-feeds-hint = Open a mixer of the strips that feed this one
config-related-sends-hint = Open a mixer of the strips this one sends to
config-related-rules-hint = Open the connection rules about this { $noun }
config-related-raw-hint = Inspect this { $noun }'s stored settings
# The controller window's second stored-settings square, which opens the row of
# the port rather than the row of the controller standing beside it. Control
# port is the same words the controller's own menu uses for that row, and the
# sentence ends on them: two hints differing by a word in the middle are two
# squares nobody can pick between.
config-related-raw-port-hint = Inspect the stored settings of this controller's control port
config-related-edit-hint = Open this { $noun }'s own settings
config-related-mappings-hint = Open the mappings of this controller
# The controller window's own, rather than strip-watch-midi, which says
# "channel" or "bus" for the strip menu and the windows that share it.
config-related-monitor-hint = Show this controller's MIDI messages in Traffic
config-name = Name
config-carries = Carries
config-layout = Audio
config-layout-hint-port = Audio channels this port presents. None removes its audio endpoints; MIDI support is independent.
config-midi-enabled = MIDI
config-midi-enabled-on = On
config-midi-enabled-off = Off
config-midi-enabled-hint = Add a MIDI endpoint in Routing alongside the audio channels. The strip draws a MIDI meter while this is on.
config-layout-hint-bus = How wide the mix is. Every route in and out of the bus follows it unless it maps its channels explicitly. None leaves a bus carrying only notes.
config-channel = Channel
config-channel-hint = Channel position reported to the audio system.
config-colour = Colour
config-colour-title = Colour for this { $noun }
config-name-hint = The name and colour band for this { $noun }. Clear the colour to remove the band.
config-controller-title = Controller
config-protocol = Protocol
config-protocol-hint = Protocol used to read controls and send feedback.
config-feedback = Feedback
config-feedback-hint = Send mixer values back to motorised faders and button lights. Enabling this adds a feedback output.
config-advertise = Sharing
config-advertise-hint = Make this controller available to connected peers for mapping.
config-controller-connections = Connections
config-controller-control = Control from
config-controller-control-hint = MIDI input receiving the hardware's knobs, faders and buttons.
config-controller-feedback = Feedback to
config-controller-feedback-hint = MIDI output sending values to the hardware's motors and lights. Requires Feedback.
config-controller-no-port = None
config-signal-title = Signal
config-meter = Meter tap
config-meter-hint = Where the meter and analyzer read the signal. Before the fader shows input level; after it follows level and mute.
config-meter-hint-effects = Where the meter and analyzer read the signal. Only processing before the selected tap is included.
config-trim = Input trim
config-trim-hint = Correction applied at the head of the strip, ahead of the meter, the fader and every route.
config-output-gain = Output gain
config-output-gain-hint = Level sent to the device, applied at the very end of the strip after the fader and the effects. The meter and anything you record are unaffected.
config-balance = Balance
config-polarity = Polarity
config-analyze = Analyzer
config-insertion = Source tap
config-insertion-hint = Where this route reads the source relative to its fader and effects.
config-monitor = Monitor
config-monitor-hint = Use this output for solo listening. Other audio outputs keep playing normally while solo is active. Requires audio channels.
config-monitor-on = Dedicated monitor
config-monitor-off = Normal output
config-output-delay = Output delay
config-output-delay-hint = Hold the sound back before it reaches the device, for example to line it up with a slow display or with speakers that are further away. The meter and anything you record are unaffected.
config-report-latency = Latency compensation
config-report-latency-hint = Whether apps playing through this output are told how long the sound takes to reach the device, output delay included, so a video player can hold back the picture to match. Choose Never for an output that should not hold anything back.
config-report-latency-follow-on = Desk setting (on)
config-report-latency-follow-off = Desk setting (off)
config-report-latency-on = Always
config-report-latency-off = Never
config-latency-device = Device latency
config-latency-told = Told to apps
config-latency-effects = Effect delay
config-strip-title = Strip layout
config-strip-hint = Set the strip's width and control arrangement.
config-strip-hint-detail = Arrange controls in rows and columns. Omitted controls remain available by right-clicking the strip's name.
config-width = Width
config-width-hint = Strip width in units; the default is two. You can also drag its edge while the mixer is unlocked.
config-layout-source = Layout
config-layout-source-hint = Use a shared template or this strip's own arrangement. Template edits affect every strip using it; width stays independent.
config-layout-own = Custom
config-external-title = External
config-desktop = Desktop control
config-desktop-hint = Show volume, mute and solo controls for this strip in the desktop panel.
config-desktop-on = In the panel
config-desktop-off = Not in the panel
config-device = Virtual device
config-device-hint = Create a virtual device for this strip that applications can select by name. Without it, the strip shows up as a livemix stream, connected in Routing.
config-device-on = Virtual device
config-device-off = Routing only
config-device-unsupported-hint = { $backend } cannot publish virtual devices. This setting is saved for backends that support them.
config-disconnectable = Disconnect switch
config-disconnectable-hint = Offer a switch to disconnect this strip from its devices, on the strip and in the desktop panel. Use it for a device you take in and out of use, such as a Bluetooth headset's microphone.
config-disconnectable-on = Offered
config-disconnectable-off = Not offered
config-app-hold = Apps
config-app-hold-hint = How this strip holds the apps its connections pick up, such as a browser or a music player. Suggest points the app at this strip when it starts, and a move you make elsewhere, for example in your desktop's sound settings, stays until the app restarts or the connection changes. Enforce points the app back here whenever it is moved. Link directly connects the app without pointing it here, so it may also keep playing to your default device.
config-app-hold-suggest = Suggest
config-app-hold-enforce = Enforce
config-app-hold-link = Link directly
config-dcas = DCAs
config-dcas-hint = DCAs controlling this strip's level, mute and solo. Use + to assign one or x to remove an assignment.
config-dca-connect = Assignments
config-dca-connect-hint = Strips controlled by this DCA. Click to unassign; add assignments in each strip's settings.
config-file = File
session-file = File
settings-file = File
settings-file-hint = Export or import the desk, or reset the window arrangement.
midi-config-file = File
midi-config-file-hint = Forget this mapping.
session-file-hint = Remove this session.
# A track's menu, the one that holds both rows. Where the menu holds the
# removal alone the button carries that row's own hint instead, so it can never
# offer a row the window does not have.
config-file-import-remove-hint = Import audio into this track, or remove it.
config-remove = Remove
config-remove-prompt = Remove?
config-remove-hint = Remove this { $noun }
config-remove-cascade = This also removes the { $noun }'s routes and effects.
config-remove-cascade-track = { $count ->
        [0] This removes the empty track.
        [one] This also removes its take. The recording stays in the Library until you remove it there.
       *[other] This also removes its { $count } takes. Their recordings stay in the Library until you remove them there.
    }
config-trim-reset = Click to reset to 0 dB
config-balance-reset = Click to reset to the centre
colour-none = No colour to clear
colour-clear = Clear this colour
colour-random = Choose a random colour
colour-clear-all = Clear both colours
colour-select-open = Colour
colour-text = Text colour
# The button joined to a text field that has a default (`components::TextInput`),
# said for the fields whose default needs no explaining of its own.
input-reset-none = Already at the default
input-reset = Restore the default
# The field beside the offered numbers in a `NumberSelect`, for the one that is
# not on the list.
number-custom = Custom value
# The presses either side of a typed number (`components::NumberField`), which
# move it one step down or up.
number-step-down = Less
number-step-up = More
# What a typed number is read in, said beside the field it is typed into so that
# a number is never entered into a field that does not say what it means. A
# symbol reads the same in every language; a word does not, which is why these
# are messages rather than text in the markup.
unit-db = dB
unit-frames = frames
unit-hz = Hz
unit-ms = ms
unit-seconds = s
unit-units = units

## Plugin chains and the equalizer (strip.rs, plugins.rs, eq.rs)

fx-add-here = Add an effect here: { $position }.
fx-add-title = Add an effect: { $side }
fx-gone = This effect has been removed.
fx-bypass = Bypass
fx-engage = Engage
fx-slot-menu = Effect
fx-remove-prompt = Remove this effect?
fx-remove-cost = This removes { $effect } and its settings from the chain.
fx-remove = Remove
# The reading beside a slider, which opens as a field when it is clicked.
fx-value-type = Click to enter a value. Enter applies; Escape cancels.
# The press beside an expander's ratio, which takes the slope away and leaves a
# gate. It says the ratio it becomes, because the reading beside it is a ratio.
fx-gate = ∞:1
fx-gate-hint = Use an infinite ratio for gating. Switch off to restore the ratio setting.
fx-voice-amount = Amount
fx-voice-shift = Shift
fx-voice-carrier = Carrier
fx-voice-drive = Drive
fx-voice-sweep = Sweep
fx-key-tap = Source tap
fx-key-tap-hint = Where on the source strip this input reads
fx-key-plugin = Listen to
fx-key-plugin-hint = Feed this input from an effect earlier in this chain
fx-key-plugin-none = No effect
fx-key-plugin-gone = Removed effect
fx-key-plugin-missing = The effect this input listened to was removed, so it hears nothing.
fx-key-plugin-after = The effect this input listens to no longer comes before it, so it hears nothing.
fx-name = Name
fx-name-hint = Custom label shown on the strip.
fx-parameters = Parameters
fx-param-select-hint = { $name }, select from the menu
fx-param-reset-hint = { $name }, double-click to reset
fx-routing = Routing
fx-routing-hint = Configure this effect's channels and connections.
fx-width = Channels
fx-width-hint = Follow the strip's width, or process this effect in mono or stereo.
# The answer that follows whatever the strip is, saying what that is right now
# so the choice does not have to be read against the strip's own settings.
fx-width-follow = Follow the strip ({ $channels })
fx-width-mono = Mono
fx-width-stereo = Stereo
# Shown only when the effect runs narrower or wider than its strip, saying how
# the strip's channels reach it and come back.
fx-width-sums = Sums the strip's { $strip } channels into { $effect } for this effect, then spreads the result back across { $strip }.
fx-width-spreads = Spreads the strip's { $strip ->
        [one] single channel
       *[other] { $strip } channels
    } across { $effect } for this effect, then sums the result back into { $strip }.
# One crossing between the strip and one of this effect's ports, named by the
# two channels it joins.
fx-chain-cross = { $from } into { $to }
fx-chain-map-hint = Connect individual channels. Sources are rows; destinations are columns.
fx-ins = Inputs
fx-ins-hint = Sources feeding each input
fx-outs = Outputs
fx-outs-hint = Destinations for each output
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
toolbar-player = Open the Player
window-library = Library
window-levels = Input levels
toolbar-library = Browse every recording
toolbar-levels = See what reaches every strip, even while it is muted or faded down
levels-inputs = Inputs
levels-buses = Buses
levels-outputs = Outputs
levels-muted = Muted
levels-empty = No strips yet.
tracks-source-none = No tap
toolbar-clear-solo = Clear solo
toolbar-clear-solo-hint = Clear all solo selections

# The tracks window: the transport across the top, then a lane per track.
# The project bar above the transport: which project this is, starting and
# opening one, and the two ways of saving it.
tracks-project-hint = The project you are working in. Opens starting, opening and saving projects.
tracks-project-none = No project
tracks-project-unnamed = Unnamed project
tracks-project-prompt = Project
tracks-project-save = Save
tracks-project-save-copy = Save a copy
tracks-project-copy-prompt = Save a copy
tracks-project-copy-name = New project name
tracks-project-copy-placeholder = New project name
tracks-project-copy-save = Save
tracks-project-export-file = Export project file
tracks-project-export-file-hint = Save what is on the timeline as a project file, to keep or to bring to another desk.
tracks-project-export-file-failed = Could not write the project file.
tracks-project-export-file-unnamed = Project
tracks-project-import-file = Import project file
tracks-project-import-file-hint = Make a new project from a project file. No saved project is replaced.
tracks-project-save-failed = Could not save the project. Give it a name and try again.
tracks-project-new = New project
tracks-project-new-prompt = Start a new project?
tracks-project-new-cost = This clears everything on the timeline. Any changes you have not saved will be lost. Saved projects and recordings are kept.
tracks-project-new-action = New project
tracks-project-new-cost-keep = This takes every take off the timeline and keeps the tracks. Any changes you have not saved will be lost. Saved projects and recordings are kept.
tracks-project-new-keep-layout = Keep the track layout
tracks-project-new-keep-layout-hint = Start the new project with the same tracks, set up as they are now, but with no takes on them.
tracks-project-new-recording = Stop recording before starting a new project.
tracks-project-new-refused-recording = Stop recording before starting a new project. Starting one now would take the timeline away from the take being recorded.
tracks-project-new-refused-failed = Could not start a new project.
tracks-project-open = Open project
tracks-project-close = Close project
tracks-project-close-hint = Clear the timeline and leave no project open. The Library then shows the recordings that belong to no project.
tracks-project-close-none = No project is open.
tracks-project-close-prompt = Close { $name }?
tracks-project-close-cost = This clears everything on the timeline. Any changes you have not saved will be lost. The project and its recordings are kept.
# The Edit and View menus standing beside the project in the same bar: the
# commands that act on the whole timeline, rather than on whatever the pointer
# is over. The short names are what the menu row reads; the sentences beside
# them are what hovering says.
tracks-menus-label = Project and editing
tracks-edit = Edit
tracks-edit-hint = Undo, cut, copy and paste
tracks-view = View
tracks-view-hint = Snapping, following and how much you can see
tracks-undo-name = Undo
tracks-redo-name = Redo
tracks-cut-name = Cut at the playhead
tracks-remove-name = Remove
tracks-copy = Copy
tracks-copy-hint = Copy the selected takes
tracks-paste = Paste
tracks-paste-hint = Put the copied takes at the playhead
tracks-select-notes = Select all notes
tracks-select-notes-hint = Select every note in the take you are editing
tracks-clear = Clear the selection
tracks-clear-hint = Leave nothing selected
tracks-snap-name = Snap
tracks-follow-name = Follow the playhead
tracks-grid-hint = How far apart the lines takes are placed against sit
tracks-export-hint = Write every track out as a file
tracks-export-takes-hint = Write the selected takes out as files
tracks-play = Play
tracks-stop = Stop
tracks-record = Record
tracks-rewind = Back to the start
tracks-cut = Cut the selected take at the playhead
tracks-tool = Tool
tracks-tool-drag = Drag
tracks-tool-drag-hint = Select and move takes
tracks-tool-cut = Cut
tracks-tool-cut-hint = Split a take at the pointer and move the playhead there
tracks-tool-paint = Paint
tracks-tool-paint-hint = Drag to create an empty MIDI take
tracks-paint-refused = Could not create a take. Check the recordings folder in Settings > Tracks.
tracks-remove = Remove the selected take
tracks-remove-track-recording = Stop recording before removing this lane.
tracks-remove-takes-prompt = { $count ->
        [one] Remove this take?
       *[other] Remove { $count } takes?
    }
tracks-remove-takes-cascade = { $count ->
        [0] The recordings stay in the Library.
        [one] One selected take is the only one using its recording. The recording stays in the Library until you remove it there.
       *[other] { $count } selected takes are the only ones using their recordings. The recordings stay in the Library until you remove them there.
    }
tracks-export = Export tracks
tracks-export-takes = Export takes
tracks-arm = Arm this track
tracks-arm-silent = Can't arm: the source has { $from ->
        [1] one channel
       *[other] { $from } channels
    } and this track { $to }, so nothing would be recorded. Press "Can't record" beside the name to choose how to fit them.
# Why arming this track would be pointless: the player is feeding the channel
# somewhere the track's own recording point never reads.
tracks-arm-deaf = The player feeds this channel past the point this track records from, so none of it would reach the recording. Move the player's feed earlier, or this track's recording tap later.
# The lane's own two switches, and deliberately not the channel's: muting a
# channel takes what is live on it away with the takes, while the desk's solo
# selects audio for listening without changing playback. Both say "this track"
# so that the button on a lane head cannot be read as the mixer's.
tracks-mute = Silence this track's playback
tracks-solo = Listen to this track alone, silencing the other tracks
tracks-take-mute = Mute this take and play any take beneath it
tracks-take-mute-recording = Stop recording before muting this take.
tracks-add = Add a track
tracks-gain = Playback level
tracks-gain-label = LVL

# What a track records off the channel it taps. A channel carries one or the
# other, so only that one can be chosen there; a mix carries both at once, and a
# track on one can take a recording of each. The one that is lit is what would
# be recorded now, so a track set to both on a channel that only has audio shows
# audio.
tracks-capture-both = Record audio and MIDI as separate takes
tracks-capture-both-label = Both
tracks-capture-audio = Record audio only
tracks-capture-audio-label = Audio
tracks-capture-notes = Record MIDI only
tracks-capture-notes-label = MIDI

tracks-source-missing = Channel unavailable
tracks-take-title = { $track } at { $at }, { $len } long
tracks-take-shadowed = The dimmed part will not be heard; a take stacked in front of it plays there instead.
tracks-library-take-ghost = New take


# The sections of a track's own menu, and of a take's.
tracks-menu-playhead = Playhead

# Where a lane is heard, as opposed to where it records from. The two are the
# same until you say otherwise, which is what this says.
tracks-feed-tap = Recording source

# A take that cannot be played where its lane is heard, and the two ways out.
tracks-take-mismatch = Recorded with { $take } channels; this track plays { $track }
tracks-tap-mismatch = Recording tap has { $take } channels; this track records { $track }
tracks-feed-mismatch = This track plays { $take } channels; its feed has { $track }
tracks-take-rate-mismatch = Recorded at { $take } Hz; playback is { $graph } Hz. This take is silent because livemix does not resample recordings.
tracks-take-users-hint = { $count ->
        [one] Only this take uses the recording. Removing this take keeps the file in the Library until you remove it there.
       *[other] { $count } takes use this recording. Removing this take keeps the file.
    }
tracks-take-copy-path = Copy recording path on the server
tracks-take-reveal = Open the recording's folder on the server
tracks-take-name = Name
tracks-take-name-hint = Renaming a take does not rename or move its file.
tracks-import = Import a WAV or FLAC at the playhead. Sample rate and format are preserved.
tracks-settings-open = Open this track's settings
tracks-fold-refuse = Keep audio silent at mismatched channel counts on this track
tracks-fold-refuse-label = Don't play
tracks-fold-refuse-record = Record nothing at mismatched channel counts on this track
tracks-fold-refuse-record-label = Don't record
tracks-fold-down = Sum channels to fit the narrower destination
tracks-fold-down-label = Sum down
tracks-fold-up = Repeat channels to fill the wider destination
tracks-fold-up-label = Spread across
tracks-silent-record = Records nothing: the source has { $from ->
        [1] one channel
       *[other] { $from } channels
    } and this track { $to }. Press to choose how to fit them.
tracks-silent-play = Plays nothing: this track has { $from ->
        [1] one channel
       *[other] { $from } channels
    } and its destination { $to }. Press to choose how to fit them.
tracks-silent-record-label = Can't record
tracks-silent-play-label = Can't play

# The settings page: where recordings are written.
tracks-title = Tracks
tracks-directory-hint = Where recordings are written.
tracks-directory-hint-detail = Audio is recorded as 32-bit float WAV at the current sample rate. MIDI recordings store events separately.
tracks-directory = Recordings folder
tracks-directory-detail = Leave empty to use the default folder.
tracks-directory-default = Chosen by livemix
tracks-directory-reset = Use the default recordings folder
tracks-directory-browse = Choose a folder on the desk's computer
tracks-directory-in-use = In use
tracks-directory-in-use-hint = Recordings folder on the server.
tracks-directory-pinned-hint = Set by the --recordings command line option, so it cannot be changed here. Start livemix without it to use the folder saved here.
tracks-directory-none = Unavailable: this machine has no data directory
peaks-directory = Waveforms folder
peaks-directory-detail = Leave empty to use the default folder. Waveforms are made from the recordings, so a new folder fills again as they are shown, and the old one is left as it was.
peaks-directory-default = Chosen by livemix
peaks-directory-reset = Use the default waveforms folder
peaks-directory-browse = Choose a folder on the desk's computer
peaks-directory-in-use = Waveforms in use
peaks-directory-in-use-hint = Waveforms folder on the server.
peaks-directory-pinned-hint = Set by the --peaks command line option, so it cannot be changed here. Start livemix without it to use the folder saved here.
peaks-directory-none = Unavailable: this machine has no data directory
# The zoom menu, opened by right-clicking the reading that says how much of the
# timeline is on screen. The zoom itself stays continuous — the wheel moves it by
# a proportion per notch — and these are the handful worth being able to *ask*
# for by name, since spinning from a take to a set is a dozen notches.
tracks-zoom = Zoom
tracks-zoom-hint = Visible time span. Scroll to zoom; right-click for presets.
tracks-zoom-span = Show
tracks-zoom-fit = Fit all takes
tracks-take-format = Keep new takes as
tracks-take-format-hint = FLAC takes about half the space and sounds the same. Compressed after Stop records a WAV and compresses it once it stops; recorded compressed writes the FLAC as it records, and cuts off anything louder than full scale.
tracks-take-format-wav = WAV
tracks-take-format-flac-after-stop = FLAC, compressed after Stop
tracks-take-format-flac-recorded = FLAC, recorded compressed
tracks-zoom-focus = Zoom around
tracks-zoom-focus-hint = Point that stays fixed while zooming.
tracks-zoom-focus-playhead = The playhead
tracks-zoom-focus-pointer = The pointer
tracks-return-toggle = Return to the playback start position on stop
tracks-return = Return on stop
tracks-return-hint = Return to where playback began when stopped.
toolbar-dsp-window = Inspect audio timing and dropouts
toolbar-inspector = Inspect devices, ports and properties
toolbar-raw = Inspect stored settings
toolbar-logs = View server logs
toolbar-keyboard = Play the virtual MIDI keyboard
toolbar-midi = View and edit MIDI mappings
toolbar-midi-monitor = View incoming MIDI messages
toolbar-controllers = Set up MIDI controllers
toolbar-controls = List every control on the desk
# The mapping window. What a row says, and the two fields it lets you correct.
midi-add = Add a mapping
midi-add-hint = Add a MIDI mapping manually.
midi-mappings-empty = No mappings. Right-click a mixer control, choose Learn, then move a hardware control.
# A person's channel numbers start at one. Livemix's start at zero, because that
# is what is on the wire; this is the one place the two are reconciled, and it is
# reconciled towards the manual on somebody's desk.
# The same, for a row standing under a heading that has already named the
# controller.
# The heading over a run of mappings whose controller this desk no longer holds.
midi-filtered = Showing only
midi-group-gone = No controller
midi-group-unchosen = No controller chosen yet
midi-reads-controller = controller { $number } on channel { $channel }
midi-reads-note = note { $number } on channel { $channel }
# What a mapping listens for, set by hand. Learning needs the device to hand;
# this is for a manual, or for fixing one that answers to the wrong thing.
midi-trigger-note = Note
midi-trigger-controller = Control change
midi-trigger-note-hint = Match a note or a control-change message.
midi-trigger-channel-hint = MIDI channel to match, from 1 to 16.
midi-trigger-number-hint = The control number this listens for.
midi-trigger-note-number-hint = Note to match. Middle C (60) is labelled C4 here; some devices call it C3. Playing a key highlights it.

midi-mode = Value mode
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
midi-mode-absolute-hint = Use the hardware's position as the mixer value. For faders and knobs with fixed travel.
midi-mode-toggle-hint = Each press switches the control on or off. Releases are ignored.
midi-mode-momentary-hint = On while held; off when released.
midi-mode-relative-twos-hint = Endless encoder: +1 sends 1; -1 sends 127. Match the hardware's encoding.
midi-mode-relative-signed-hint = Endless encoder: +1 sends 1; -1 sends 65. Match the hardware's encoding.
midi-mode-relative-offset-hint = Endless encoder: 64 is neutral; higher values increase and lower values decrease.
# Only offered where the control has a travel to catch up across. Both of these
# are answers to the same question: the controller and the mix disagree about where
# the control is, and something has to give.
midi-takeover = Takeover
midi-takeover-hint = How the hardware catches up when its position differs from the mixer value.
midi-takeover-now = Jump to hardware position
midi-takeover-pickup = Wait until positions match
midi-takeover-scale = Move gradually toward hardware position
midi-clear = Remove
midi-clear-hint = Remove this mapping. The mixer value stays unchanged.
midi-clear-prompt = Remove this mapping?
midi-clear-cost-of = This mapping will no longer control { $control }. To restore it, learn or create it again.
midi-clear-action = Remove
# The same cost said without naming the control, for the window that is already
# headed by it.
midi-clear-cost = This mapping will no longer control the mixer. To restore it, learn or create it again.
# The switch on a mapping's row. A mapping fighting another one is a thing to
# try rather than a thing to commit to by deleting the work it took to make.
midi-enabled-hint = Enable this mapping. Disabled mappings keep their settings.
# The press that opens one mapping's own form.
midi-configure-hint = Open this mapping's settings.
# Shown on a row whose mapping reaches only part of its control's travel. The
# two numbers are on the control's own scale, which is what the strip under the
# control is drawn against.
midi-narrowed = { $low } to { $high }
midi-narrowed-hint = Limited control range. Right-click the control and choose Edit range to adjust it.
midi-orphaned = { $count ->
        [one] One mapping to a removed controller
       *[other] { $count } mappings to a removed controller
    }
midi-orphaned-hint = Some mappings refer to a missing controller.
midi-orphaned-hint-detail = Choose a replacement controller for each group to reconnect its mappings.
midi-reattach = Assign to
# One question asked both ways round, so it is worded both ways round: the same
# verb every route in livemix is described with, ends swapped.
window-routing-port = Routing: { $direction } { $name }
window-routing-bus = Routing: { $name }
window-routing-effect = Routing: { $kind } on { $host }
window-routing-chain = Routing: effects on { $host }
window-settings = Settings
window-config = Edit
window-config-target = Edit: { $name }
window-config-gone = Removed { $noun }
window-dsp = DSP health
window-inspector = Inspector
window-inspector-open = Show what the graph publishes
window-rules = Rules
window-rules-port = Rules: { $name }
window-rules-link = Rule: { $name }
window-rules-device = Rules reaching: { $name }
window-rules-crossing = Rules between: { $device } and { $name }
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
window-controls = All controls
controls-search = Search
controls-search-hint = Find a control by its name, its strip or effect, or its address
controls-family = Show
controls-family-all = Everything
controls-family-desk = Desk
controls-none = Nothing on the desk has controls yet.
controls-none-found = No controls match.
controls-send = { $port } to { $bus }
controls-crossing-ends = { $route } ({ $from } to { $to })
controls-crossing-all = all
controllers-local = Local controllers
controllers-local-hint = Create controllers and connect their MIDI input and feedback ports.
controllers-remote = Shared by other machines
controllers-remote-hint = Use controllers shared by connected peers. Their MIDI arrives over the network.
controllers-add = Add a controller
controllers-add-hint = Add a controller, then configure its MIDI connections.
controllers-none = No controllers yet.
controllers-none-remote = No shared controllers available.
# The row's own name, which is a press rather than a field: a controller is
# renamed where everything else about it is set, and named here only to be
# picked out and gone to.
controllers-narrow-hint = Show this controller on its own. Press again to show all of them.
# The menu a controller opens wherever it is named: the controllers page, the
# mappings window's group headings, and the traffic window's list and log. Every
# row is somewhere to go, and what changes a controller is changed there. Named
# for where each one lands, since the controller is already the subject of the
# menu and saying so again in every row says nothing.
controller-menu-controllers = In Controllers
controller-menu-config = Settings
controller-menu-mappings = In Mappings
controller-menu-traffic = In Traffic
# The controller's own stored row, which belongs with the rows above it rather
# than with the two ports below: it is there whether or not the controller has
# ports at all. Named without a colon and without the word controller, because
# the controller is the menu's subject and because "Stored: controller" sat
# directly above "Stored: control port" and could not be told from it at a
# glance -- read in the running app, where seven letters ran on together.
controller-menu-raw = Stored settings
# The last two rows land on one of the controller's own ports, worded the way
# the window they open titles itself. A controller shared by another machine has
# no ports here and gets neither row.
controller-menu-raw-control = Stored: control port
controller-menu-raw-feedback = Stored: feedback port
controller-menu-open = Open this controller's menu
controllers-mappings-hint = Show what answers to this controller, in the Mappings window.
controllers-config-hint = Edit this controller's settings
controllers-device-failed = The device refused this connection. Open the matrix to try another device or connection.
controllers-device-absent = Device not connected. Plug it back in, or open the matrix to pick another device.
controllers-remove-hint = Remove this controller and its ports
controllers-remove = Remove
controllers-remove-prompt = Remove this controller?
controllers-remove-cost = { $mappings ->
        [0] This removes its ports.
        [one] This removes its ports. Its mapping needs a replacement controller in Mappings.
       *[other] This removes its ports. Its { $mappings } mappings need a replacement controller in Mappings.
    }
controllers-reorder-hint = Drag to reorder
controllers-from = From { $machine }
controllers-listen-hint = Add this shared controller for use in local mappings.
controllers-drive-hint = Send feedback to this controller's motors and lights. Only one machine can send feedback at a time.
controllers-drive-taken = Another machine is sending feedback to this controller.
window-session = Session
window-session-target = Session: { $name }
window-fx-plugin = { $kind }: { $name }
window-fx-plugin-gone = Removed effect
window-clear-filter = Show everything
window-tools-label = Window tools
window-dock = Dock
window-float = Pop out
window-maximize = Fill the workspace
window-restore = Restore window size
window-restore-layout = Restore default window position
window-close = Close
# The bar under a window's title, which carries the menus of whatever the
# window is showing.
window-bar-label = Window menus
window-resize-dock = Resize dock
# The divider between two boxes down one side of the workspace. What it moves is
# the seam the two of them share, so it is described as dividing rather than as
# resizing either one.
window-resize-stack = Drag to resize these panels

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
routing-open = Show individual channels
routing-close = Collapse channels
# And the same press with nothing behind it, which the patchbay draws greyed
# rather than leaving out: a mono channel, or a device publishing one port, is
# already the whole of what a row stands for.
routing-open-none = Only one channel
# And the press beside it that reveals the effects running on that channel,
# which are drawn as the strip's own effects rail draws them.
routing-show-fx = Show the effects on this channel
routing-hide-fx = Hide the effects on this channel
# A crosspoint where there is no route to be made. The first is the general
# case; the other two are the two the model refuses outright.
routing-void = These endpoints cannot be connected.
routing-void-signal = Audio and MIDI cannot connect here. Use a bus with a synthesizer to turn MIDI into audio.
# One mark with one meaning: nothing will ever arrive on this mapping. The
# three reasons differ; what to do about them does not.
midi-deaf-unchosen = No controller chosen yet. Click to choose one in this mapping's settings.
midi-deaf-gone = Controller removed. Create or select a replacement in Controllers, then reassign these mappings.
midi-deaf-unjoined = No MIDI input connected. Connect one in Controllers.
midi-deaf-protocol = No connection uses this mapping's protocol. Check the controller's settings.
midi-listen-no-controller = Nothing to listen to yet. Add a controller in Controllers first.
midi-listen-no-input = No controller has a MIDI input connected. Connect one in Controllers.
midi-listen-unplugged = Every controller's MIDI input is unplugged or refused. Plug one in, or check Controllers.
midi-monitor-clear-state-hint = Clear remembered control positions. Logged messages are kept.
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
address-field-pick-label = Choose
address-group-desk = Desk
address-group-effects = Effects
address-field-strip = Strip
address-field-control = Control
address-field-hint = Enter a control address or choose a control from the list.
# What a connection or a trigger speaks. Shared by the controllers page and
# the mapping form, so one protocol is spelled one way.
midi-protocol-raw = Raw MIDI
midi-protocol-mcu = Mackie Control
midi-trigger-mcu-group = Section
midi-trigger-mcu-group-hint = Hardware section containing the control.
midi-trigger-mcu-kind = MCU control
midi-trigger-mcu-kind-hint = Named control within the selected section.
midi-trigger-mcu-strip = Strip
routing-add = Add
routing-add-input = Input
routing-add-output = Output
routing-add-midi = MIDI
routing-add-bus = Bus
routing-add-midi-bus = MIDI bus
# A crosspoint between a port and a controller, which is a connection rather than a
# route: what it holds is which protocol the controller reads that port as.
routing-void-control = Control ports drive mappings and cannot carry a mixer route.
# The crossings the machine takes no part in. A device is not a channel of this
# desk, so what is refused is the pairing rather than the route: there is no
# route here to be refused.
routing-void-devices = Connect external devices through a livemix input and output, or use another patchbay.
routing-void-device = Devices connect through livemix input and output ports.
routing-void-capture = Use a livemix input to receive device audio or MIDI.
routing-void-playback = Use a livemix output to send audio or MIDI to a device.
routing-void-side = This port routes in the opposite direction.
routing-void-key = This detector already reads its strip by default.
routing-void-notes-key = Feed the instrument through its chain. Send a MIDI input to a bus with a synthesizer.
routing-void-tap = Routing this effect back to its host would create feedback.
# A bus takes its sources part-way through the cycle, and only the input
# channels have been read by then.
routing-void-tap-bus = Only effects on input channels can feed a bus.
routing-void-feed-back = An effect can only feed one that comes after it in the same chain.
routing-void-feed-across = An effect can only feed effects in its own chain.
routing-only-effect = Only this effect
routing-line-config = Settings
# On this desk's own port, the rules written on it. On a device, every rule that
# catches it, which may be written on any number of ports.
routing-line-rules = Rules on this port
routing-line-rules-device = Rules on device
routing-cell-rules = Show rules
routing-cell-prompt = { $device } and { $name }
routing-watch-midi = Show this device's MIDI messages in Traffic
routing-watch-midi-on = Watch in Traffic
routing-watch-midi-off = Stop watching
routing-line-inspect = Inspect device
routing-line-remove = Remove
# Asked before a line is unmade, which cannot be pressed again to undo.
routing-line-remove-prompt = Remove `{ $name }`?
routing-line-remove-cost = This also removes all its routes. It cannot be undone.
# A bus stands on both axes, so unmaking one takes a row and a column.
routing-line-remove-bus-cost = This also removes all routes into and out of the bus. It cannot be undone.
# The one kind on the bar that is not this desk: what the machine publishes,
# which is where a signal enters livemix and where it leaves. Two words rather
# than one, because a device is a source on the way in and a destination on the
# way out and the axis is what says which.
routing-show-sources = Devices feeding this desk
routing-show-sinks = Devices this desk feeds
routing-show-inputs = Inputs
routing-show-outputs = Outputs
routing-show-control = Controls
routing-show-feedback = Feedback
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
routing-unreachable = No connections possible from the visible rows
# Who made the thing, which is a third question after what kind of thing it is
# and what it carries. Everything livemix provides is one side of this: the desk
# itself, and the instruments the program supplies. Anything the machine offers
# from outside -- a keyboard on a cable, another program's ports, another
# machine's -- is the other.
routing-show-internal = Mixer and built-in instruments
routing-show-external = External devices
routing-show-internal-short = Int
routing-show-external-short = Ext
# What stands on a kind switch that is on but has nothing left to show, because
# everything of that kind is livemix's own and the side is set to hide it. The
# switch keeps its setting so that turning the origin back on brings back exactly
# what was there.
routing-origin-hidden = Hidden by the internal-device filter
# What one effect is called where it is named away from the channel it runs on,
# which is the menu alone: on an axis the head above it already says the strip.
routing-effect = { $kind } on { $host }
routing-in-chain = In the chain
routing-in-chain-hint = Connect this effect port to its host strip. Enabled outputs are summed into the chain.
# The chain itself, standing on an axis of the matrix so that a port can be
# joined to it the way it is joined to anything else. It carries whatever the
# strip carries, so it is as wide as the strip is.
routing-chain = In chain
routing-void-chain = A strip's chain connects only to effects on that strip.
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

graph-inspect = Inspect device properties

## Link rules (rules.rs)

rules-add = Add a port rule
rules-add-hint = Add an empty port rule. It connects the ports it names to this one channel.
rules-add-device = Add a device rule
rules-add-device-hint = Add an empty device rule. It connects whole devices to this strip, spreading their channels over it.
rules-devices-heading = Devices
rules-layout = Layout
rules-layout-hint = How a device's channels are spread over this strip.
rules-layout-auto = Auto
rules-layout-auto-hint = Pair channels in order. A mono device feeds both sides of a stereo strip, and a mono strip hears every channel.
rules-layout-from = From channel { $channel }
rules-layout-from-named = From channel { $channel } ({ $name })
rules-device-detail-open = Show the devices this rule connects now ({ $count })
rules-device-detail-close = Hide the devices this rule connects
rules-device-matches = Devices now ({ $count })
rules-device-matches-hint = Devices this rule names now, and where each of their channels goes. Set channels by hand to turn one device into port rules you can change one channel at a time.
rules-device-matches-none = No devices with audio match this rule.
rules-detail-wire = { $from } -> { $to }
rules-detail-taken = Port rules on this strip connect this device instead.
rules-detail-unwired = Nothing is connected with this layout.
rules-remap = Set channels by hand
rules-remap-hint = Replace this device's connections with port rules, one per channel, which can then be changed one at a time.
rules-overridden = Port rules on this strip connect { $device } instead.
rules-partial = Connects { $used } of the { $of } channels of { $device }.
rules-dormant = This strip has no audio, so this rule connects nothing until it has.
rules-channel-absent = Channel unavailable. Its rules are kept until it returns.
rules-no-port = Port removed. Choose another port in Routing.
rules-narrowed-none = No rules match this. Clear the filter above to see them all.
rules-crossing-none = No rule makes this connection. Press the crossing in Routing to make one, or clear the filter above to see every rule.
rules-crossing-off = Disabled, so it does not make this connection.
rules-crossing-taken = Port rules on this strip connect this device instead, so this rule does not make this connection.
rules-empty = Write a rule, for example: node.name = "Scarlett 2i2" and port.name ~ "^capture_"
rules-enabled-hint = Connect matching ports. Disable to keep the rule without its connections.
rules-disabled-hint = Disabled, so no connections are made. Enable to connect matching ports.
rules-detail-open = Show the ports this rule matches now ({ $count })
rules-detail-close = Hide the ports this rule matches
rules-detail-invalid = Fix the rule to see what it matches
rules-reapply-hint = Recreate this rule's connections
rules-remove-hint = Remove this rule, and every link it made
rules-matches = Matches now ({ $count })
rules-matches-hint = Currently matching ports. Use + beside a property to narrow the rule. Unplugged devices can still have saved rules.
rules-matches-none = No ports match this rule.
rules-filter-input = Input, connected from the outputs of devices. Show only this port's rules.
rules-filter-output = Output, connected to the inputs of devices. Show only this port's rules.
rules-showing-port = Rules on
rules-showing-device = Rules reaching
rules-showing-link = One rule on
rules-showing-crossing = Rules connecting
rules-showing-crossing-name = { $device } and { $name }
rules-showing-gone = Narrowed to
rules-showing-gone-name = something that has been removed
rules-link-failed = The device refused this connection. Press the button beside it to try again. See Log for why.
rules-links-itself = The app at the other end connects here by itself, so this rule is not needed. You can remove it and let the app keep the connection.
rules-exclusive-off-hint = Make this rule exclusive: livemix takes down every other connection on what it matches, and keeps matching apps on this strip.
rules-exclusive-on-hint = Exclusive: livemix takes down every other connection on what this rule matches. Press to allow other connections again. Connections already taken down are not restored.
rules-also-linked = { $node } is also connected to { $places }.
rules-also-unnamed = something unnamed
rules-also-not-device = Turn on Virtual device in this strip's settings so the app can be moved here.
rules-also-refuses = The app does not let itself be moved, so make this rule exclusive to take the other connections down.
rules-also-partial = This rule connects only some of its channels, so it is not moved here.
rules-also-link-directly = Apps is set to Link directly on this strip, so it is not moved here.
rules-also-exclusive = Make this rule exclusive to take the other connections down.

## Graph inspector (inspector.rs)

inspector-hint = Devices, ports and their published properties.
inspector-hint-detail = These are the properties a rule can name.
inspector-empty = Nothing is in the graph yet.
inspector-open-hint = Show properties and ports
inspector-properties = Properties
inspector-ports = Ports
inspector-no-ports = No ports.
inspector-add-condition = Narrow the rule by this property
inspector-whole-hint = Show this device in Inspector
inspector-node-aside = id { $id }, { $ports } ports
inspector-port-aside = id { $id }, { $direction }

inspector-filter = Matching
inspector-filter-hint = Filter devices and ports with a connection rule.
inspector-filter-placeholder = node.name = "Scarlett 2i2"
inspector-filter-none = Nothing in the graph matches this rule.
# Giving that rule to a channel, which is what keeping one means: the rule is
# tried out here and lives on a channel, so the press that moves it there is
# joined to the field it was written in.
inspector-wire = Add this rule to a channel
inspector-wire-prompt = Destination channel
inspector-wire-hint = Save this rule on the chosen channel. Matching devices connect automatically when available.
inspector-wire-side = Channel on { $name }
inspector-wire-back = Back to channels

inspector-bookkeeping = Identifiers
inspector-bookkeeping-hint = Show internal object identifiers, which can also be used in rules.
inspector-view = View
inspector-view-hint = Choose what the list shows
inspector-menus-label = Inspector menus

## Expandable sections (expander.rs)

expander-open = Show details
expander-close = Hide details

## Server log (logs.rs)

logs-empty = No log entries match the level and search.
logs-count = Showing { $shown } of { $kept } lines
logs-missed = { $missed } earlier lines are no longer kept here. They are in the files.
logs-jump-missing = That entry is no longer kept here. It is in the files.
logs-level = Level
logs-level-hint = Minimum log severity. Applies immediately to the server and all connected browsers.
logs-level-cost = Debug and Trace logging can cause audio dropouts.
logs-level-cost-detail = These levels log from the audio thread. Use them briefly for troubleshooting, then return to Info or above.
logs-level-error = Error
logs-level-warn = Warning
logs-level-info = Info
logs-level-debug = Debug
logs-level-trace = Trace
logs-search = Search
logs-search-hint = Filter by message or component name
logs-follow = Follow
logs-follow-hint = Scroll with new entries. Scrolling up pauses; returning to the bottom resumes.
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
midi-add-device-hint = Add a device and create its connection rule.
midi-add-device-none = All available devices are listed. Use a rule to match another device.
# The two headings the list is separated under, drawn only when there is
# something on both sides of the line: a machine with nothing but hardware to
# offer reads better as one list than as one list under a heading.
midi-add-device-own = Provided by livemix
midi-add-device-hardware = Hardware

# What this window is listening to, which is now two things: the ports
# controllers own, and the channels somebody attached from a strip.
midi-devices-title = Listening to
midi-devices-none = No sources. Connect a controller or choose Watch in Traffic on a MIDI strip.
midi-devices-detach-hint = Stop watching this channel
midi-devices-listening = Listening
midi-devices-unplugged = Not plugged in
midi-devices-linked = Connected through a peer

midi-monitor-no-controls = Messages received, but no control values.
midi-monitor-empty = No messages from this source yet.
midi-monitor-empty-all = No events.
midi-monitor-count = Showing { $shown } of { $kept } events
midi-monitor-missed = Some earlier messages are no longer kept.
midi-monitor-source-count = { $count } messages
midi-monitor-only-hint = Show only this one. Press again to show everything.
midi-monitor-clear = Clear log
midi-monitor-clear-hint = Clear all events from the log.
midi-monitor-menus-label = Traffic menus
midi-monitor-log = Log
midi-monitor-log-hint = What is kept, and whether messages are recorded.
midi-monitor-view = View
midi-monitor-view-hint = How messages are shown.
# On a log line, naming what the desk did with the message.
midi-answered-hint = This message changed the control. Click to open its mapping.
midi-answered-off-hint = This mapping is disabled. Click to edit it.
midi-monitor-logging = Logging
midi-monitor-logging-hint = Record incoming MIDI messages in the log. Applies to all connected browsers.
midi-monitor-follow = Follow
midi-monitor-follow-hint = Scroll with new messages. Scrolling up pauses; returning to the bottom resumes.
midi-monitor-system = System message { $status }
midi-monitor-unreadable = Not MIDI 1.0
midi-monitor-raw = Raw MIDI
midi-monitor-raw-hint = Display Mackie Control messages as raw MIDI. Message bytes are always shown.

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
toggle-unadopted = External connection. Click to save a rule that restores it when the device reconnects.
toggle-connected = Connected: click to disconnect
toggle-disconnected = Not connected: click to connect

## Toolbar / shared

dismiss = Dismiss

# sockel's own wording where livemix's differs: a dialog is dismissed, not closed.
sockel-dialog-close = Dismiss

confirm-hint = Click outside to cancel.
settings-reset-hint = Double-click to restore the default

# The mark a recording wears once one of its controls fails (ui/problem_mark.rs).
problem-mark-view-log = See the full error in the log

# What some audio is, wherever it is shown: a take's file, and the signal a lane
# records. One set of names, because they are one set of facts.
format-rate = Rate
format-rate-value = { $rate } Hz
format-channels = Channels
format-samples = Samples
format-timestamp-rate = Timestamp rate
format-events = Events
format-midi-events = MIDI 1.0 events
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

# What any picker says when it has nothing in it, instead of opening onto its
# title alone (select.rs). One line for every picker; the window around it says
# what the picker is for.
select-empty = Nothing to choose from yet.

## Errors (error.rs Message)

err-websocket = Connection lost; reconnecting. Check your network if it does not return.
err-reading-viewport = Reading viewport
err-positioning-menu = Positioning menu
err-decoding-state = Decoding state update
err-decoding-samples = Decoding output samples
err-updating-plugins = Updating plugin chain
err-updating-config = Updating channel configuration
err-setting-autostart = Setting desktop autostart
err-restarting = Could not restart livemix
err-autostart-unsupported = Desktop autostart is unavailable
err-autostart-executable = Could not resolve the executable for desktop autostart
err-autostart-directory = Could not create the desktop autostart folder
err-autostart-writing = Could not write the desktop autostart entry
err-autostart-removing = Could not remove the desktop autostart entry
err-autostart-failed = Could not change desktop autostart
err-restoring-retired-take = Restoring retired take
err-removing-retired-take = Removing retired take
err-removing-retired-takes = Removing retired takes
err-updating-mix = Updating mix state
err-removing-track = Could not remove that track. Stop its recording first, or choose another track.
err-editing-takes = Some takes could not be changed because they are still recording.
err-joining-takes = Choose adjacent, finished takes from the same lane.
err-cutting-take = This take could not be cut at that position. Choose a point inside a finished take.
err-undo-partial = Undo partially applied; try Undo again to retry the remaining changes
err-undo-nothing = Undo made no changes; make an edit before trying Undo
err-redo-partial = Redo partially applied; try Redo again to retry the remaining changes
err-redo-nothing = Redo made no changes; make an undone edit before trying Redo
err-updating-port = Updating port
err-updating-bus = Updating bus
err-updating-routing = Updating routing
err-updating-graph-links = Updating graph links
err-saving-layout = Saving mixer layout
err-updating-session = Updating session
err-joining-session = Could not join that session. It may have been removed; choose another session.
err-sending-to-session = Could not send this arrangement. The destination session may have been removed.
err-removing-session = Could not remove that session. It may already have been removed.
err-removing-default-session = The default session is always available and cannot be removed.
err-updating-session-settings = Could not update that session. It may have been removed.
err-forcing-quantum = Setting the graph quantum
err-importing = Importing a take
err-import-no-directory = Import needs a recordings folder
err-import-invalid-take = The file is not a supported take
err-import-no-lane = The destination lane no longer exists
err-import-failed = Import failed on the server
err-painting = Drawing a take
err-placing-library-take = Could not place that library recording on the track.
err-reading-logs = Reading the log
err-listing-folders = Listing folders
err-listing-controls = Listing the desk's controls
err-exporting-desk = Exporting the desk
err-importing-desk = Importing a desk
folder-picker-reading = Reading folders...
folder-picker-unreadable = This folder cannot be read.
folder-picker-empty = No folders here.
folder-picker-choose = Choose { $name }
folder-picker-search = Find folders
folder-picker-hidden = Show hidden folders, the ones whose names start with a dot
folder-picker-places = Places
folder-place-home = Home
folder-place-desktop = Desktop
folder-place-documents = Documents
folder-place-downloads = Downloads
folder-place-music = Music
folder-place-pictures = Pictures
folder-place-videos = Videos
err-reading-retired = Reading the removed recordings
err-playing-note = Playing a note
err-playing-take = Playing a take
err-reading-midi = Reading MIDI traffic
err-reveal-missing-recording = This recording is no longer available.
err-reveal-missing-directory = The recordings folder is not available. Check it in Settings > Tracks.
err-reveal-launch-failed = Could not open the folder. Check that a file manager is installed.
err-rebuilding-peaks = Rebuilding a take's waveform
err-checking-recording = Checking a recording's file
err-repairing-recording = Repairing a recording's file
err-removing-recording = Removing a recording from the library
err-converting-recording = Converting a recording to FLAC
err-relinking-recording = Relinking a recording to another audio file
err-reading-library = Reading the library
err-reading-projects = Reading the projects
err-updating-project = Updating a project
err-updating-library = Updating the library
err-midi-learn-timeout = MIDI Learn timed out: check that a controller is connected and sending, then try again
err-renaming-recording = Could not rename the recording: it may no longer exist or the name was rejected
err-moving-recording = Could not move the recording: it may no longer exist or the folder was rejected
tracks-snap = Snap to grid lines, take edges and the playhead
tracks-follow = Follow the playhead, paging the view to keep it in sight
tracks-grid = Grid
tracks-grid-none-hint = Snap to take edges and the playhead only
tracks-grid-off = No grid
tracks-grid-seconds = Clock time
# The one button the spacings are behind, and what it is called when nothing has
# been chosen. It reads the spacing in force — `250ms`, `1s` — and a spacing is a
# number with a unit on it, which is the same in every language, so what is
# translated is only the question.
tracks-grid-spacing = Spacing
tracks-grid-spacing-hint = Time or beat interval between grid lines.
# The field under the stops, which is a tooltip now rather than a label: it
# stands in the menu the stops are in, under a heading that already asks the
# question, and the field says the unit beside itself.
tracks-grid-custom = Any other interval
tracks-grid-beats = Beats
tracks-tempo-use = Use a tempo
tracks-tempo-bpm = Tempo
tracks-tempo-meter = Time signature

# What Quantize puts a note on, asked the way the grid is asked and in the same
# two modes: an interval in seconds while the grid is clock time, a note value
# while it is beats. It is a setting of its own because a grid drawn every beat
# is still a grid somebody quantizes sixteenths against, and a press whose
# interval had to be read off the drawn lines would be a press nobody could aim.
tracks-quantize-grid = Quantize interval
tracks-quantize-grid-hint = What Quantize puts a note on. Set here rather than read off the lines that are drawn.
tracks-quantize-follow = Follow the grid
tracks-quantize-follow-hint = Put notes on the grid lines themselves.
tracks-quantize-spacing = Interval
tracks-quantize-spacing-hint = Time between the lines Quantize puts a note on.
tracks-quantize-custom = Any other interval
tracks-quantize-note = Note value
tracks-quantize-note-hint = Which note Quantize puts a note on, at the tempo the grid is counting.
tracks-quantize-subdivision = Subdivision
tracks-quantize-straight = Straight
tracks-quantize-straight-hint = The note value as it is written.
tracks-quantize-triplet = Triplet
tracks-quantize-triplet-hint = Three in the space of two. Three 1/8-note triplets fill one 1/4 note.
# A note value as a musician says it. The coarse two have names of their own and
# the rest are read as the fraction of a whole note they are, which is how they
# are written on the page: 1/8 note, 1/16 note.
tracks-quantize-value = { $division ->
        [1] Whole note
        [2] Half note
       *[other] 1/{ $division } note
    }
tracks-quantize-value-triplet = { $division ->
        [1] Whole-note triplet
        [2] Half-note triplet
       *[other] 1/{ $division }-note triplet
    }

tracks-take-menu = This take
tracks-playhead-to-start = Put the playhead where this take begins
tracks-playhead-to-start-label = Start
tracks-playhead-to-end = Put the playhead where this take ends
tracks-playhead-to-end-label = End
tracks-take-play = Play this take
tracks-take-remove = Remove this take
tracks-take-add-to-playlist = Add to the Player's playlist
tracks-take-rebuild-peaks = Rebuild this take's waveform from its audio. A long take can take a while; the waveform redraws once it is done.
tracks-take-rebuild-peaks-recording = Stop recording before rebuilding this take's waveform.
tracks-take-rebuild-peaks-running = Already rebuilding this take's waveform.
tracks-take-rebuild-refused-recording = Stop recording before rebuilding this take's waveform.
tracks-take-rebuild-refused-missing = This take's recording is gone.
tracks-take-rebuild-refused-unreadable = Could not read this take's audio file.
tracks-take-rebuild-refused-busy = Already rebuilding this take's waveform.
tracks-take-rebuild-refused-failed = Could not rebuild this take's waveform.
tracks-take-recording-missing = This take's recording is not part of this project. Remove the take.
tracks-take-file-missing = This take's audio file is no longer in the recordings folder. Put it back there, relink its recording to another file from the Library, or remove the take.
tracks-take-past-end = This take starts past the end of its recording's audio file, so it has nothing to play. Move it or remove it.
tracks-take-recording-removed = This take's recording was removed from the library. Restore it from Trash in the library, or remove the take.
tracks-take-library = Find this take's recording in the Library, with its file history
tracks-take-problem-log = See the full error for this take in file history
tracks-take-problem-log-label = View file history
# The small player a take opens: play, pause and restart, independent of the
# main transport.
tracks-take-player = Player
tracks-take-player-empty = Choose a recording in the Library or a take on the timeline.
tracks-take-player-stop = Pause
tracks-take-player-restart = Restart
tracks-take-player-previous = Previous on the playlist
tracks-take-player-next = Next on the playlist
player-play = Play
player-retry = Try again
player-zoom = Waveform zoom
player-zoom-in = Zoom in
player-zoom-out = Zoom out
player-zoom-fit = Show the whole recording
player-follow = Follow the playhead, paging the view to keep it in sight
tracks-take-player-position = Playback position
tracks-take-player-target = Output
tracks-take-player-feed = Feed
# Said under the Feed picker when every track recording this channel picks up
# ahead of where the player is being fed in, which is a recording with no
# player on it at all.
tracks-take-player-feed-deaf = No recording hears the player here.
tracks-take-player-feed-deaf-detail = Tracks recording this channel pick it up before this point. Move the feed earlier, or a track's recording tap later.
player-menus-label = Player menus
player-file = File
player-file-hint = Copy where this recording is kept, or open its folder.
player-copy-location = Copy location
player-show-folder = Show in folder
player-output-hint = Where the player plays into, and where along that channel.
tracks-take-player-no-audio = This recording contains no audio.
tracks-take-player-error-missing = This recording is no longer available. Choose another.
tracks-take-player-error-busy = This recording is busy. Try again shortly.
tracks-take-player-error-unreadable = Could not read this recording. Check the file and try again.
tracks-take-player-error-no-audio = This destination has no audio channel. Choose another destination.
tracks-take-player-error-channels = This recording has unsupported audio channels.
tracks-take-player-error-too-long = This recording is too long to load. Choose a shorter one.
tracks-take-player-error-failed = Could not load this recording. Check the file and try again.
take-playlist = Playlist
take-playlist-empty = Add a recording or take to start a playlist.
take-playlist-add = Add the take that is loaded to the playlist
take-playlist-remove = Take this off the playlist
take-playlist-reorder-hint = Drag to reorder, or press Alt+Up or Alt+Down
take-playlist-gone = This take is gone
take-playlist-recording-gone = This recording is gone
take-playlist-span = { $from } to { $to }
take-playlist-at = at { $at }
take-playlist-summary = { $count ->
    [one] 1 item
   *[other] { $count } items
}, { $length }
take-playlist-play-through = Play through
take-playlist-toggle-hint = Show or hide the playlist.
take-playlist-play-through-hint = When a take plays to its end, go straight on to the next one on the playlist. Anything that is gone is skipped, and playback stops after the last one. While this is off, the player stops at the end of each take.
transport-clock-hint = Playhead position. Click to enter a time; right-click for grid settings.
# The same position said in bars and beats, beside the clock and only while the
# grid is musical. Counted from one, because that is how music is counted: the
# downbeat of the first bar is *one one*.
transport-bars-hint = Playhead position in bars and beats. Right-click for tempo and grid settings.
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
help-back = Previous page
help-next = Next page
help-search = Search
help-search-hint = Search every page of the manual. Enter goes to the next occurrence.
help-search-clear = Clear the search
help-previous = Previous match
help-forward = Next match
help-figure-signal-path = Four input channels feed the main bus, which feeds the main output.
help-figure-taps = A strip's signal path from top to bottom: the input, pre-fader effects, fader and mute, then post-fader effects, with a tap point after each.
help-figure-input = Input
help-figure-pre-fx = Pre-fader effects
help-figure-fader = Fader and mute
help-figure-post-fx = Post-fader effects

window-close-others = Close other windows

## Set-aside takes (settings.rs)

retired-none = No removed recordings.
retired-pass-startup = At startup
retired-pass-after-recording = After recording
retired-pass-forgotten = Too old to undo
retired-pass-library-removed = Removed from the library
retired-pass-converted = Replaced by a FLAC copy
retired-when-unknown = Unknown
retired-column-removed = Removed
retired-column-size = Size
retired-audio-missing = Audio missing
retired-audio-missing-hint = Its audio file was already gone when it was removed. Restoring it brings back its name and history, still without audio.
retired-restore-action = Restore to new track
retired-restore-library-action = Restore to the library
retired-remove-action = Delete from disk
retired-remove-prompt = Delete { $name } from the disk?
retired-remove-cost = The audio is deleted for good and cannot be brought back.
retired-remove-all-action = Delete everything in Trash from disk
retired-remove-all-prompt = Delete all { $count } removed recordings from the disk?

## Library (library.rs)

library-name = Name
library-rename = Rename
library-recording-reading = { $source } - { $when }
library-recording-tapped = { $source } - { $tap }
library-rename-save = Save the new name
library-recording-details = Details
library-add-to-playlist = Add to playlist
library-details-hint = Show the details and file history of the selected recording.
library-details-pick = Select one recording to see its details.
cancel = Cancel
library-unfiled = /
library-unused = Not used
library-channels-value = { $count } ch
library-none = No recordings yet.
library-new-folder = New folder
library-new-folder-hint = Make a folder to file recordings into.
library-used-on = Used on { $tracks }
library-loading = Loading recordings...
library-settling = Waiting for the desk to finish this change
library-load-failed = Could not load recordings. Try refreshing.
library-empty-hint = Import audio to get started.
library-history-empty = No file history yet.
library-history-load-failed = Could not load history. Close and reopen it to try again.
library-history-prev = Previous
library-history-next = Next
library-history-range = { $start }-{ $end } of { $total }
library-when-unknown = Unknown
library-play = Play in the Player
library-rebuild-action = Rebuild waveform
library-drag-hint = Drag this name to a track to add the recording, or onto a folder to file it there.
library-file-drag-hint = Drag this name onto a folder to file it there.
library-check-action = Check file
recording-operation-rebuilding = Rebuilding waveform
recording-operation-saving = Saving waveform
recording-operation-checking = Checking file
recording-operation-repairing = Repairing file
recording-operation-removing = Removing recording
recording-operation-restoring = Restoring recording
recording-operation-relinking = Relinking recording
recording-operation-converting = Converting to FLAC
recording-operation-renaming = Renaming recording
library-history-running = In progress
library-check-clear = File clear
library-check-found = Problems found
library-copy-path-action = Copy path
library-reveal-action = Show in folder
library-fix-action = Fix
library-menu = Recording actions
library-menus-label = Library menus
library-file = File
library-column-modified = Modified
library-column-length = Length
library-file-hint = Import audio or MIDI, make a folder, open Trash, and reread what the desk holds.
library-import = Import audio or MIDI into { $folder }
library-import-label = Import
library-import-pending = Importing...
library-import-failed = Import failed
library-import-problem-summary = An import failed. It is listed below with what went wrong.
library-import-retry = Try this import again
library-rebuild = Rebuild this recording's waveform from its audio. A long recording can take a while; the waveform redraws once it is done.
library-rebuild-refused-recording = Stop recording before rebuilding this recording's waveform.
library-rebuild-refused-missing = This recording's audio file is no longer in the recordings folder. Put it back there, or relink it to another file from its menu.
library-rebuild-refused-removed = This recording was removed from the library. Restore it from Trash in the library to rebuild its waveform.
library-rebuild-refused-unreadable = Could not read this recording's audio file.
library-rebuild-refused-busy = Already rebuilding this recording's waveform.
library-rebuild-refused-failed = Could not rebuild this recording's waveform.
library-check = Check this recording's audio file for problems, such as a saved length that does not match what is really there.
library-check-refused-recording = Stop recording before checking this recording's audio file.
library-check-refused-missing = This recording's audio file is no longer in the recordings folder. Put it back there to check it.
library-check-refused-removed = This recording was removed from the library. Restore it from Trash in the library to check it.
library-check-refused-unreadable = Could not read this recording's audio file.
library-check-refused-busy = Already checking this recording's audio file.
library-check-refused-failed = Could not check this recording's audio file.
library-check-ok = No problems found in this recording's audio file.
library-check-issue-header-length = The audio file says it holds { $declared }, but it really holds { $actual }.
library-check-issue-frame-count = The recording says it holds { $recorded }, but its audio file holds { $actual }.
library-check-issue-peaks = The waveform preview for this recording is missing or incomplete.
library-check-issue-unsupported = This file also carries { $bytes } of extra data an automatic fix would lose, so its length cannot be fixed here without your approval.
library-check-repairable = Repair can fix this.
library-check-fixable = Fix can correct this without touching the audio file.
library-repair-hint = Repair this recording's audio file.
library-repair = Repair
library-repair-prompt = Repair { $name }'s audio file?
library-repair-cost = This rewrites the audio file and rebuilds its waveform. It cannot be undone.
library-fix-hint = Correct this recording's saved length or waveform preview, without changing its audio file.
library-repair-refused-recording = Stop recording before fixing this recording's audio file.
library-repair-refused-missing = This recording's audio file is no longer in the recordings folder. Put it back there to fix it.
library-repair-refused-removed = This recording was removed from the library. Restore it from Trash in the library to fix it.
library-repair-refused-unreadable = Could not read this recording's audio file.
library-repair-refused-busy = Already fixing this recording's audio file.
library-repair-refused-failed = Could not fix this recording's audio file.
library-repair-refused-stale = This recording's file changed since it was last checked. Check it again before repairing.
library-repair-loss-summary = Fixing this file's length would also discard { $bytes }. See details below.
library-repair-loss-details-toggle = Show what would be lost
library-repair-loss-item-chunk = { $meaning } ({ $id }, { $bytes })
library-repair-loss-item-unrecognized = { $bytes } of data that could not be identified
library-repair-loss-item-channel-mask = How the channels are meant to be arranged, such as which is left and which is right
library-repair-loss-kind-info = Notes such as a title or artist
library-repair-loss-kind-broadcast = Broadcast information, such as where the recording came from
library-repair-loss-kind-cue = Marked points in the recording
library-repair-loss-kind-sampler = Looping or sampler settings
library-repair-loss-kind-fact = A sample count added by the program that made this file
library-repair-loss-kind-id3 = Song information tags
library-repair-loss-kind-other = Extra information this program does not recognize
library-repair-loss-cost = This rewrites the audio file, permanently discarding what is described above. It cannot be undone.
library-repair-loss-prompt = Repair { $name }'s audio file and accept the loss described above?
library-repair-loss-action = Repair anyway
library-repair-loss-hint = Repair this recording's audio file, discarding the extra data it carries.
library-history-stale = File changed since it was last checked
library-history-accepted-loss = ({ $bytes } discarded)
library-activity-dismiss = Hide this message
library-activity = Activity
library-activity-title = Activity
library-activity-hint = What the library is working on, and anything that went wrong.
library-activity-none = Nothing is going on right now.
library-activity-clear = Clear finished
library-activity-clear-hint = Hide everything that has finished or failed.
library-activity-importing = Importing { $name }
library-activity-progress = Progress
library-move-problem-summary = Nothing was moved.
library-refusal-empty = Type a name.
library-refusal-reserved = A name cannot hold a line break or a tab, and a folder's name cannot hold a /
library-refusal-too-long = That name is too long.
library-refusal-exists = Something with that name is already in this folder.
library-refusal-missing = It is not there any more.
library-refusal-not-empty = The folder is not empty, so it was kept. Move out what is in it first.
library-refusal-inside = A folder cannot be moved into itself or a folder inside it.
library-refusal-busy = It is being recorded right now. Try again when recording stops.
library-refusal-permission = The disk does not allow changes here.
library-refusal-read-only = The disk can only be read, so nothing can be changed on it.
library-refusal-failed = The change could not be made.
library-remove-hint = Remove this recording from the library.
library-selection-remove-hint = Remove the selected folders and recordings from the library.
library-selection-delete-hint = Delete the selected folders' and recordings' audio from disk for good.
library-selection-drag-hint = Drag a selected recording onto a folder to move the selection.
library-delete = Delete from disk
library-delete-hint = Delete this recording's audio file from the disk for good.
library-delete-prompt = Delete { $name } from the disk?
library-delete-many-prompt = Delete { $count } recordings from the disk?
library-delete-cost = The audio is deleted for good and cannot be brought back.
library-delete-cost-used = Some takes on the lanes still play this audio. They will show as broken for good. The audio cannot be brought back.
library-scope-project = Recordings of { $name }
library-scope-project-hint = This Library holds the recordings made in the open project. Another project's recordings are not shown here.
library-scope-none = Recordings outside any project
library-scope-none-hint = No project is open, so this shows the recordings that belong to no project. Open a project to see its own recordings.
library-import-from = Import from project
library-import-from-menu-hint = Copy a recording from another project into this one.
library-import-from-no-project = Open a project first. Recordings are copied into the open project.
library-import-from-title = Import from project
library-import-from-recordings-title = Import from { $name }
library-import-from-unowned-title = Import from outside any project
library-import-from-hint = Pick the project to take a recording from.
library-import-from-recordings-hint = Pick a recording to copy into the open project. The copy has its own name and edits, and plays the same audio.
library-import-from-unowned = Recordings outside any project
library-import-from-none = This project has no recordings.
library-import-from-missing = That recording is not there any more.
library-import-from-same = That recording is already in the open project.
library-import-from-failed = Could not import the recording.
library-removed = Trash
library-removed-back = Back to the library
library-removed-empty = Empty
library-removed-hint = Recordings you removed from the library. Their audio files stay where they were recorded until you delete them from the disk. Restore one to bring it back.
library-removed-delete-many-prompt = Delete { $count } removed recordings from the disk?
library-remove-running = Removing this recording from the library...
library-remove = Remove
library-remove-prompt = Remove { $name } from the library?
library-remove-cost = It goes to Trash, where its audio file stays until you delete it, and it can be restored from there.
library-remove-cost-used = Still used by { $uses }. Those takes will show as broken on their lanes until this recording is restored from Trash.
library-remove-many-prompt = Remove { $count } recordings from the library?
library-remove-many-cost = They go to Trash, where their audio files stay until you delete them, and they can be restored from there.
library-remove-many-cost-used = Some of them are still used by takes. Those takes will show as broken on their lanes until the recordings are restored from Trash.
library-convert-action = Convert to FLAC
library-too-loud-label = Kept as WAV
library-too-loud = This take goes louder than full scale, and a FLAC cannot hold that without clipping, so it stays a WAV at its full size.
library-convert-refused-too-loud = This take goes louder than full scale, so it stays a WAV.
library-clipped-label = Clipped
library-clipped = This take went louder than full scale while it was recorded as FLAC, so its loudest moments were cut off at full scale.
library-convert-hint = Keep this recording as FLAC, which takes about half the space and sounds the same. The WAV goes to Trash.
library-convert-refused-recording = Stop recording before converting this recording.
library-convert-refused-missing = Could not find this recording's audio file.
library-convert-refused-removed = This recording was removed from the library. Restore it from Trash to convert it.
library-convert-refused-busy = This recording is busy with something else.
library-convert-refused-failed = Could not convert this recording. It stays a WAV.
library-remove-refused-recording = Stop recording before removing this recording.
library-remove-refused-missing = Could not find this recording.
library-remove-refused-removed = Already removed from the library.
library-remove-refused-unreadable = Could not remove this recording.
library-remove-refused-busy = Already removing this recording.
library-remove-refused-failed = Could not remove this recording.
library-relink-hint = Use another audio file on the desk's computer in place of this recording's missing one.
library-relink-action = Relink audio file...
library-relink-path = Full path to a WAV file on the desk's computer
library-relink-placeholder = /path/to/take.wav
library-relink-save = Relink
library-relink-length = The new file is { $found } long, but this recording was { $expected }.
library-relink-shortened = { $count ->
        [one] One take runs past the new end and will be cut short to fit.
       *[other] { $count } takes run past the new end and will be cut short to fit.
    }
library-relink-stranded = { $count ->
        [one] One take starts past the new end. It stays where it is and shows as broken.
       *[other] { $count } takes start past the new end. They stay where they are and show as broken.
    }
library-relink-longer = Takes keep their length, and the extra audio is not used.
library-relink-accept = Relink anyway
library-relink-refused-recording = Stop recording before relinking this recording.
library-relink-refused-missing = Could not find this recording.
library-relink-refused-removed = This recording was removed from the library. Restore it from Trash in the library instead.
library-relink-refused-present = This recording's audio file is already in the recordings folder, so there is nothing to relink.
library-relink-refused-not-found = There is no file at that path. Type the full path, starting with /.
library-relink-refused-unreadable = That file is not a WAV file this program can read.
library-relink-refused-rate = That file has a different sample rate from this recording, so every take would play at the wrong speed.
library-relink-refused-busy = Something else is already being done to this recording. Try again when it finishes.
library-relink-refused-failed = Could not copy that file into the recordings folder.

## Folders (folders.rs), for recordings in the library and for projects.

folder-empty = Empty folder
folder-name = Folder name
folder-save = Save folder
folder-add = New folder inside this one
folder-rename = Rename
folder-remove = Remove folder
folder-busy = Still being read or changed
folder-parent = Parent folder
folder-path = Folder path
folder-search = Find files and folders
folder-search-clear = Clear search
folder-search-empty = No matching files or folders
folder-remove-hint = Remove this empty folder.
folder-remove-not-empty = Only an empty folder can be removed. Move out what is in it first.
folder-remove-prompt = Remove the folder { $folder }?
folder-remove-cost = The folder is empty, so nothing else is removed.
folders-remove-cost = The folders are empty, so nothing else is removed.
library-selection-remove-prompt = Remove { $count ->
        [one] 1 selected item
       *[other] { $count } selected items
    } from the library?
library-selection-delete-prompt = Delete { $count ->
        [one] 1 selected item
       *[other] { $count } selected items
    } from the disk?
folder-remove-all-hint = Remove this folder with everything in it. Its recordings go to Trash.
folder-delete = Delete from disk
folder-delete-hint = Delete this folder and the audio of every recording in it from the disk for good.
folder-delete-prompt = Delete the folder { $folder } from the disk?
folder-going-folders = { $count ->
        [one] 1 folder
       *[other] { $count } folders
    }
folder-going-recordings = { $count ->
        [one] 1 recording
       *[other] { $count } recordings
    }
folder-going-both = { $folders } and { $recordings }
folder-going-more = { $names } and { $count } more
folder-going-removed = Also removed: { $what }.
folder-going-removed-named = Also removed: { $what }: { $names }.
folder-going-deleted = Also deleted: { $what }.
folder-going-deleted-named = Also deleted: { $what }: { $names }.
folder-remove-trash-cost = { $count ->
        [one] The recording goes to Trash, where its audio file stays until you delete it, and it can be restored from there.
       *[other] The recordings go to Trash, where their audio files stay until you delete them, and they can be restored from there.
    }
folder-delete-cost = { $count ->
        [one] Its audio is deleted for good and cannot be brought back.
       *[other] Their audio is deleted for good and cannot be brought back.
    }
folder-remove-takes = { $count ->
        [one] 1 take on the lanes still plays this audio. It will show as broken until it is restored from Trash.
       *[other] { $count } takes on the lanes still play this audio. They will show as broken until it is restored from Trash.
    }
folder-delete-takes = { $count ->
        [one] 1 take on the lanes still plays this audio. It will show as broken for good.
       *[other] { $count } takes on the lanes still play this audio. They will show as broken for good.
    }
folder-rename-hint = Give this folder another name.
folder-move-to = Move to { $folder }
selection-count = { $count } selected

## Projects (projects.rs): a saved copy of everything on the timeline, opened
## from the tracks editor's Project menu. A project names recordings; it does
## not hold them.

projects-title = Open project
projects-unfiled = /
projects-new-folder = New folder
projects-column-modified = Modified
projects-column-lanes = Lanes
projects-new-folder-hint = Make a folder to file projects into.
projects-drag-hint = Drag this project onto a folder to file it there.
projects-selection-drag-hint = Drag a selected project onto a folder to move the selection.
projects-delete-selected = Delete selected
projects-none = No projects yet. Save what is on the timeline from the Project menu and it will be listed here.
projects-load-failed = Could not read the projects.
projects-loading = Reading the projects...
projects-import = Import project file
projects-import-hint = Make a new project from a project file. No saved project is replaced.
projects-import-again = Choose another file
projects-import-refused-malformed = This is not a project file livemix can read.
projects-import-refused-newer = This project file is from a newer livemix. Update livemix to import it.
projects-import-refused-failed = Could not import this project file.
project-name = Project name
project-unnamed = Untitled project
project-summary = { $tracks ->
        [one] 1 lane
       *[other] { $tracks } lanes
    }, { $takes ->
        [one] 1 take
       *[other] { $takes } takes
    }, saved { $saved }
project-open = Open
project-open-recording = Stop recording before opening a project.
project-open-action = Open project
project-open-prompt = Open { $name }?
project-open-cost = This replaces everything on the timeline. Any changes you have not saved will be lost.
project-menu-rename = Rename
project-rename-save = Save the new name
project-remove-action = Delete
project-remove-prompt = Delete { $name }?
project-remove-cost = The project is gone for good. The recordings it used stay in the library.
project-remove-many-prompt = Delete { $count } projects?
project-remove-many-cost = They are gone for good. The recordings they used stay in the library.
project-open-refused-recording = Stop recording before opening a project. Opening one now would take the timeline away from the take being recorded.
project-open-refused-missing = This project is no longer here. Close this window and open it again to see what is.
project-open-refused-failed = Could not open this project.
project-rename-refused-missing = This project is no longer here. Close this window and open it again to see what is.
project-rename-refused-name = Give the project a name before saving it.
project-rename-refused-failed = Could not rename this project.
project-remove-refused-missing = This project is no longer here. Close this window and open it again to see what is.
project-remove-refused-failed = Could not delete this project.
project-file-refused-missing = This project is no longer here. Close this window and open it again to see what is.
project-file-refused-failed = Could not move this project to another folder.
project-folder-refused-empty = Give the folder a name.
project-folder-refused-exists = There is already a folder with that name.
project-folder-refused-missing = This folder is no longer here. Close this window and open it again to see what is.
project-folder-refused-not-empty = Move the projects out of this folder before removing it.
project-folder-refused-failed = Could not change this folder.

# One mapping's own window: the form the row is too narrow to hold.
tracks-fade-in = Fade in
tracks-fade-out = Fade out
tracks-fade-reset = Remove this fade
tracks-fade-shape = Shape
midi-config-learn = Learn
midi-config-learn-hint = Move a hardware control to replace this mapping's trigger. Other settings are kept. Press again to cancel.
midi-config-learn-press = Listen
midi-config-learn-waiting = Waiting
midi-config-learn-waiting-hint = Move a control on the hardware now, or press again to stop listening.
midi-config-control = Control
midi-config-enabled = Enabled
midi-config-address = Address
midi-config-show-hint = Open the window this control is in.
midi-config-missing = Target control unavailable. The mapping is kept until it returns.
midi-config-gone = This mapping has been removed.
midi-config-listens = Trigger
midi-config-controller = Controller
midi-config-kind = Message
midi-config-note = Note
midi-config-channel-number = Channel and number
midi-config-channel-note = Channel and note
midi-config-reading = Response
# How much of the control's travel the mapping reaches. The numbers are on the
# control's own scale rather than on the controller's, because that is the scale
# the strip under the control is drawn against.
midi-config-range = Range
midi-config-range-low = Minimum
midi-config-range-high = Maximum
midi-config-range-low-hint = Mixer value at the hardware's minimum.
midi-config-range-high-hint = Mixer value at the hardware's maximum.
midi-config-range-whole = Full range
midi-config-invert = Inverted
midi-config-invert-hint = Reverse the mapping's direction.

# What a strip is built out of. Every part of a strip is one of these, and a
# layout puts them in rows and columns; the name band is not on the list,
# because a right-click on it is how the strip's own menu is reached and a
# strip that had put it away would have no way back.
strip-widget-link = Group assignment
strip-widget-connected = Connected
strip-widget-taps = Tap points
strip-widget-chain = Effects
strip-widget-switches = Mute and solo
strip-widget-arm = Record arm
strip-widget-polarity = Polarity
strip-widget-trim = Trim or output gain
strip-widget-balance = Balance
strip-widget-fader = Fader
strip-widget-analyze = Analyzer
# The editor itself. A row is a line across the strip and a column is a place in
# that line; a cell holding nothing keeps the space, so the parts either side of
# it stay where they were put.
strip-layout-cell = Control
strip-layout-nothing = Empty
strip-layout-empty = No controls. Add a row to start.
strip-layout-add-row = Add a row
strip-layout-add-column = Add a column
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
strip-templates-hint = Shared control arrangements for strips.
strip-templates-hint-detail = Choose a template in each strip's settings. Editing it updates all strips using it; each strip keeps its own width.
strip-templates-none = No layouts yet.
strip-template-add = Add a layout
strip-template-name = Name
strip-template-untitled = Layout
strip-template-open = Edit this layout
strip-template-remove = Remove
strip-template-remove-prompt = Remove this layout?
strip-template-remove-cost = Strips using { $name } return to their own layouts.

## Keys and gestures (shortcuts.rs)

shortcuts-title = Keys and gestures
shortcuts-hint = Keyboard shortcuts and mouse gestures.
shortcuts-hint-detail = Mouse actions use the left button unless specified. Shortcuts cannot currently be changed.
shortcuts-search = Search
shortcuts-search-hint = Filter by action, key or category.
shortcuts-search-clear = Clear the search
shortcuts-none = Nothing matches what you typed.
shortcuts-or = or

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

shortcuts-act-press = Click
shortcuts-act-double-press = Double-click
shortcuts-act-right-press = Right-click
shortcuts-act-middle-press = Middle-click
shortcuts-act-drag = Drag
shortcuts-act-wheel = Scroll
shortcuts-act-wheel-across = Scroll horizontally

# What a gesture is made on, where saying what is held and what is done is
# not enough to tell two gestures apart.
shortcuts-on-empty-space = on empty space
shortcuts-on-take = on a take
shortcuts-on-take-edge = on a take's edge
shortcuts-on-lane-head = on a lane's head
shortcuts-on-editor = in the note editor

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

shortcuts-play = Play or stop
shortcuts-record = Start or stop recording
shortcuts-to-start = Go to the beginning
shortcuts-to-end = Go to the end of the last take
shortcuts-undo = Undo the last change
shortcuts-redo = Redo the last change
shortcuts-pick-take = Select a take
shortcuts-add-take = Add a take to the selection
shortcuts-sweep-takes = Drag to select takes
shortcuts-move-take = Move a take in time or to another track
shortcuts-copy-take = Copy a take to where it is dropped, in time or on another track
shortcuts-trim-take = Trim a take's start or end
shortcuts-move-lane = Reorder a track
shortcuts-seek = Move the playhead
shortcuts-cut = Split a take with the cut tool
shortcuts-zoom-time = Zoom the timeline
shortcuts-pan-time = Scroll the timeline horizontally
shortcuts-remove = Delete the selection
shortcuts-copy = Copy the selection
shortcuts-paste = Paste at the playhead
shortcuts-restack = Move a take toward the front of its stack, or back
shortcuts-let-go = Clear the selection
shortcuts-draw-note = Add a MIDI note with the Paint tool
shortcuts-open-take = Open a MIDI take in the note editor
shortcuts-move-note = Move a note in time and pitch
shortcuts-trim-note = Resize a note
shortcuts-add-note = Add a note to the selection
shortcuts-velocity = Change note velocity
shortcuts-sweep-notes = Drag to select notes
shortcuts-pick-all-notes = Select all notes in the take
shortcuts-zoom-pitch = Zoom the pitch range
shortcuts-pan-pitch = Scroll the pitch range
shortcuts-set-level = Adjust a fader or knob
shortcuts-fine = Make a fine adjustment
shortcuts-reset = Reset to default
shortcuts-reset-fader = Reset the fader to 0 dB
shortcuts-fader-bottom = Set the fader to silence
shortcuts-nudge = Adjust by one step
shortcuts-nudge-fine = Adjust by a small step
shortcuts-step-keys = Adjust the focused fader by one step
shortcuts-page-keys = Adjust the focused fader by a large step
shortcuts-move-range = Move the MIDI mapping range
shortcuts-move-effect = Reorder an effect
shortcuts-copy-effect = Copy an effect
shortcuts-reset-setting = Reset an effect parameter
shortcuts-band-move = Adjust band frequency and gain
shortcuts-band-width = Adjust band width
shortcuts-band-toggle = Enable or bypass a band
shortcuts-band-add = Add an equalizer band
shortcuts-move-window = Drag the title bar to move a window
shortcuts-move-tab = Drag a tab to move a window
shortcuts-maximize = Maximize or restore a window
shortcuts-close-window = Close a window
shortcuts-share-room = Resize adjacent panels
shortcuts-share-evenly = Give adjacent panels equal space
shortcuts-move-cell = Move a control while the surface is unlocked
shortcuts-resize-cell = Resize a control while the surface is unlocked
shortcuts-open-menu = Open the context menu
shortcuts-walk-menu = Navigate menu items
shortcuts-close-menu = Close the menu
retired-error-missing = This retired take is no longer available.
retired-error-busy = This retired-take operation is already in progress.
retired-error-failed = Livemix could not complete this retired-take operation.
library-history = File history
library-history-checked = Checked
library-history-repaired = Repaired
library-history-rebuilt = Waveform rebuilt
library-history-renamed = Renamed
library-history-retired = Retired
library-history-restored = Restored
library-history-relinked = Relinked
library-history-converted = Converted to FLAC
library-history-succeeded = Succeeded
library-history-failed = Failed
library-history-recording = Still recording
library-history-missing = File missing
library-history-removed = Already removed
library-history-unreadable = File unreadable
library-history-busy = Operation busy
library-history-file-unchanged = Audio file unchanged
library-history-file-rewritten = Audio file rewritten
library-history-file-refused = Audio file refused
library-history-waveform-unchanged = Waveform unchanged
library-history-waveform-rebuilt = Waveform rebuilt
library-history-waveform-refused = Waveform refused
problem-mark-view-history = View file history

## Words the wire contract stands for (crates/api)
# crates/api is shared by the server, the cli and this client, so its enums name
# themselves with one of these keys rather than an English word and the caller
# resolves it. Each enum keeps a stable identifier of its own for everything
# that is not read by a person: a backend's name, a plugin's short, an
# insertion's short, and the port name a direction supplies. Those go on the
# wire and into stored port names, and none of them belong here.
direction-input = Input
direction-output = Output
insertion-pre-fader = Pre-fader
insertion-post-fader = Post-fader
insertion-pre-fader-fx = Pre-fader + FX
insertion-post-fader-fx = Post-fader + FX
# And the same eleven where a whole name will not fit: one slot of a chain, drawn
# down the width of a mixer strip. Three capital letters is what the slot has
# room for at a strip's default width, so keep them to about that; two of these
# read the same in any language a desk is used in, and the rest contract the
# name above.
fx-tag-eq = EQ
fx-tag-compressor = CMP
fx-tag-expander = EXP
fx-tag-reverb = RVB
fx-tag-generator = GEN
fx-tag-limiter = LIM
fx-tag-align = ALN
fx-tag-delay = DLY
fx-tag-chorus = CHO
fx-tag-phaser = PHS
fx-tag-saturation = SAT
fx-tag-stereo-width = WID
fx-tag-position = POS
fx-tag-transient = TRN
fx-tag-de-esser = DES
fx-tag-amplifier = AMP
fx-tag-voice = VOX
fx-tag-pitch = PIT
fx-tag-synth = SYN
fx-kind-eq = Equalizer
fx-kind-compressor = Compressor
fx-kind-expander = Expander
fx-kind-reverb = Reverb
fx-kind-generator = Generator
fx-kind-limiter = Limiter
fx-kind-align = Alignment
fx-kind-delay = Delay
fx-kind-chorus = Chorus and flanger
fx-kind-phaser = Phaser
fx-kind-saturation = Saturation
fx-kind-stereo-width = Stereo width
fx-kind-position = Position
fx-kind-transient = Transient shaper
fx-kind-de-esser = De-esser
fx-kind-amplifier = Amplifier
fx-kind-voice = Voice
fx-kind-pitch = Pitch shift
fx-kind-synth = Synthesizer
fx-kind-eq-words = eq filter tone high-pass low-pass shelf
fx-kind-expander-words = gate noise
fx-kind-limiter-words = ceiling peak loudness
fx-kind-reverb-words = room hall space
fx-kind-delay-words = echo
fx-kind-align-words = time phase
fx-kind-saturation-words = distortion drive warmth
fx-kind-stereo-width-words = wide mid side
fx-kind-position-words = 3d place pan surround binaural headphones distance
fx-kind-transient-words = attack punch
fx-kind-de-esser-words = sibilance
fx-kind-amplifier-words = gain volume level trim boost cut
fx-kind-voice-words = changer robot radio
fx-kind-pitch-words = transpose tune shift
fx-kind-synth-words = instrument keys notes
fx-kind-generator-words = oscillator sine noise test tone
fx-search = Find an effect
fx-search-none = No effect matches this search.
fx-categories = Kinds of effect
fx-category-all = All
fx-category-dynamics = Dynamics
fx-category-tone = Tone
fx-category-space = Space and time
fx-category-modulation = Modulation
fx-category-sources = Sources

library-import-failures = Import failures ({ $count }) - View details
library-import-failures-title = Import failures

config-auto-output-delay = Automatic output delay
latency-auto-delay-hint = Automatically delay this output to match the upper end of the highest selected latency. Requires Latency compensation, Use highest latency and one connected device with known latency. The manual delay stays editable and is added on top; the total is limited to 2000 ms. Toggle off to return to the manual delay. Changes take effect during playback.
latency-auto-delay-unavailable = Automatic delay needs one connected device with known latency. Connect different devices to separate outputs. The saved choice becomes active when this requirement, Latency compensation and Use highest latency are satisfied.
latency-auto-added = auto +{ $time } ms
latency-auto-added-short = +{ $time } ms
latency-reading-unavailable = -
sort-newest = Newest first
sort-oldest = Oldest first
sort-name = Name, A to Z
sort-name-descending = Name, Z to A
sort-largest = Largest first
sort-smallest = Smallest first
sort-column-name = Name
sort-column-hint = Sort by this column.
sort-column-active = Sorted { $direction }. Press again to turn the order around.
moment-day = { $month ->
        [1] Jan
        [2] Feb
        [3] Mar
        [4] Apr
        [5] May
        [6] Jun
        [7] Jul
        [8] Aug
        [9] Sep
        [10] Oct
        [11] Nov
       *[12] Dec
    } { $day }
moment-month = { $month ->
        [1] Jan
        [2] Feb
        [3] Mar
        [4] Apr
        [5] May
        [6] Jun
        [7] Jul
        [8] Aug
        [9] Sep
        [10] Oct
        [11] Nov
       *[12] Dec
    } { $year }
