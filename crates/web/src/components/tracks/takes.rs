use super::*;

impl Tracks {
    /// A take-shaped preview for a library recording that has not been placed
    /// yet. It deliberately shares the take's positioning variables while its
    /// own class makes the pending insertion distinct from a moved take.
    pub(crate) fn library_ghost(&self, at: u64, len: u64) -> Html {
        let left = self.percent_of(at);
        let width = (self.percent_of(at.saturating_add(len)) - left).max(0.2);
        let seen = left < 100.0 && left + width > 0.0;

        html! {
            <section
                class="tracks-take tracks-library-ghost"
                style={format!(
                    "left: {left:.4}%; width: {width:.4}%; \
                     --take-top: 0%; --take-height: 100%",
                )}
                data-test="library-take-ghost"
                data-at={at.to_string()}
                data-len={len.to_string()}
                aria-hidden="true"
            >
                if seen {
                    <span class="tracks-take-label">{self.l10n.text("tracks-library-take-ghost")}</span>
                }
            </section>
        }
    }

    /// **The stretches of a take that a take stacked in front of it wins
    /// outright**, because the audio store never mixes two overlapping takes:
    /// whichever sorts later by `(ord, at, id)` replaces the other sample for
    /// sample wherever their spans cross, rather than the two crossfading. A
    /// returned stretch is not heard at all while the lane plays. Empty for a
    /// take nothing can win against: one already muted or still recording, and
    /// any MIDI take, whose notes from every take on the lane sound together
    /// regardless of stacking order.
    fn shadowed(&self, track: &Track, snippet: &Snippet) -> Vec<(u64, u64)> {
        if snippet.muted || snippet.recording || self.is_midi(snippet) {
            return Vec::new();
        }

        let key = (snippet.ord, snippet.at, snippet.id);

        let fronts = track.snippets.values().filter(|other| {
            other.id != snippet.id
                && (other.ord, other.at, other.id) > key
                && !other.muted
                && !other.recording
                && !self.is_midi(other)
        });

        shadow_of(snippet.at, snippet.len(), fronts.map(|s| (s.at, s.len())))
    }

    /// **Why this take looks broken, in one plain sentence -- if it does at
    /// all.** The lane's own mark and the take's menu both read this rather
    /// than each keeping a separate look at the same fact: a snippet whose
    /// recording is nowhere in `Global::recordings` at all (its row is gone,
    /// which is the same dead end whether the take never got one or the
    /// recording it named was removed out from under it); the same recording
    /// already known broken -- `Global::recording_problems`, populated the
    /// moment this recording last synced (see `RecordingUpdatedEvent::problem`
    /// and `app.rs`, worded here as a take's since a recording can sync before
    /// any take names it) as much as by a rebuild, check, play, or repair that
    /// failed against it; or, simplest of all, a finished take whose file
    /// turned out to hold no audio at all, the same fact the take player
    /// shows on its own (93dd7ee4) but read here straight off the recording's
    /// own frame count, without opening it -- which also tells a take that
    /// starts past the end of a shorter file its recording was relinked to.
    fn take_problem(&self, snippet: &Snippet, recording: Option<&Recording>) -> Option<AttrValue> {
        let Some(recording) = recording else {
            return Some(self.l10n.text("tracks-take-recording-missing"));
        };

        if let Some(problem) = self
            .global
            .recording_problems()
            .borrow()
            .get(&snippet.recording_id())
        {
            return Some(match problem.synced {
                Some(refusal) => self.l10n.text(synced_take_problem_key(refusal)),
                None => AttrValue::from(problem.message.clone()),
            });
        }

        if !snippet.recording && recording.frames == 0 {
            return Some(self.l10n.text("tracks-take-player-no-audio"));
        }

        if !snippet.recording
            && !recording.signal.is_midi()
            && api::parts::stranded(&snippet.parts, recording.id, recording.frames)
        {
            return Some(self.l10n.text("tracks-take-past-end"));
        }

        None
    }

