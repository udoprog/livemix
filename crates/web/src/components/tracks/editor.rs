//! The note editor: a MIDI track's roll given a pane of its own under the list.
//!
//! **It is the same roll, not a second one.** A take already draws its notes as
//! elements a pointer can aim at, and every gesture over them - dragging a note,
//! resizing it from either end, sweeping a selection, dragging a stem - is
//! already written against `.piano-roll` and `.tracks-part` rather than against
//! the lane those happen to sit in. So the pane draws the same components in a
//! second place and inherits the lot; what it adds is the room to work in.
//!
//! **The pane keeps the list's own time axis**, which is not decoration. Every
//! note gesture reads where the pointer is as a fraction across the list's
//! ruler. A pane whose roll were a different width would scale every drag by
//! the difference and place a drawn note where the pointer is not, so the
//! pane's roll column is the list's timeline column, to the pixel - the same
//! grid, the same head width and the same scrollbar gutter.
//!
//! **It draws that axis a second time**, as a ruler of its own over the notes.
//! A pane deep enough to work in puts the list's ruler far above the note being
//! dragged, and a reading has to be beside the thing it reads. It is the same
//! ruler drawn again rather than a second one - the same readings, the same
//! playhead, the same press that moves it - which is what keeps the two saying
//! the same thing about the same second.

use super::*;
use crate::class;
use crate::components::band_part;
use sockel::{Align, ClusterProps, Gap, Justify, stack};

use crate::components::seam::{Seam as Split, Seamed};
use crate::components::transport::timecode;
use crate::components::{
    Choice, ChoiceBar, MIN_LEN, block_row_of, field, is_black, pitch_name, row_of,
};
use crate::l10n::args;

/// The open track and the in-flight seam drag. Settled sizing belongs to the
/// tracks settings, so closing the pane does not discard it.
///
/// `take` is the one take the pane was opened on, where it was opened from a
/// take's own menu rather than the lane's. The pane then shows that take alone,
/// because the take is what was asked about, and the others would be there to
/// be edited by accident.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Editing {
    pub(crate) track: TrackId,
    pub(crate) take: Option<SnippetId>,
    pub(crate) at: Option<f64>,
}

impl Editing {
    /// Whether the pane is showing a take, which is every take of the track
    /// unless it was opened on one.
    pub(crate) fn shows(&self, snippet: SnippetId) -> bool {
        self.take.is_none_or(|take| take == snippet)
    }
}

impl Tracks {
    /// How much of the window the tracks list keeps.
    fn editor_at(&self) -> f64 {
        self.editing
            .and_then(|editing| editing.at)
            .unwrap_or_else(|| self.global.tracks_config().editor_split())
    }

    /// What the lanes are told to take, which is nothing at all while the pane
    /// is shut: the list is then the only thing in the box.
    pub(crate) fn lanes_style(&self) -> String {
        match self.editing.is_some() {
            true => format!("flex: 0 1 {:.4}%", self.editor_at() * 100.0),
            false => String::new(),
        }
    }

    /// Open the editor on a whole track, including on an empty or audio-only
    /// lane: drawing the first MIDI take must not require importing one first.
    pub(crate) fn edit_notes(&mut self, track_id: TrackId) -> bool {
        self.menu_lane = None;
        self.open_editor(track_id, None)
    }

    /// **Open the editor on one take**, which is what the take's own menu asks
    /// for. The pane then draws that take and nothing else of the lane.
    pub(crate) fn edit_take_notes(&mut self, snippet_id: SnippetId) -> bool {
        self.menu = None;

        let Some(track_id) = self.global.track_of(snippet_id) else {
            return false;
        };

        self.open_editor(track_id, Some(snippet_id))
    }

    /// Open the pane on what was asked about, or shut it where that is what is
    /// already open: the row that opened it is the row that closes it again.
    fn open_editor(&mut self, track_id: TrackId, take: Option<SnippetId>) -> bool {
        // The keyboard goes with the pane, whichever way this call moves it. A
        // key held while the pane shuts, or while it is opened on another lane,
        // never gets its pointer release, and the pitch would be left sounding
        // with nothing on screen holding it. Nothing held makes this nothing.
        self.release_audition();

        // So does the interval menu, which is anchored to a block on the pane's
        // own bar: left standing, it would come back up with the pane.
        self.quantize_open = false;

        if self
            .editing
            .is_some_and(|editing| editing.track == track_id && editing.take == take)
        {
            self.editing = None;
            return true;
        }

        if self.global.tracks().borrow().get(&track_id).is_none() {
            return false;
        }

        self.editing = Some(Editing {
            track: track_id,
            take,
            at: None,
        });

        true
    }