    /// One take, drawn where it sits and as wide as it is long.
    pub(crate) fn take(
        &self,
        ctx: &Context<Self>,
        track: &Track,
        take: Placed<'_>,
        row: usize,
        stacked: usize,
    ) -> Html {
        let Placed { snippet, at, .. } = take;
        let snippet_id = snippet.id;

        let selected = self.selected.contains(&snippet_id);

        let left = self.percent_of(at);
        let width = (self.percent_of(at + snippet.len()) - left).max(0.2);

        let seen = left < 100.0 && left + width > 0.0;

        let recording = self
            .global
            .recordings()
            .borrow()
            .get(&snippet.recording_id())
            .cloned();
        let graph = self.samples.samples().borrow().sample_rate();

        let stale = recording
            .as_ref()
            .is_some_and(|r| graph != 0 && r.rate != 0 && r.rate != graph);

        let fits = self.fits(track, snippet);
        let problem = self.take_problem(snippet, recording.as_ref());

        let class = classes!(
            "tracks-take",
            selected.then_some("selected"),
            snippet.recording.then_some("recording"),
            stale.then_some("stale"),
            (!fits).then_some("mismatched"),
            problem.is_some().then_some("no-audio"),
            snippet.muted.then_some("muted"),
        );

        let recording = snippet.recording;
        let midi = self.is_midi(snippet);
        let pitch = self.pitch_of(track);
        let velocity = self.lane_height(track.id) / stacked.max(1) as u32 >= VELOCITY_ROOM;

        let presses = self.take_presses(ctx, snippet_id);

        let onpointerdown = presses.press.clone();
        let oncontextmenu = presses.menu.clone();

        let shadow = self.shadowed(track, snippet);

        let title = self.take_title(track, snippet, at, fits, !shadow.is_empty(), problem);

        html! {
            <section
                {class}
                style={format!(
                    "left: {left:.4}%; width: {width:.4}%; \
                     --take-top: {:.4}%; --take-height: {:.4}%",
                    row as f64 / stacked as f64 * 100.0,
                    100.0 / stacked as f64,
                )}
                data-test="take"
                data-snippet={snippet_id.to_string()}
                data-at={at.to_string()}
                data-len={snippet.len().to_string()}
                key={snippet_id}
                {onpointerdown}
                {oncontextmenu}
                {title}
            >
                if seen {
                    {for snippet.parts.iter().enumerate().map(|(index, part)| {
                        let take = snippet.len().max(1) as f64;

                        html! {
                            <span
                                class="tracks-part"
                                data-test="take-part"
                                data-part={index.to_string()}
                                key={index}
                                style={format!(
                                    "left: {:.4}%; width: {:.4}%",
                                    part.start as f64 / take * 100.0,
                                    part.len as f64 / take * 100.0,
                                )}
                            >
                                {self.drawing(ctx, midi, velocity, snippet_id, index, part, pitch,
                                    at.saturating_add(part.start))}
                            </span>
                        }
                    })}
                }
                if seen {
                    {for shadow.iter().enumerate().map(|(index, &(from, to))| {
                        let take = snippet.len().max(1) as f64;
                        let left = from.saturating_sub(snippet.at) as f64 / take * 100.0;
                        let width = to.saturating_sub(snippet.at) as f64 / take * 100.0 - left;

                        html! {
                            <span
                                class="tracks-shadow"
                                data-test="take-shadow"
                                data-from={from.to_string()}
                                data-to={to.to_string()}
                                key={index}
                                style={format!("left: {left:.4}%; width: {width:.4}%")}
                            />
                        }
                    })}
                }
                {for snippet.crossings().map(|(at, from, to)| {
                    self.crossing(ctx, snippet, at, from, to)
                })}
                if !recording {
                    {self.fade_handle(ctx, snippet, false)}
                    {self.fade_handle(ctx, snippet, true)}
                }
                {self.take_menu(ctx, track, snippet)}
                if !recording {
                    {Self::edge(&presses, false)}
                    {Self::edge(&presses, true)}
                }
            </section>
        }
    }