    /// Where a hand on the seam leaves the split.
    pub(crate) fn editor_seam(&mut self, seamed: Seamed) -> bool {
        let Some(editing) = self.editing else {
            return false;
        };

        let at = match seamed {
            Seamed::Moving(at) => Some(at),
            Seamed::Settled | Seamed::Even => {
                let mut next = self.global.tracks_config();
                next.editor_split = match seamed {
                    Seamed::Settled => editing.at.or(next.editor_split),
                    _ => None,
                };
                self.store_tracks(next);
                self.editing = Some(Editing {
                    at: None,
                    ..editing
                });
                return true;
            }
        };

        if editing.at == at {
            return false;
        }

        self.editing = Some(Editing { at, ..editing });
        true
    }

    /// **The pane, and the seam that divides it from the list.** Both are
    /// children of the box the seam measures itself against, so they are one
    /// fragment rather than one element containing the other.
    pub(crate) fn editor(&self, ctx: &Context<Self>) -> Html {
        let Some(editing) = self.editing else {
            return Html::default();
        };

        let tracks = self.global.tracks().borrow();

        let Some(track) = tracks.get(&editing.track) else {
            return Html::default();
        };

        let link = ctx.link();
        let pitch = self.pitch_of(track);
        let lanes = self.lanes.clone();
        let takes = self.editor_takes(ctx, &tracks, track, pitch, editing);
        // The editor is a sibling of the lanes and owns its tool and cursor.
        let tool = self.roll_tool;

        let onpointerdown = link.batch_callback(move |e: PointerEvent| {
            if e.button() != 0 {
                return None;
            }

            let target = e.target_dyn_into::<web_sys::Element>()?;

            if target
                .closest(".livemix-piano-note")
                .ok()
                .flatten()
                .is_some()
            {
                return None;
            }

            let snippet = notes::snippet_of(&target)?;

            e.stop_propagation();

            if let Some(lanes) = lanes.cast::<web_sys::Element>() {
                let _ = lanes.set_pointer_capture(e.pointer_id());
            }

            match tool {
                RollTool::Paint => Some(Msg::PressPaintNote(e.unchecked_into())),
                RollTool::Drag => Some(Msg::PressNoteBand { snippet, event: e }),
            }
        });

        let ondblclick = link.batch_callback(move |e: MouseEvent| {
            matches!(tool, RollTool::Drag).then(|| Msg::OpenTakeAt(e))
        });

        html! {
            <>
                <Split
                    at={self.editor_at()}
                    min={api::TracksConfig::MIN_EDITOR_SPLIT}
                    max={api::TracksConfig::MAX_EDITOR_SPLIT}
                    title={self.l10n.text("tracks-editor-seam")}
                    onseam={link.callback(Msg::EditorSeam)} />
                <section
                    class={classes!(class::TRACKS_EDITOR, matches!(tool, RollTool::Paint).then_some(class::PAINTING))}
                    data-test="note-editor"
                >
                    {self.editor_bar(ctx, track)}
                    <section
                        class={class::TRACKS_EDITOR_BODY}
                        tabindex="0"
                        onwheel={notes::editor_wheel(link, track.id)}
                        onkeydown={self.surface_keys(ctx)}
                        {ondblclick}
                        {onpointerdown}
                    >
                        {self.ruler(ctx, &self.editor_ruler, "note-editor-ruler", Callback::noop())}
                        {self.editor_head(ctx, track, pitch, editing)}
                        <section class={class::TRACKS_EDITOR_ROLL}>
                            {self.grid_marks()}
                            if takes.is_empty() {
                                <span class={class::TRACKS_EDITOR_EMPTY} data-test="note-editor-empty">
                                    {self.l10n.text("tracks-editor-empty")}
                                </span>
                            } else {
                                {for takes}
                            }
                            {self.playhead_mark()}
                        </section>
                    </section>
                </section>
            </>
        }
    }