    /// **What one part of a take is drawn as**, which is the recording's signal
    /// and nothing else: audio is a waveform, MIDI is a piano roll. `velocity`
    /// says whether the take is drawn tall enough to carry a velocity lane under
    /// that roll; see [`VELOCITY_ROOM`].
    pub(crate) fn drawing(
        &self,
        ctx: &Context<Self>,
        midi: bool,
        velocity: bool,
        snippet_id: SnippetId,
        at: usize,
        part: &crate::state::Part,
        pitch: Pitch,
        placed_at: u64,
    ) -> Html {
        if midi {
            let (notes, picked, nudge) = self.roll_of(snippet_id, at);

            return html! {
                <PianoRoll
                    {notes}
                    {picked}
                    offset={part.offset}
                    len={part.len}
                    low={pitch.low}
                    span={pitch.span}
                    {nudge}
                    lane={velocity}
                    band={self.note_band_of(snippet_id, at)}
                    continuation_title={self.l10n.text("tracks-note-continuation")}
                    press={self.note_press(ctx, snippet_id, at)} />
            };
        }

        let held = self.peaks.get(&(snippet_id, at));
        let span = (self.span * self.rate()).ceil().max(1.0) as u64;
        let start = (self.start * self.rate()) as u64;
        let recording_frame = |frame: u64| {
            (i128::from(part.offset) + i128::from(frame) - i128::from(placed_at))
                .clamp(0, i128::from(u64::MAX)) as u64
        };
        let visible = recording_frame(start)..recording_frame(start.saturating_add(span));

        html! {
            <Waveform
                peaks={held.cloned()}
                offset={part.offset}
                {visible}
                {span}
                viewport={self.ruler_width}
                len={part.len} />
        }
    }

    /// A take's tooltip, rebuilt only once something it says has moved. Its
    /// inputs are the lane, the take's place and the graph's rate, none of which
    /// the meter frame touches.
    fn take_title(
        &self,
        track: &Track,
        snippet: &Snippet,
        at: u64,
        fits: bool,
        shadowed: bool,
        problem: Option<AttrValue>,
    ) -> AttrValue {
        let len = snippet.len();
        let rate = self.rate();

        let mismatch = (!fits)
            .then(|| self.widths(track, snippet))
            .flatten()
            .map(|(take, feed)| (take, feed, self.feed_name(track)));

        let mut titles = self.titles.borrow_mut();

        if let Some(held) = titles.get(&snippet.id)
            && held.at == at
            && held.len == len
            && held.rate == rate
            && held.name == track.name
            && held.mismatch == mismatch
            && held.shadowed == shadowed
            && held.problem == problem
        {
            return held.title.clone();
        }

        let mut built = self.l10n.msg(
            "tracks-take-title",
            &args([
                ("track", track.name.clone()),
                ("at", timecode(at as f64 / rate)),
                ("len", timecode(len as f64 / rate)),
            ]),
        );

        if !fits && let Some(reason) = self.mismatch(track, snippet) {
            built.push_str(". ");
            built.push_str(&reason);
        }

        if shadowed {
            built.push_str(". ");
            built.push_str(&self.l10n.text("tracks-take-shadowed"));
        }

        if let Some(problem) = &problem {
            built.push_str(". ");
            built.push_str(problem);
        }

        let title = AttrValue::from(built);

        titles.insert(
            snippet.id,
            TakeTitle {
                at,
                len,
                rate,
                name: track.name.clone(),
                mismatch,
                shadowed,
                problem,
                title: title.clone(),
            },
        );

        title
    }

    /// One take's presses, made the first time it is drawn and kept until the
    /// take goes or the tool changes.
    fn take_presses(&self, ctx: &Context<Self>, snippet_id: SnippetId) -> Rc<TakePresses> {
        self.take_presses
            .borrow_mut()
            .entry(snippet_id)
            .or_insert_with(|| {
                Rc::new(TakePresses::new(
                    ctx.link(),
                    snippet_id,
                    self.tool,
                    &self.ruler,
                    &self.lanes,
                ))
            })
            .clone()
    }