    /// **The pane's own bar.** The timeline bar answers for the list above -
    /// its tools drag, cut and paint *takes* - and this one answers for the
    /// roll, so the two never have to mean one thing. What is on it is what the
    /// roll can be asked for: which of its two tools is in hand, quantize, and
    /// the keyboard the roll is showing.
    fn editor_bar(&self, ctx: &Context<Self>, track: &Track) -> Html {
        let link = ctx.link();
        let track_id = track.id;

        let step = |steps: i32, pan: bool| {
            link.callback(move |_: MouseEvent| Msg::PitchStep { steps, pan })
        };

        let keyboard = block_row_of(
            [
                Block::new(
                    class::SOURCE,
                    "note-editor-pitch-out",
                    self.l10n.text("tracks-roll-out"),
                )
                .icon("magnifying-glass-minus")
                .onclick(step(1, false)),
                Block::new(
                    class::SOURCE,
                    "note-editor-pitch-in",
                    self.l10n.text("tracks-roll-in"),
                )
                .icon("magnifying-glass-plus")
                .onclick(step(-1, false)),
                Block::new(
                    class::SOURCE,
                    "note-editor-pitch-up",
                    self.l10n.text("tracks-roll-up"),
                )
                .icon("chevron-double-up")
                .onclick(step(-1, true)),
                Block::new(
                    class::SOURCE,
                    "note-editor-pitch-down",
                    self.l10n.text("tracks-roll-down"),
                )
                .icon("chevron-double-down")
                .onclick(step(1, true)),
                Block::new(
                    class::SOURCE,
                    "note-editor-pitch-fit",
                    self.l10n.text("tracks-notes-fit"),
                )
                .icon("arrows-pointing-out")
                .onclick(link.callback(move |_: MouseEvent| Msg::FitPitch(track_id))),
            ],
            band_part(true),
        );

        html! {
            <div class={sockel::ToolbarProps { band: true, chrome: true, ..Default::default() }.classes()} data-test="note-editor-bar">
                {self.roll_tools(ctx)}
                {self.quantize_row(ctx)}
                {keyboard}
                <span class={classes!(class::TRACKS_EDITOR_SHUT, sockel::ToolbarPartProps { ruled: true, ..Default::default() }.classes())}>
                    {block_row_of(
                        [
                            Block::new(
                                class::SOURCE,
                                "note-editor-close",
                                self.l10n.text("tracks-editor-close"),
                            )
                            .icon("x-mark")
                            .onclick(link.callback(move |_: MouseEvent| Msg::EditNotes(track_id))),
                        ],
                        band_part(false),
                    )}
                </span>
            </div>
        }
    }

    /// **The roll's two tools**, which carry the list's own words: a tool is
    /// about the surface it stands over, so paint here makes a note the way
    /// paint above makes a take. The bar they stand on is what says which
    /// surface, and the hints say it in words.
    fn roll_tools(&self, ctx: &Context<Self>) -> Html {
        let options = vec![
            Choice::new(RollTool::Drag, self.l10n.text("tracks-roll-tool-drag"))
                .key("drag")
                .hint(self.l10n.text("tracks-roll-tool-drag-hint"))
                .glyph(html! {
                    <icon name="hand-raised" class={class::BLOCK_GLYPH} aria-hidden="true" />
                }),
            Choice::new(RollTool::Paint, self.l10n.text("tracks-roll-tool-paint"))
                .key("paint")
                .hint(self.l10n.text("tracks-roll-tool-paint-hint"))
                .glyph(html! {
                    <icon name="paint-brush" class={class::BLOCK_GLYPH} aria-hidden="true" />
                }),
        ];

        html! {
            <ChoiceBar<RollTool>
                current={self.roll_tool}
                {options}
                named={false}
                class={band_part(false)}
                prompt={self.l10n.text("tracks-roll-tool")}
                test="note-editor-tools"
                onchange={ctx.link().callback(Msg::SetRollTool)}
            />
        }
    }

    /// **The pane's own head, shaped like a lane's.** It stands in the column
    /// the lane heads above it stand in, because that column's width is what
    /// puts the pane's roll under the list's timeline to the pixel - so the
    /// choice is what to put in it, not how wide to make it. What goes in it is
    /// what the pane is showing and the presses that are the pane's own, with
    /// the keyboard as a strip down its inner edge where it meets the roll.
    ///
    /// **The keyboard stops where the velocity strip starts, and both read the
    /// same `$velocity-lane` clamp**, which is why `--editor-velocity` is named
    /// at all. The two resolve that clamp's percentage against different boxes -
    /// the keyboard against this head, the strip against the take's part - so
    /// they agree only while the head and the roll column are the same height.
    /// They are, because the grid gives both the same row; a padding added to
    /// one of them alone would pull the keyboard off the strip.
    fn editor_head(
        &self,
        ctx: &Context<Self>,
        track: &Track,
        pitch: Pitch,
        editing: Editing,
    ) -> Html {
        html! {
            <div class={classes!(stack(Gap::Snug), class::TRACKS_EDITOR_HEAD)}>
                <span class={classes!(class::TRACKS_NAME, class::TRACKS_EDITOR_NAME)} data-test="note-editor-name">
                    {self.lane_name(track)}
                </span>
                {self.editor_head_body(ctx, track, editing)}
                <span class={class::TRACKS_KEYS} data-test="note-keys">
                    {self.editor_keys(ctx, pitch)}
                </span>
            </div>
        }
    }