    /// Whether a take can be dragged, which a take being recorded cannot.
    pub(crate) fn draggable(&self, snippet_id: SnippetId) -> bool {
        self.global
            .tracks()
            .borrow()
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == snippet_id)
            .is_some_and(|s| !s.recording)
    }

    /// One edge of a take, as something to take hold of.
    fn edge(presses: &TakePresses, right: bool) -> Html {
        let onpointerdown = if right {
            presses.end.clone()
        } else {
            presses.start.clone()
        };

        html! {
            <span
                class={classes!("tracks-edge", right.then_some("right"))}
                data-test={if right { "take-end" } else { "take-start" }}
                {onpointerdown}
            />
        }
    }

    /// Where a recording's file is, as a path somebody can paste elsewhere.
    pub(super) fn take_path(&self, recording: &Recording) -> String {
        let transport = self.global.transport();
        let directory = transport.borrow().directory.clone();

        if directory.is_empty() {
            return recording.file.clone();
        }

        format!("{}/{}", directory.trim_end_matches('/'), recording.file)
    }

    /// Why a recording cannot be played, where the reason is its rate.
    pub(super) fn rate_note(&self, recording: &Recording) -> Html {
        let graph = self.samples.samples().borrow().sample_rate();

        if graph == 0 || recording.rate == 0 || recording.rate == graph {
            return Html::default();
        }

        html! {
            <menu-note data-test="take-rate-mismatch">
                {self.l10n.msg(
                    "tracks-take-rate-mismatch",
                    &args([
                        ("take", recording.rate.to_string()),
                        ("graph", graph.to_string()),
                    ]),
                )}
            </menu-note>
        }
    }

    /// The question this window asks before a batch of takes goes for good.
    /// A lane itself is removed from its own settings page now, which carries
    /// the same kind of prompt for whatever it is aimed at.
    pub(crate) fn prompts(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let takes = (self.removing_takes && !self.selected.is_empty()).then(|| {
            let alone = self
                .selected
                .iter()
                .filter(|id| self.is_only_take(**id))
                .count();

            html! {
                <Confirm
                    prompt={self.l10n.msg(
                        "tracks-remove-takes-prompt",
                        &args([("count", self.selected.len().to_string())]),
                    )}
                    cost={self.l10n.msg(
                        "tracks-remove-takes-cascade",
                        &args([("count", alone.to_string())]),
                    )}
                    action={self.l10n.text("tracks-remove")}
                    anchor={self.edit_anchor.clone()}
                    onconfirm={link.callback(|()| Msg::RemoveSnippet)}
                    oncancel={link.callback(|()| Msg::ArmRemoveTakes(false))}
                    test="take-remove-confirm"
                />
            }
        });

        html! { <>{takes}</> }
    }

    /// Whether this take is the only one playing its recording.
    fn is_only_take(&self, snippet_id: SnippetId) -> bool {
        let tracks = self.global.tracks().borrow();

        let Some(recording) = tracks
            .values()
            .flat_map(|t| t.snippets.values())
            .find(|s| s.id == snippet_id)
            .map(|s| s.recording_id())
        else {
            return false;
        };

        tracks
            .values()
            .flat_map(|t| t.snippets.values())
            .filter(|s| s.recording_id() == recording)
            .count()
            <= 1
    }

    /// **The menu one take is right-clicked for.** Everything naming the
    /// recording behind the take -- its file, its name, and the item opening
    /// the Library on it -- hangs off `recordings.get`, so a take whose
    /// recording is not in the project at all (`tracks-take-recording-missing`)
    /// is offered none of it rather than an item leading somewhere the Library
    /// has no row for.
    fn take_menu(&self, ctx: &Context<Self>, track: &Track, snippet: &Snippet) -> Html {
        let Some(aimed) = self.menu.filter(|m| m.at == snippet.id) else {
            return Html::default();
        };

        let link = ctx.link();
        let snippet_id = snippet.id;
        let start = snippet.at;
        let end = snippet.at.saturating_add(snippet.len());
        let icon = |name: &'static str| html! { <icon name={name} /> };

        let track_id = track.id;
        let fold = track.fold;
        let widths = self.widths(track, snippet);
        let mismatch = widths.and_then(|_| self.mismatch(track, snippet));

        let joinable = self.selected.len() > 1
            && self.selected.contains(&snippet_id)
            && self.can_join_selection();
        let faded = snippet.is_faded();

        let (fold_title, fold_label, fold_icon) = if widths.is_some_and(|(t, f)| t > f) {
            (
                "tracks-fold-down",
                "tracks-fold-down-label",
                "arrows-pointing-in",
            )
        } else {
            (
                "tracks-fold-up",
                "tracks-fold-up-label",
                "arrows-pointing-out",
            )
        };

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recordings.get(&snippet.recording_id());
        let problem = self.take_problem(snippet, recording);

        let can_play = recording
            .filter(|r| !r.signal.is_midi())
            .is_some_and(|_| player_target(&self.global, track).is_some());

        let takes = self
            .global
            .tracks()
            .borrow()
            .values()
            .flat_map(|t| t.snippets.values())
            .filter(|s| s.recording_id() == snippet.recording_id())
            .count();

        let mut heard = vec![
            MenuRow::glyph(
                "take-mute",
                "speaker-x-mark",
                self.l10n.text(if snippet.recording {
                    "tracks-take-mute-recording"
                } else {
                    "tracks-take-mute"
                }),
                link.callback(move |_: MouseEvent| Msg::ToggleTakeMute(snippet_id)),
            )
            .active(snippet.muted)
            .disabled(snippet.recording)
            .render(),
        ];

        if can_play {
            heard.push(
                MenuRow::glyph(
                    "take-play",
                    "play",
                    self.l10n.text("tracks-take-play"),
                    link.callback(move |_: MouseEvent| Msg::PlayTake(snippet_id)),
                )
                .render(),
            );

            heard.push(
                MenuRow::glyph(
                    "take-add-to-playlist",
                    "queue-list",
                    self.l10n.text("tracks-take-add-to-playlist"),
                    link.callback(move |_: MouseEvent| Msg::AddTakeToPlaylist(snippet_id)),
                )
                .render(),
            );
        }

        if recording.is_some_and(|r| !r.signal.is_midi()) {
            let recording_id = snippet.recording_id();
            let rebuilding = self.rebuilding_peaks.contains(&recording_id)
                || self.global.recording_rebuilding(recording_id);

            heard.push(
                MenuRow::glyph(
                    "take-rebuild-peaks",
                    "arrow-path",
                    self.l10n.text(if snippet.recording {
                        "tracks-take-rebuild-peaks-recording"
                    } else if rebuilding {
                        "tracks-take-rebuild-peaks-running"
                    } else {
                        "tracks-take-rebuild-peaks"
                    }),
                    link.callback(move |_: MouseEvent| Msg::RebuildPeaks(recording_id)),
                )
                .disabled(
                    snippet.recording || rebuilding || self.global.recording_busy(recording_id),
                )
                .busy(rebuilding)
                .render(),
            );
        }

        html! {
            <ContextMenu
                icon="map-pin"
                prompt={self.l10n.text("tracks-take-menu")}
                at={aimed.point()}
                on_close={link.callback(|()| Msg::MenuFor(None))}
            >
                if let Some(recording) = recording {
                    <crate::ui::RecordingProgress recording_id={recording.id} />
                    <menu-identity>
                        <data
                            class="fill"
                            data-test="take-recording"
                            value={recording.file.clone()}
                            title={self.take_path(recording)}
                        >
                            {recording.file.clone()}
                        </data>

                        <bullet
                            data-test="take-users"
                            title={self.l10n.msg(
                                "tracks-take-users-hint",
                                &args([("count", takes.to_string())]),
                            )}
                        >
                            {takes.to_string()}
                        </bullet>

                        <TakeLocation
                            path={self.take_path(recording)}
                            folder={TakeFolder::Recording(recording.id)}
                            icon_class={classes!("identity-glyph")}
                            copy_test="take-copy-path"
                            reveal_test="take-reveal"
                        />
                    </menu-identity>

                    <menu-label
                        data-test="take-name-label"
                        title={self.l10n.text("tracks-take-name-hint")}
                    >
                        {self.l10n.text("tracks-take-name")}
                    </menu-label>
                    <NameField
                        test="take-rename"
                        name={AttrValue::from(snippet.name.clone())}
                        placeholder={AttrValue::from(recording.file.clone())}
                        oncommit={link.callback(move |name: String| Msg::RenameTake(snippet_id, name))}
                    />

                    {menu_item(
                        "source",
                        "take-show-in-library",
                        self.l10n.text("tracks-take-library").to_string(),
                        self.l10n.text("tracks-take-library-label").to_string(),
                        icon("rectangle-stack"),
                        None,
                        {
                            let recording_id = recording.id;
                            link.callback(move |_: MouseEvent| Msg::ShowInLibrary(recording_id))
                        },
                    )}
                }

                if let Some(recording) = recording {
                    {self.rate_note(recording)}

                    if recording.signal.is_midi() {
                        <menu-label data-test="take-format-label">{self.l10n.text("tracks-capture-notes-label")}</menu-label>
                        <MidiFormat rate={recording.rate} test="take-midi-format" />
                    } else {
                        <menu-label data-test="take-format-label">{self.l10n.text("tracks-capture-audio-label")}</menu-label>
                        <Format
                            rate={recording.rate}
                            channels={recording.channels}
                            format={recording.format}
                            test="take-format"
                        />
                    }
                }

                if let Some(problem) = problem {
                    <menu-note data-test="take-problem">{problem}</menu-note>
                    <menu-group>
                        {menu_item(
                            "source",
                            "take-problem-log",
                            self.l10n.text("tracks-take-problem-log").to_string(),
                            self.l10n.text("tracks-take-problem-log-label").to_string(),
                            icon("document-text"),
                            None,
                            {
                                let recording_id = snippet.recording_id();
                                link.callback(move |_: MouseEvent| Msg::ShowInLibrary(recording_id))
                            },
                        )}
                    </menu-group>
                }

                if let Some(mismatch) = mismatch {
                    <menu-note data-test="take-mismatch">{mismatch}</menu-note>
                    <menu-group>
                        {menu_item(
                            "remove",
                            "take-refuse",
                            self.l10n.text("tracks-fold-refuse").to_string(),
                            self.l10n.text("tracks-fold-refuse-label").to_string(),
                            icon("no-symbol"),
                            Some(fold == api::Fold::Refuse),
                            link.callback(move |_: MouseEvent| {
                                Msg::SetFold(track_id, api::Fold::Refuse)
                            }),
                        )}
                        {menu_item(
                            "source",
                            "take-fold",
                            self.l10n.text(fold_title).to_string(),
                            self.l10n.text(fold_label).to_string(),
                            icon(fold_icon),
                            Some(fold == api::Fold::Natural),
                            link.callback(move |_: MouseEvent| {
                                Msg::SetFold(track_id, api::Fold::Natural)
                            }),
                        )}
                    </menu-group>
                }

                if joinable || faded {
                    <menu-group>
                        if joinable {
                            {menu_item(
                                "source",
                                "take-join",
                                self.l10n.text("tracks-join").to_string(),
                                self.l10n.text("tracks-join-label").to_string(),
                                icon("arrows-pointing-in"),
                                None,
                                link.callback(|_: MouseEvent| Msg::JoinSelected),
                            )}
                        }
                        if faded {
                            {menu_item(
                                "source",
                                "take-separate",
                                self.l10n.text("tracks-part").to_string(),
                                self.l10n.text("tracks-part-label").to_string(),
                                icon("arrows-pointing-out"),
                                None,
                                link.callback(|_: MouseEvent| Msg::PartSelected),
                            )}
                        }
                    </menu-group>
                }

                if self.is_midi(snippet) {
                    <menu-label>{self.l10n.text("tracks-notes")}</menu-label>
                    {block_row([menu_block(
                        "source",
                        "take-edit-notes",
                        self.l10n.text("tracks-take-edit-notes").to_string(),
                        self.l10n.text("tracks-take-edit-notes-label").to_string(),
                        icon("pencil-square"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::EditTakeNotes(snippet_id)),
                    )])}
                    {block_row([
                        menu_block(
                            "source",
                            "notes-all",
                            self.l10n.text("tracks-notes-all").to_string(),
                            self.l10n.text("tracks-notes-all-label").to_string(),
                            icon("squares-2x2"),
                            None,
                            link.callback(|_: MouseEvent| Msg::PickAllNotes),
                        ),
                        menu_block(
                            "remove",
                            "notes-remove",
                            self.l10n.text("tracks-notes-remove").to_string(),
                            self.l10n.text("tracks-notes-remove-label").to_string(),
                            icon("trash"),
                            None,
                            link.callback(|_: MouseEvent| Msg::RemoveNotes),
                        ),
                    ])}
                    {block_row([
                        menu_block(
                            "source",
                            "notes-louder",
                            self.l10n.text("tracks-notes-louder").to_string(),
                            self.l10n.text("tracks-notes-louder-label").to_string(),
                            icon("chevron-double-up"),
                            None,
                            link.callback(|_: MouseEvent| Msg::NudgeVelocity(VELOCITY_STEP)),
                        ),
                        menu_block(
                            "source",
                            "notes-softer",
                            self.l10n.text("tracks-notes-softer").to_string(),
                            self.l10n.text("tracks-notes-softer-label").to_string(),
                            icon("chevron-double-down"),
                            None,
                            link.callback(|_: MouseEvent| Msg::NudgeVelocity(-VELOCITY_STEP)),
                        ),
                    ])}
                }

                <menu-label>{self.l10n.text("tracks-menu-heard")}</menu-label>
                <menu-group class="segmented">{for heard}</menu-group>

                <menu-label>{self.l10n.text("tracks-menu-playhead")}</menu-label>
                {block_row([
                    menu_block(
                        "play",
                        "playhead-to-start",
                        self.l10n.text("tracks-playhead-to-start").to_string(),
                        self.l10n.text("tracks-playhead-to-start-label").to_string(),
                        icon("playhead-start"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::PlayheadTo(start)),
                    ),
                    menu_block(
                        "play",
                        "playhead-to-end",
                        self.l10n.text("tracks-playhead-to-end").to_string(),
                        self.l10n.text("tracks-playhead-to-end-label").to_string(),
                        icon("playhead-end"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::PlayheadTo(end)),
                    ),
                ])}
            </ContextMenu>
        }
    }

    /// Join is offered only when the authoritative local model says every
    /// selected finished take belongs to this lane and touches its neighbour.
    fn can_join_selection(&self) -> bool {
        let tracks = self.global.tracks().borrow();
        let takes = tracks
            .values()
            .flat_map(|track| {
                track.snippets.values().filter_map(|take| {
                    self.selected.contains(&take.id).then_some((
                        track.id,
                        take.at,
                        take.len(),
                        take.recording,
                    ))
                })
            })
            .collect::<Vec<_>>();
        takes.len() == self.selected.len() && join_selection_allowed(&takes)
    }

    /// Where the last take on any lane ends, in frames.
    pub(crate) fn last_take(&self) -> u64 {
        self.global
            .tracks()
            .borrow()
            .values()
            .flat_map(|track| track.snippets.values())
            .map(|snippet| snippet.at.saturating_add(snippet.len()))
            .max()
            .unwrap_or(0)
    }

    /// Ask the browser to save the lanes the selection is on, or every lane if
    /// nothing is selected.
    pub(crate) fn export(&self, takes: bool) {
        let tracks = self.global.tracks().borrow();
        let mut query = String::new();

        let mut push = |key: &str, id: String| {
            query.push(if query.is_empty() { '?' } else { '&' });
            query.push_str(key);
            query.push('=');
            query.push_str(&id);
        };

        if takes && !self.selected.is_empty() {
            let mut ordered = tracks
                .values()
                .flat_map(|t| t.snippets.values())
                .filter(|s| self.selected.contains(&s.id))
                .collect::<Vec<_>>();

            ordered.sort_by_key(|s| (s.at, s.id));

            for snippet in ordered {
                push("snippet", snippet.id.to_string());
            }
        } else {
            let selected: HashSet<TrackId> = self
                .selected
                .iter()
                .filter_map(|snippet| self.global.track_of(*snippet))
                .collect();

            for track in tracks.values() {
                if !selected.is_empty() && !selected.contains(&track.id) {
                    continue;
                }

                push("track", track.id.to_string());
            }
        }

        if query.is_empty() {
            return;
        }

        let Some(window) = web_sys::window() else {
            return;
        };

        let _ = window
            .location()
            .set_href(&format!("/tracks/export{query}"));
    }
}