    /// **The head says what the pane is showing, because that is what a person
    /// standing here is asking about.** A pane opened from a take's own menu is
    /// a question about that take, so the head answers with the take. A pane on
    /// the whole track is somewhere to work on the track, so the head carries
    /// the track's own controls - the same ones the lane head above carries,
    /// drawn by the same code rather than copied.
    ///
    /// **It follows the scope and the thing without being told.** Both are read
    /// off the pane's `editing` and off the track as it now stands, every
    /// render, so opening the pane on a take, closing it back onto the track,
    /// renaming the take's recording or muting the track from anywhere else all
    /// arrive here as the next draw.
    fn editor_head_body(&self, ctx: &Context<Self>, track: &Track, editing: Editing) -> Html {
        let Some(take) = editing.take else {
            return self.track_controls(ctx, track);
        };

        // **A take removed under an open pane leaves the head with nothing to
        // say, and it says nothing.** The roll is already empty in that case;
        // a head still describing the take would be the last thing on the
        // screen claiming it is there.
        let Some(snippet) = track.snippets.values().find(|snippet| snippet.id == take) else {
            return Html::default();
        };

        self.editor_take_head(snippet)
    }

    /// **What the pane can say about the one take it was opened on**: which
    /// recording it plays, where it sits in the piece, how long it is, and how
    /// much is in it. None of that is on the roll - the roll draws the notes
    /// and says nothing about where they are in the piece or how many of them
    /// there are - and all of it is what somebody editing one take needs.
    ///
    /// The readouts wear the face `Format` and `MidiFormat` already wear, which
    /// is what a take's own menu says its recording with.
    fn editor_take_head(&self, snippet: &Snippet) -> Html {
        let rate = self.rate();

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recordings.get(&snippet.recording_id());

        let notes = snippet
            .parts
            .iter()
            .enumerate()
            .filter_map(|(part, _)| self.notes.get(&(snippet.id, part)))
            .map(|notes| notes.len())
            .sum::<usize>();

        // The pick belongs to one part of one take, so it counts here only
        // where it is this take's.
        let picked = self
            .roll
            .as_ref()
            .filter(|roll| roll.snippet == snippet.id)
            .map_or(0, |roll| roll.picked.len());

        let count = match picked {
            0 => notes.to_string(),
            picked => format!("{picked}/{notes}"),
        };

        let hint = match picked {
            0 => self
                .l10n
                .msg("tracks-editor-notes-hint", &args([("count", notes)])),
            picked => self.l10n.msg(
                "tracks-editor-notes-picked",
                &args([("picked", picked.to_string()), ("count", notes.to_string())]),
            ),
        };

        html! {
            <div class={classes!(stack(Gap::Snug), class::TRACKS_EDITOR_TAKE_FACTS)} data-test="note-editor-take">
                if let Some(recording) = recording {
                    <div class={ClusterProps { gap: Gap::Snug, justify: Justify::Start, align: Align::Center, nowrap: true, ..Default::default() }.classes()}>
                        <data
                            class={classes!(class::TRACKS_EDITOR_FILE, class::FILL)}
                            data-test="note-editor-file"
                            value={recording.file.clone()}
                            title={self.take_path(recording)}
                        >
                            {recording.file.clone()}
                        </data>
                        <TakeLocation
                            path={self.take_path(recording)}
                            folder={TakeFolder::Recording(recording.id)}
                            copy_test="note-editor-copy-path"
                            reveal_test="note-editor-reveal"
                        />
                    </div>
                }
                <div class={classes!(class::SEGMENTED_COLUMN, class::FORMAT)} data-test="note-editor-take-info">
                    {field(
                        &self.l10n,
                        "tracks-editor-take-at",
                        timecode(snippet.at as f64 / rate),
                        None,
                    )}
                    {field(
                        &self.l10n,
                        "tracks-editor-take-length",
                        timecode(snippet.len() as f64 / rate),
                        None,
                    )}
                    {field(
                        &self.l10n,
                        "tracks-editor-take-notes",
                        count,
                        Some(AttrValue::from(hint)),
                    )}
                </div>
            </div>
        }
    }