fn join_selection_allowed(takes: &[(api::TrackId, u64, u64, bool)]) -> bool {
    let Some((track, ..)) = takes.first() else {
        return false;
    };
    if takes
        .iter()
        .any(|(id, _, _, recording)| id != track || *recording)
    {
        return false;
    }
    let mut ordered = takes.to_vec();
    ordered.sort_by_key(|(_, at, _, _)| *at);
    ordered
        .windows(2)
        .all(|pair| pair[1].1 <= pair[0].1.saturating_add(pair[0].2))
}

/// **Where a take of `(at, len)` is covered by any of `fronts`**, each also
/// given as `(at, len)` and already known to sort ahead of it -- merged into
/// the fewest stretches that say the same thing. See [`Tracks::shadowed`],
/// which is the only caller and does the sorting and filtering this leaves
/// out.
fn shadow_of(at: u64, len: u64, fronts: impl Iterator<Item = (u64, u64)>) -> Vec<(u64, u64)> {
    let to = at.saturating_add(len);

    let mut covering: Vec<(u64, u64)> = fronts
        .filter_map(|(other_at, other_len)| {
            let start = at.max(other_at);
            let end = to.min(other_at.saturating_add(other_len));
            (start < end).then_some((start, end))
        })
        .collect();

    covering.sort_unstable();

    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(covering.len());

    for span in covering {
        match merged.last_mut() {
            Some(last) if span.0 <= last.1 => last.1 = last.1.max(span.1),
            _ => merged.push(span),
        }
    }

    merged
}

/// What a problem the desk synced for a recording says on a take that plays
/// it, in the take's own words: the synced message is the library row's.
fn synced_take_problem_key(refusal: api::ActionRefusal) -> &'static str {
    match refusal {
        api::ActionRefusal::Removed => "tracks-take-recording-removed",
        api::ActionRefusal::Missing => "tracks-take-file-missing",
        api::ActionRefusal::Recording => "tracks-take-rebuild-refused-recording",
        api::ActionRefusal::Unreadable => "tracks-take-rebuild-refused-unreadable",
        api::ActionRefusal::Busy => "tracks-take-rebuild-refused-busy",
        api::ActionRefusal::Stale | api::ActionRefusal::Failed => {
            "tracks-take-rebuild-refused-failed"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{join_selection_allowed, shadow_of};
    use api::TrackId;

    #[test]
    fn join_gate_requires_one_finished_adjacent_lane() {
        let lane = TrackId::new(1);
        let other = TrackId::new(2);
        assert!(join_selection_allowed(&[
            (lane, 0, 10, false),
            (lane, 10, 5, false)
        ]));
        assert!(join_selection_allowed(&[
            (lane, 0, 10, false),
            (lane, 9, 5, false)
        ]));
        assert!(!join_selection_allowed(&[
            (lane, 0, 10, false),
            (lane, 11, 5, false)
        ]));
        assert!(!join_selection_allowed(&[
            (lane, 0, 10, true),
            (lane, 10, 5, false)
        ]));
        assert!(!join_selection_allowed(&[
            (lane, 0, 10, false),
            (other, 10, 5, false)
        ]));
    }

    /// **Nothing in front leaves nothing shadowed.**
    #[test]
    fn a_take_nothing_overlaps_is_not_shadowed() {
        assert_eq!(shadow_of(0, 1_000, std::iter::empty()), []);
        assert_eq!(shadow_of(0, 1_000, std::iter::once((1_000, 500))), []);
    }

    /// **A front take that only partly overlaps only shadows that part.**
    #[test]
    fn an_overlap_shadows_only_the_shared_stretch() {
        assert_eq!(
            shadow_of(0, 1_000, std::iter::once((800, 500))),
            [(800, 1_000)]
        );
    }

    /// **A front take that starts inside and ends beyond shadows to the end.**
    #[test]
    fn a_front_take_wholly_inside_shadows_just_that_stretch() {
        assert_eq!(
            shadow_of(0, 1_000, std::iter::once((200, 100))),
            [(200, 300)]
        );
    }

    /// **Two front takes that themselves overlap merge into one stretch**,
    /// because what a listener hears is silence across the whole of it, not
    /// two takes worth of reason for the same silence.
    #[test]
    fn overlapping_fronts_merge_into_one_stretch() {
        assert_eq!(
            shadow_of(0, 1_000, [(100, 300), (300, 300)].into_iter()),
            [(100, 600)]
        );
    }

    /// **Two front takes with a gap between them leave that gap audible.**
    #[test]
    fn a_gap_between_fronts_is_not_shadowed() {
        assert_eq!(
            shadow_of(0, 1_000, [(0, 100), (900, 100)].into_iter()),
            [(0, 100), (900, 1_000)]
        );
    }
}