    /// **What quantize moves, and the press that moves it.** Where a note
    /// begins and how long it is held are two things about it: a press that did
    /// both would be one nobody could ask for half of, and the two answers are
    /// the two beside it rather than two presses, so that both at once is
    /// something a hand can say.
    ///
    /// The grid menu's Off choice greys the press; so does turning both of
    /// these off, which is asking quantize to move nothing.
    fn quantize_row(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let what = |lengths: bool, test, title, on| {
            Block::new(class::SNAP, test, self.l10n.text(title))
                .icon(match lengths {
                    true => "arrows-right-left",
                    false => "arrow-long-left",
                })
                .pressed(on)
                .onclick(link.callback(move |_: MouseEvent| Msg::QuantizeWhat(lengths)))
        };

        html! {
            <>
                {block_row_of([self.quantize_grid_button(ctx)], band_part(true))}
                {block_row_of([
                    what(
                        false,
                        "note-editor-quantize-starts",
                        "tracks-editor-quantize-starts",
                        self.quantize_starts,
                    ),
                    what(
                        true,
                        "note-editor-quantize-lengths",
                        "tracks-editor-quantize-lengths",
                        self.quantize_lengths,
                    ),
                    self.quantize_button(ctx),
                ], band_part(true))}
                {self.quantize_menu(ctx)}
            </>
        }
    }

    /// **The interval the press will use, read off the bar rather than off the
    /// lines.** Quantize has an interval of its own - a note value under a
    /// tempo, an interval in clock time otherwise - and a grid drawn every beat
    /// says nothing about whether the press lands on sixteenths. So the reading
    /// stands beside the press, and opens what sets it.
    ///
    /// A run of its own rather than the press's, because a segmented run splits
    /// its width between the blocks that fill it and this one carries a word
    /// where the presses beside it are glyphs: sharing a run would truncate the
    /// reading to whatever the bar had left after them.
    fn quantize_grid_button(&self, ctx: &Context<Self>) -> Block {
        let config = self.global.tracks_config();

        Block::new(
            class::SNAP,
            "note-editor-quantize-grid",
            self.l10n.text("tracks-quantize-grid"),
        )
        .icon("view-columns")
        .extra(class::LANE_ITEM)
        .fill()
        .anchor(self.quantize_anchor.clone())
        .unavailable(!config.has_grid())
        .body(html! {
            <span class={class::LANE_ITEM_LABEL} data-test="note-editor-quantize-interval">
                {quantize_label(&self.l10n, &config)}
            </span>
        })
        .onclick(ctx.link().callback(|_: MouseEvent| Msg::QuantizeMenu(true)))
    }

    /// What that reading opens: the same two modes the grid menu offers, asked
    /// about the press instead.
    fn quantize_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.quantize_open {
            return Html::default();
        }

        html! {
            <QuantizeMenu
                anchor={self.quantize_anchor.clone()}
                onclose={ctx.link().callback(|()| Msg::QuantizeMenu(false))} />
        }
    }

    /// **What quantize offers, said before it is pressed.** Which notes it will
    /// move is the whole of the decision a person makes here - the picked ones,
    /// or all of them where nothing is picked - so that is what the press says
    /// rather than a word that means one of the two.
    ///
    /// Where there is no grid, and where neither of the two beside it is on, it
    /// is drawn and greyed rather than left out, and its title is what says
    /// which: a press that vanished would leave nothing to read the reason off.
    ///
    /// A glyph and no word, like the two presses it stands beside. The title
    /// carries the whole of what it would have said, and says more than a label
    /// could: which notes it will move, and the interval it will move them to.
    fn quantize_button(&self, ctx: &Context<Self>) -> Block {
        let config = self.global.tracks_config();
        let grid = config.has_grid();
        let picked = self.quantize_pick().is_some();
        let what = self.quantize_starts || self.quantize_lengths;

        let title = match (grid, what, picked) {
            (false, _, _) => "tracks-editor-quantize-no-grid",
            (true, false, _) => "tracks-editor-quantize-nothing",
            (true, true, true) => "tracks-editor-quantize-picked",
            (true, true, false) => "tracks-editor-quantize-all",
        };

        // The two that will move notes name the interval they will move them
        // to; the two that will not have nothing to name, and Fluent leaves an
        // argument nobody asked for alone.
        let title = self.l10n.msg(
            title,
            &args([("interval", quantize_label(&self.l10n, &config))]),
        );

        Block::new(class::SOURCE, "note-editor-quantize", title)
            .icon("table-cells")
            .unavailable(!grid || !what)
            .onclick(ctx.link().callback(|_: MouseEvent| Msg::Quantize))
    }

    /// **Which notes quantize would move**, which is the picked ones where the
    /// pick is on the track being edited and nothing otherwise. It is asked
    /// twice - by the press, to say which of the two it will do, and by the
    /// press's answer - and a press saying one and doing the other would be
    /// worse than a press that said neither.
    fn quantize_pick(&self) -> Option<Roll> {
        let editing = self.editing?;
        let roll = self.roll.clone().filter(|roll| !roll.picked.is_empty())?;

        (self.global.track_of(roll.snippet)? == editing.track).then_some(roll)
    }

    /// **Where quantize would put a frame.** Deliberately not
    /// [`Tracks::snap_point`]: snapping says what a *drag* lands on and is a
    /// toggle somebody turns off to place a take by hand, and quantize is asked
    /// for outright. Reading the toggle here would make this a press that
    /// silently did nothing.
    fn grid_point(&self, frame: u64) -> Option<u64> {
        let grid = self.quantize_step()? as f64;

        Some(((frame as f64 / grid).round() * grid).max(0.0) as u64)
    }

    /// **How far apart the lines quantize puts a note on are, in frames.**
    ///
    /// Not [`api::TracksConfig::grid`], which is the spacing of the lines that
    /// are drawn and what a note is placed against: quantize is asked for an
    /// interval of its own, so a grid drawn every beat can still be quantized
    /// against sixteenths. Whole frames, so that a start and a length are
    /// rounded to the same step and pressing twice stays pressing once.
    fn quantize_step(&self) -> Option<u64> {
        let config = self.global.tracks_config();

        if !config.has_grid() {
            return None;
        }

        let step = (config.quantize() * self.rate()).round() as u64;

        (step >= 1).then_some(step)
    }

    /// **Put the notes on the grid**: the ones that are picked, or every note
    /// the pane is showing where nothing is picked.
    ///
    /// **A note already on a line does not move.** That is the whole of what
    /// this promises and the reason it is safe to press twice: quantizing twice
    /// is quantizing once, and a passage that was played to the grid comes back
    /// exactly as it was played rather than nudged by rounding.
    ///
    /// **Only where a note starts is moved.** How long a note was held is
    /// playing rather than timing, and squaring both would take that away
    /// without having been asked for.
    pub(crate) fn quantize(&mut self, ctx: &Context<Self>) -> bool {
        let Some(editing) = self.editing else {
            return false;
        };

        let parts = {
            let tracks = self.global.tracks().borrow();

            let Some(track) = tracks.get(&editing.track) else {
                return false;
            };

            track
                .snippets
                .values()
                .filter(|snippet| {
                    editing.shows(snippet.id)
                        && self.is_midi(snippet)
                        && self.shows(placed_at(snippet))
                })
                .flat_map(|snippet| {
                    snippet
                        .parts
                        .iter()
                        .enumerate()
                        .map(move |(at, part)| ((snippet.id, at), part.recording_id))
                })
                .collect::<Vec<_>>()
        };

        let picked = self.quantize_pick().filter(|roll| {
            parts
                .iter()
                .any(|(key, _)| *key == (roll.snippet, roll.part))
        });

        let mut edits = Vec::new();
        let mut visited = HashSet::new();

        for (key, recording) in parts {
            if picked
                .as_ref()
                .is_some_and(|roll| (roll.snippet, roll.part) != key)
            {
                continue;
            }

            let Some(notes) = self.notes.get(&key).cloned() else {
                continue;
            };

            let Some((start, offset, span)) = self.part_place(key.0, key.1) else {
                continue;
            };

            let last = offset.saturating_add(span);

            let mut remove = Vec::new();
            let mut add = HashMap::new();

            for note in notes.iter() {
                if !note.starts_in(offset, span) || !visited.insert((recording, note.key())) {
                    continue;
                }
                if picked
                    .as_ref()
                    .is_some_and(|roll| !roll.picked.contains(&note.key()))
                {
                    continue;
                }

                let at = start.saturating_add(note.at.saturating_sub(offset));

                let want = match self.quantize_starts.then(|| self.grid_point(at)).flatten() {
                    Some(on) if on != at => note
                        .at
                        .saturating_add_signed(on as i64 - at as i64)
                        .clamp(offset, last.saturating_sub(MIN_LEN).max(offset)),
                    _ => note.at,
                };

                // **A note is never truncated to its part's end.** That took a
                // note whose end reached it - what `Take::paired` gives any
                // recording stopped mid-note - and cut it by exactly the
                // distance its start moved, silently. A note may sit past its
                // part's end; the razor already produces them, which is why the
                // server filter is an overlap test. A snapped length is left
                // past it for the same reason.
                let held = match self.quantize_lengths {
                    true => held_for(note.len, self.quantize_step()),
                    false => note.len,
                };

                if want == note.at && held == note.len {
                    continue;
                }

                let placed = api::Note {
                    at: want,
                    len: held,
                    ..*note
                };

                remove.push(*note);

                add.entry(placed.key())
                    .and_modify(|held: &mut api::Note| held.len = held.len.max(placed.len))
                    .or_insert(placed);
            }

            if remove.is_empty() {
                continue;
            }

            if let Some(roll) = &picked {
                let mut still = (*roll.picked).clone();

                for note in &remove {
                    still.remove(&note.key());
                }

                still.extend(add.keys().copied());

                self.roll = Some(Roll {
                    picked: Rc::new(still),
                    ..roll.clone()
                });
            }

            edits.push(api::EditNotesRequest {
                snippet_id: key.0,
                part: key.1 as u32,
                remove,
                add: add.into_values().collect(),
            });
        }

        let moved = !edits.is_empty();
        if moved {
            self.send_edits(ctx, edits);
        }
        moved
    }

    /// **The keyboard down the left of the pane**, one row per semitone the roll
    /// is showing so that a note's pitch is read off the row it is drawn in.
    ///
    /// Only the C at the foot of each octave is named. The rows are the roll's
    /// own height and there is no room for twelve labels in an octave, and a
    /// keyboard is read by counting from a C anyway.
    ///
    /// **Even that name is withheld once a row is shorter than the word.** Which
    /// rows those are depends on the zoom and on how tall the pane has been
    /// dragged, neither of which is known here, so the stylesheet measures the
    /// key it has actually drawn rather than this guessing from `span`.
    fn editor_keys(&self, ctx: &Context<Self>, pitch: Pitch) -> Html {
        let span = pitch.span.max(1);
        let link = ctx.link();

        let up = link.callback(|e: PointerEvent| {
            e.stop_propagation();
            Msg::KeyUp
        });

        (0..span)
            .filter_map(|step| {
                let note = pitch.low.checked_add(step)?;
                let black = is_black(note);
                let octave = note % 12 == 0;
                let (top, row) = row_of(pitch.low, span, note);

                Some(html! {
                    <span
                        key={note}
                        class={classes!(
                            class::PIANO_KEY,
                            black.then_some(class::PIANO_KEY_BLACK),
                            octave.then_some(class::PIANO_KEY_OCTAVE),
                            self.holding(note).then_some(class::HELD),
                        )}
                        style={format!("top: {top:.4}%; height: {row:.4}%")}
                        data-test="note-key"
                        data-note={note.to_string()}
                        title={self.l10n.text("tracks-roll-key")}
                        onpointerdown={link.batch_callback(move |e: PointerEvent| {
                            if e.button() != 0 {
                                return None;
                            }

                            e.stop_propagation();

                            if let Some(key) = e.target_dyn_into::<web_sys::Element>() {
                                let _ = key.set_pointer_capture(e.pointer_id());
                            }

                            Some(Msg::KeyDown(note))
                        })}
                        onpointerup={up.clone()}
                        onpointercancel={up.clone()}
                    >
                        if octave {
                            <span
                                class={class::PIANO_KEY_NAME}
                                data-test="note-key-name"
                                data-note={note.to_string()}
                            >{pitch_name(note)}</span>
                        }
                    </span>
                })
            })
            .collect()
    }

    /// **Whether the pane is showing this take at all.** Asked by what draws
    /// them and by what quantize moves, because a press whose own title says
    /// *every note the pane is showing* may not reach past the edge of it: with
    /// three takes zoomed so one is visible, quantize moved all three and gave
    /// feedback for one.
    fn shows(&self, placed: Placed<'_>) -> bool {
        let (from, to) = placed.span();
        let left = self.percent_of(from);
        let width = (self.percent_of(to) - left).max(0.2);

        left < 100.0 && left + width > 0.0
    }

    /// Use the list's arrangement so a carried selection changes time and lane
    /// ownership in both places, without changing the stored takes until drop.
    fn editor_takes(
        &self,
        ctx: &Context<Self>,
        tracks: &ById<TrackId, Track>,
        track: &Track,
        pitch: Pitch,
        editing: Editing,
    ) -> Vec<Html> {
        let Some(lane) = tracks
            .values()
            .position(|candidate| candidate.id == track.id)
        else {
            return Vec::new();
        };
        self.arranged(tracks, track, lane)
            .0
            .into_iter()
            .filter(|(placed, _)| {
                editing.shows(placed.snippet.id)
                    && self.is_midi(placed.snippet)
                    && self.shows(*placed)
            })
            .map(|(placed, _)| {
                let snippet = placed.snippet;
                let (from, to) = placed.span();
                let left = self.percent_of(from);
                let width = (self.percent_of(to) - left).max(0.2);

                let take = snippet.len().max(1) as f64;

                html! {
                    <section
                        class={classes!(class::TRACKS_TAKE, class::TRACKS_EDITOR_TAKE)}
                        data-test="editor-take"
                        data-snippet={snippet.id.to_string()}
                        key={placed.key()}
                        style={format!(
                            "left: {left:.4}%; width: {width:.4}%; \
                             --take-top: 0%; --take-height: 100%"
                        )}
                    >
                        {for snippet.parts.iter().enumerate().map(|(at, part)| html! {
                            <span
                                class={class::TRACKS_PART}
                                data-test="editor-part"
                                data-part={at.to_string()}
                                key={at}
                                style={format!(
                                    "left: {:.4}%; width: {:.4}%",
                                    part.start as f64 / take * 100.0,
                                    part.len as f64 / take * 100.0,
                                )}
                            >
                                {self.drawing(ctx, true, true, snippet.id, at, part, pitch,
                                    snippet.at.saturating_add(part.start))}
                            </span>
                        })}
                    </section>
                }
            })
            .collect()
    }
}

/// **How long a note is held once the grid has had its say**, which is the
/// nearest whole number of steps and never fewer than one.
///
/// **A note shorter than a step becomes a step rather than nothing.** Rounding
/// a length to the nearest line takes anything under half a step to zero, and a
/// note of no length is a note deleted - which is not what snapping a length
/// means, and is not something a press called quantize may do. One step is the
/// shortest a grid has a word for.
///
/// Without a grid there is nothing to round to and the note is left as it was
/// played; the press that reaches here is already greyed in that case.
fn held_for(len: u64, step: Option<u64>) -> u64 {
    let Some(step) = step else {
        return len;
    };

    let steps = ((len as f64 / step as f64).round() as u64).max(1);

    steps.saturating_mul(step)
}

#[cfg(test)]
mod tests {
    use super::held_for;

    /// **A length snap rounds to the nearest line and stops at one step.**
    ///
    /// The floor is the whole of the decision. Rounding alone takes anything
    /// under half a step to nothing, and a note of no length is a note
    /// deleted - a press called quantize may move what was played, and may not
    /// throw it away. So the shortest a snap leaves is one step, which is the
    /// shortest length a grid has a word for.
    #[test]
    fn a_snapped_length_is_never_shorter_than_one_step() {
        let step = Some(4_800);

        assert_eq!(held_for(4_800, step), 4_800, "a length already on a line");
        assert_eq!(held_for(5_000, step), 4_800, "rounded down to the nearest");
        assert_eq!(held_for(7_300, step), 9_600, "and up where that is nearer");
        assert_eq!(held_for(9_600, step), 9_600);

        for len in [1, 100, 2_399, 2_400] {
            assert_eq!(
                held_for(len, step),
                4_800,
                "a note of {len} frames is shorter than a step and must not vanish"
            );
        }

        assert_eq!(held_for(0, step), 4_800, "and neither may a note of none");
    }

    /// **Snapping twice is snapping once**, which is what makes the press safe
    /// to try: a passage already on the grid comes back as it was played.
    #[test]
    fn snapping_a_length_twice_is_snapping_it_once() {
        let step = Some(4_800);

        for len in [0, 1, 2_400, 4_800, 5_000, 7_300, 48_000] {
            let once = held_for(len, step);
            assert_eq!(held_for(once, step), once, "{len} frames moved twice");
        }
    }

    /// Without a grid there is nothing to round to, and what was played is what
    /// is left.
    #[test]
    fn a_length_with_no_grid_to_snap_to_is_left_alone() {
        for len in [0, 1, 4_800, 7_300] {
            assert_eq!(held_for(len, None), len);
        }
    }
}
