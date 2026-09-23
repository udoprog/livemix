use super::*;

/// Pack a lane's takes into rows, so two that overlap are both visible.
pub(crate) fn stack(mut ordered: Vec<Placed<'_>>) -> (Vec<(Placed<'_>, usize)>, usize) {
    ordered.sort_by_key(|p| std::cmp::Reverse((p.ord, p.at, p.snippet.id)));

    let mut rows: Vec<Vec<(u64, u64)>> = Vec::new();
    let mut placed = Vec::with_capacity(ordered.len());

    for take in ordered {
        let span = take.span();

        let row = rows
            .iter()
            .position(|row| row.iter().all(|&(from, to)| span.1 <= from || span.0 >= to))
            .unwrap_or_else(|| {
                rows.push(Vec::new());
                rows.len() - 1
            });

        rows[row].push(span);
        placed.push((take, row));
    }

    let stacked = rows.len().max(1);
    (placed, stacked)
}

impl Tracks {
    /// The strips a lane can be made on, or repointed to.
    fn lane_anchors(&self, track_id: TrackId) -> (NodeRef, NodeRef) {
        self.anchors
            .borrow_mut()
            .entry(track_id)
            .or_insert_with(|| (NodeRef::default(), NodeRef::default()))
            .clone()
    }

    /// Where a lane's source picker places itself.
    pub(crate) fn lane_source_anchor(&self, track_id: TrackId) -> NodeRef {
        let (source, head) = self.lane_anchors(track_id);

        if source.get().is_some() { source } else { head }
    }

    /// How tall a lane is drawn.
    pub(crate) fn lane_height(&self, track_id: TrackId) -> u32 {
        let height = self
            .global
            .tracks()
            .borrow()
            .get(&track_id)
            .map(|t| t.height)
            .unwrap_or(0);

        if height == 0 {
            LANE_HEIGHT
        } else {
            height.clamp(MIN_LANE_HEIGHT, MAX_LANE_HEIGHT)
        }
    }

    /// Every take a sweep covers.
    pub(crate) fn lane_of(&self, snippet_id: SnippetId) -> Option<usize> {
        self.global
            .tracks()
            .borrow()
            .values()
            .position(|t| t.snippets.contains_key(&snippet_id))
    }

    /// Which lane a pointer is over, or `None` past either end of the column.
    pub(crate) fn lane_at(&self, y: f64) -> Option<usize> {
        let tracks = self.global.tracks().borrow();

        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        if y < top {
            return None;
        }

        for (index, track) in tracks.values().enumerate() {
            let bottom = top + f64::from(self.lane_height(track.id));

            if y < bottom {
                return Some(index);
            }

            top = bottom;
        }

        None
    }

    /// How many lanes a drag would move the selection down the column.
    pub(crate) fn lane_delta(&self, drag: Drag) -> isize {
        let delta = drag.to_lane as isize - drag.from_lane as isize;

        if delta == 0 {
            return 0;
        }

        let tracks = self.global.tracks().borrow();
        let lanes = tracks.values().count();

        let mut highest = usize::MAX;
        let mut lowest = 0;

        for (index, track) in tracks.values().enumerate() {
            if track
                .snippets
                .values()
                .any(|s| self.selected.contains(&s.id) && !s.recording)
            {
                highest = highest.min(index);
                lowest = lowest.max(index);
            }
        }

        if highest == usize::MAX {
            return 0;
        }

        delta.clamp(
            -(highest as isize),
            lanes.saturating_sub(1 + lowest) as isize,
        )
    }

    /// Every take that lands in one lane, where it lands, and which row it is
    /// drawn in — the gesture in force.
    pub(super) fn arranged<'a>(
        &self,
        tracks: &'a ById<TrackId, Track>,
        track: &'a Track,
        lane: usize,
    ) -> (Vec<(Placed<'a>, usize)>, usize) {
        let drag = self.drag;

        let crossing = drag.map(|d| self.lane_delta(d)).unwrap_or(0);
        let moved = drag.map(|d| self.snapped(d)).unwrap_or(0);

        let mut here = Vec::new();

        let mut push = |index: usize, snippet: &'a Snippet| {
            let carried = self.selected.contains(&snippet.id) && !snippet.recording;

            let lands = if carried {
                index.saturating_add_signed(crossing)
            } else {
                index
            };

            if lands != lane {
                return;
            }

            let at = if carried {
                snippet.at.saturating_add_signed(moved)
            } else {
                snippet.at
            };

            here.push(Placed {
                snippet,
                at,
                ord: snippet.ord,
            });
        };

        if crossing == 0 {
            for snippet in track.snippets.values() {
                push(lane, snippet);
            }
        } else {
            for (index, other) in tracks.values().enumerate() {
                for snippet in other.snippets.values() {
                    push(index, snippet);
                }
            }
        }

        if let Some(drag) = drag.filter(|d| d.restack != 0) {
            let mut run = here.iter().map(|p| p.snippet.id).collect::<Vec<_>>();
            run.sort_by_key(|id| {
                here.iter()
                    .find(|p| p.snippet.id == *id)
                    .map(|p| (p.ord, p.at, p.snippet.id))
                    .unwrap_or_default()
            });

            if let Some(from) = run.iter().position(|id| *id == drag.snippet) {
                let moved = run.remove(from);
                run.insert(reordered(from, run.len() + 1, drag.restack), moved);

                for (ord, id) in run.into_iter().enumerate() {
                    if let Some(p) = here.iter_mut().find(|p| p.snippet.id == id) {
                        p.ord = ord as u32;
                    }
                }
            }
        }

        stack(here)
    }

    pub(crate) fn pushed(&self, drag: Drag, y: f64) -> i32 {
        if drag.to_lane != drag.from_lane || self.selected.len() > 1 {
            return 0;
        }

        let tracks = self.global.tracks().borrow();

        let Some(track) = tracks.values().nth(drag.to_lane) else {
            return 0;
        };

        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        for other in tracks.values().take(drag.to_lane) {
            top += f64::from(self.lane_height(other.id));
        }

        let height = f64::from(self.lane_height(track.id));

        let mut run = track.snippets.values().map(placed_at).collect::<Vec<_>>();
        run.sort_by_key(|p| (p.ord, p.at, p.snippet.id));

        let Some(from) = run.iter().position(|p| p.snippet.id == drag.snippet) else {
            return 0;
        };

        let span = Placed {
            at: run[from].at.saturating_add_signed(self.snapped(drag)),
            ..run[from]
        }
        .span();

        let column = run
            .iter()
            .enumerate()
            .filter(|(index, p)| *index != from && p.overlaps(span))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();

        let (_, stacked) = self.arranged(&tracks, track, drag.to_lane);
        let row = ((y - top) / height * stacked as f64).floor().max(0.0) as usize;

        pushed_to(&column, from, row.min(column.len()))
    }

    pub(crate) fn swept(&self, band: Band) -> HashSet<SnippetId> {
        let (from_at, to_at, from_y, to_y) = band.bounds();

        let tracks = self.global.tracks().borrow();
        let mut swept = HashSet::new();

        let mut top = self
            .ruler
            .cast::<web_sys::Element>()
            .map(|ruler| ruler.get_bounding_client_rect().height())
            .unwrap_or_default();

        for track in tracks.values() {
            let height = f64::from(self.lane_height(track.id));
            let lane_top = top;
            let lane_bottom = top + height;
            top = lane_bottom;

            if lane_bottom <= from_y || lane_top >= to_y {
                continue;
            }

            let (placed, stacked) = stack(track.snippets.values().map(placed_at).collect());
            let row_height = height / stacked as f64;

            for (take, row) in placed {
                let row_top = lane_top + row as f64 * row_height;
                let row_bottom = row_top + row_height;

                if row_bottom <= from_y || row_top >= to_y {
                    continue;
                }

                if take.overlaps((from_at, to_at)) {
                    swept.insert(take.snippet.id);
                }
            }
        }

        swept
    }

    /// One lane's presses, made the first time the lane is drawn and kept until
    /// the lane goes.
    fn lane_presses(&self, ctx: &Context<Self>, track_id: TrackId) -> Rc<LanePresses> {
        self.lane_presses
            .borrow_mut()
            .entry(track_id)
            .or_insert_with(|| {
                Rc::new(LanePresses::new(
                    ctx.link(),
                    track_id,
                    &self.ruler,
                    &self.resizing_head,
                ))
            })
            .clone()
    }

    /// One lane: what the track is, and the takes on it.
    pub(crate) fn lane(
        &self,
        ctx: &Context<Self>,
        tracks: &ById<TrackId, Track>,
        lane: usize,
        track: &Track,
    ) -> Html {
        let track_id = track.id;
        let presses = self.lane_presses(ctx, track_id);

        let room = Room::of(self.lane_height(track_id));

        let style = format!(
            "--lane-height: {}px; {}",
            self.lane_height(track_id),
            track.style.port_style()
        );

        let (source_anchor, head_anchor) = self.lane_anchors(track_id);

        let lane_class = classes!(
            "tracks-lane",
            (self.track == Some(track_id)).then_some("aimed"),
            self.silenced(tracks, track).then_some("muted"),
        );

        let carry = self.lane_drag;

        let head_class = classes!(
            "tracks-head",
            "gap-sm",
            (!room.stacked).then_some("inline"),
            carry
                .is_some_and(|drag| drag.source == track_id)
                .then_some("dragging"),
            carry
                .is_some_and(|drag| drag.landing == Some(track_id))
                .then_some("drop-target"),
        );

        let (placed, stacked) = self.arranged(tracks, track, lane);

        let takes = placed
            .into_iter()
            .map(|(take, row)| self.take(ctx, track, take, row, stacked))
            .collect::<Html>();
        let library_ghost = self
            .library_drag
            .filter(|drag| drag.track == track_id)
            .map(|drag| self.library_ghost(drag.at, drag.len));

        html! {
            <section
                class={lane_class}
                {style}
                data-test="lane"
                key={track_id}
                ondragover={presses.library_over.clone()}
                ondragleave={presses.library_off.clone()}
                ondrop={presses.library_drop.clone()}
            >
                <column
                    ref={head_anchor}
                    class={head_class}
                    data-test="lane-head"
                    role="button"
                    tabindex="0"
                    draggable="true"
                    ondragstart={presses.carry_start.clone()}
                    ondragend={presses.carry_end.clone()}
                    ondragover={presses.carry_over.clone()}
                    ondragleave={presses.carry_off.clone()}
                    ondrop={presses.carry_drop.clone()}
                    onclick={presses.aim.clone()}
                    ondblclick={presses.edit.clone()}
                    oncontextmenu={presses.menu.clone()}
                    onpointerdown={presses.swallow.clone()}
                    onpointerup={presses.release_head.clone()}
                    onkeydown={presses.keys.clone()}
                >
                    <column class="tracks-title">
                        <span class="tracks-name" data-test="lane-name">
                            {self.lane_name(track)}
                        </span>
                        if room.source {
                            <button
                                ref={source_anchor}
                                type="button"
                                class="tracks-source"
                                data-test="lane-source"
                                title={self.l10n.text("tracks-source-prompt")}
                                aria-label={format!("{}: {}, {}", self.l10n.text("tracks-source-prompt"), self.source_name(track), self.l10n.text(track.insertion.label()))}
                                onclick={presses.pick_source.clone()}
                            >
                                <span class="tracks-strip">{self.source_name(track)}</span>
                                <span class="tracks-point">{self.l10n.text(track.insertion.label())}</span>
                            </button>
                        }
                    </column>
                    if room.playback {
                        <row class="tracks-playback" title={self.l10n.text("track-playback-destination")}>
                            <icon name="play" aria-hidden="true" />
                            <TrackPlayback {track_id} />
                        </row>
                    }
                    {self.track_controls(ctx, track, room.stacked)}
                    {self.lane_menu(ctx, track, room)}
                    <span
                        class="tracks-head-grip"
                        data-test="head-grip"
                        onpointerdown={presses.grab_head.clone()}
                        onpointermove={presses.drag_head.clone()}
                        onpointerup={presses.drop_head.clone()}
                        onpointercancel={presses.cancel_head.clone()}
                    />
                </column>
                <section class="tracks-timeline" onwheel={presses.wheel.clone()}>
                    {self.grid_marks()}
                    {library_ghost}
                    {takes}
                    {self.playhead_mark()}
                    {self.ghost_mark()}
                    <span
                        class="tracks-grip"
                        data-test="lane-grip"
                        onpointerdown={presses.grab_lane.clone()}
                        onpointermove={presses.drag_lane.clone()}
                        onpointerup={presses.drop_lane.clone()}
                        onpointercancel={presses.cancel_lane.clone()}
                    />
                </section>
            </section>
        }
    }

    /// **A track's own controls, drawn the once.** The lane head carries them,
    /// and so does the editor pane's head where the pane is showing the whole
    /// track rather than one of its takes. A second copy would eventually
    /// disagree with this one about what a control is addressed as, and an
    /// address is what a MIDI mapping and a surface both aim at - so a mute
    /// that had drifted would be a mute a controller could no longer find.
    ///
    /// `gain` is whether there is room for the level beside the presses. A head
    /// too short for it keeps the presses, because those are what say whether
    /// the track is heard at all.
    pub(crate) fn track_controls(&self, ctx: &Context<Self>, track: &Track, gain: bool) -> Html {
        let track_id = track.id;
        let presses = self.lane_presses(ctx, track_id);

        let at = |control| ControlAddress::Track {
            track: track_id,
            control,
        };

        let mute = Block::new("mute", "mute", self.l10n.text("tracks-mute"))
            .body(html! { { self.l10n.text("strip-mute-label") } })
            .pressed(track.muted)
            .address(at(api::TrackControl::Mute), &self.global)
            .onclick(presses.mute.clone());

        let solo = Block::new("solo", "solo", self.l10n.text("tracks-solo"))
            .body(html! { { self.l10n.text("strip-solo-label") } })
            .pressed(track.soloed)
            .address(at(api::TrackControl::Solo), &self.global)
            .onclick(presses.solo.clone());

        let deaf = player_feed_past_tap(&self.global, track);

        let arm = Block::new(
            "record",
            "arm",
            self.l10n.text(if deaf {
                "tracks-arm-deaf"
            } else {
                "tracks-arm"
            }),
        )
        .icon("record-circle")
        .pressed(track.armed)
        .unavailable(deaf)
        .address(at(api::TrackControl::Arm), &self.global)
        .onclick(presses.arm.clone());

        let presses_row = block_row([mute, solo, arm]);

        if !gain {
            return html! {
                <column class="tracks-buttons">{presses_row}</column>
            };
        }

        html! {
            <row class="tracks-controls center wrap gap-sm">
                {presses_row}
                <Rotary
                    name={self.l10n.text("tracks-gain")}
                    label={self.l10n.text("tracks-gain-label")}
                    readout={Readout::Gain}
                    value={gain::from_gain(track.gain, gain::FADER_STEPS) as i32}
                    min={0}
                    max={gain::FADER_MAX as i32}
                    detent={gain::UNARY as i32}
                    step={10}
                    address={at(api::TrackControl::Gain)}
                    onchange={presses.gain.clone()} />
            </row>
        }
    }

    pub(super) fn lane_remove_prompt(&self, ctx: &Context<Self>) -> Html {
        let Some(id) = self.removing_lane else {
            return Html::default();
        };
        let tracks = self.global.tracks().borrow();
        let Some(track) = tracks.get(&id) else {
            return Html::default();
        };
        let (_, anchor) = self.lane_anchors(id);
        html! {
            <Confirm
                prompt={self.l10n.text("config-remove-prompt")}
                cost={self.l10n.msg("config-remove-cascade-track", &args([("count", track.snippets.len().to_string())]))}
                action={self.l10n.text("config-remove")}
                {anchor}
                restore_focus=true
                onconfirm={ctx.link().callback(|()| Msg::RemoveLane)}
                oncancel={ctx.link().callback(|()| Msg::ArmRemoveLane(None))}
                test="lane-remove-confirm"
            />
        }
    }

    /// What a lane's own menu offers.
    fn lane_menu(&self, ctx: &Context<Self>, track: &Track, room: Room) -> Html {
        let Some(aimed) = self.menu_lane.filter(|m| m.at == track.id) else {
            return Html::default();
        };

        let link = ctx.link();
        let track_id = track.id;
        let recording = track.snippets.values().any(|snippet| snippet.recording);
        let icon = |name: &'static str| html! { <icon name={name} class="lane-glyph" /> };

        let at = |control| ControlAddress::Track {
            track: track_id,
            control,
        };

        let mute = Some(
            Block::new("mute", "lane-menu-mute", self.l10n.text("tracks-mute"))
                .body(html! { { self.l10n.text("strip-mute-label") } })
                .pressed(track.muted)
                .address(at(api::TrackControl::Mute), &self.global)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleMute(track_id))),
        );

        let solo = Some(
            Block::new("solo", "lane-menu-solo", self.l10n.text("tracks-solo"))
                .body(html! { { self.l10n.text("strip-solo-label") } })
                .pressed(track.soloed)
                .address(at(api::TrackControl::Solo), &self.global)
                .onclick(link.callback(move |_: MouseEvent| Msg::ToggleSolo(track_id))),
        );

        let deaf = player_feed_past_tap(&self.global, track);

        let arm = Block::new(
            "record",
            "lane-menu-arm",
            self.l10n.text(if deaf {
                "tracks-arm-deaf"
            } else {
                "tracks-arm"
            }),
        )
        .icon("record-circle")
        .pressed(track.armed)
        .unavailable(deaf)
        .address(at(api::TrackControl::Arm), &self.global)
        .onclick(link.callback(move |_: MouseEvent| Msg::ToggleArm(track_id)));

        let ongain = link.callback(move |knob: i32| {
            let gain = gain::to_gain(knob.max(0) as u32, gain::FADER_STEPS);
            Msg::SetGain(track_id, gain)
        });

        html! {
            <ContextMenu
                icon="adjustments-horizontal"
                prompt={self.lane_name(track)}
                at={aimed.point()}
                on_close={link.callback(|()| Msg::LaneMenu(None))}
            >
                {menu_row(mute.into_iter().chain(solo).chain([arm]))}

                if !room.stacked {
                    <div class="lane-field">
                        <span class="lane-item-label">{self.l10n.text("tracks-gain")}</span>
                        <Rotary
                            name={self.l10n.text("tracks-gain")}
                            label={self.l10n.text("tracks-gain-label")}
                            readout={Readout::Gain}
                            value={gain::from_gain(track.gain, gain::FADER_STEPS) as i32}
                            min={0}
                            max={gain::FADER_MAX as i32}
                            detent={gain::UNARY as i32}
                            step={10}
                            address={at(api::TrackControl::Gain)}
                            onchange={ongain} />
                    </div>
                }

                <menu-label>{self.l10n.text("tracks-menu-tap")}</menu-label>
                {block_row([
                    Block::new("source", "lane-menu-source", self.l10n.text("tracks-source-prompt"))
                        .extra("lane-item")
                        .fill()
                        .body(html! {
                            <>
                                {self.strip_swatch(track.target)}
                                <span class="lane-item-label">{self.source_name(track)}</span>
                            </>
                        })
                        .onclick(link.callback(move |_: MouseEvent| {
                            Msg::Pick(Some(Picking::Strip(track_id)))
                        })),
                ])}

                {for [Boundary::Tap, Boundary::Feed].into_iter().filter_map(|boundary| {
                    let (from, to) = boundary_widths(&self.global, track, boundary)?;
                    Some(html! { <MismatchPolicy {boundary} {from} {to} fold={track.fold} onchange={link.callback(move |fold| Msg::SetFold(track_id, fold))} /> })
                })}

                <menu-label>{self.l10n.text("tracks-notes")}</menu-label>

                    {block_row([menu_block(
                        "source",
                        "lane-menu-edit-notes",
                        self.l10n.text("tracks-editor-open").to_string(),
                        self.l10n.text("tracks-editor-open-label").to_string(),
                        icon("pencil-square"),
                        None,
                        link.callback(move |_: MouseEvent| Msg::EditNotes(track_id)),
                    )])}

                if self.lane_is_midi(track) {
                    if self.pitch.contains_key(&track_id) {
                        {block_row([menu_block(
                            "source",
                            "lane-menu-fit-notes",
                            self.l10n.text("tracks-notes-fit").to_string(),
                            self.l10n.text("tracks-notes-fit-name").to_string(),
                            icon("arrows-pointing-out"),
                            None,
                            link.callback(move |_: MouseEvent| Msg::FitPitch(track_id)),
                        )])}
                    }
                }

                <menu-label>{self.l10n.text("tracks-menu-lane")}</menu-label>

                {block_row([menu_block(
                    "source",
                    "lane-menu-settings",
                    self.l10n.text("tracks-settings-open").to_string(),
                    self.l10n.text("tracks-settings-open-label").to_string(),
                    icon("cog-6-tooth"),
                    None,
                    link.callback(move |_: MouseEvent| Msg::Configure(track_id)),
                )])}
                {MenuRow::new(
                    "lane-menu-remove",
                    "trash",
                    self.l10n.text(if recording { "tracks-remove-track-recording" } else { "config-remove" }),
                    self.l10n.text("config-remove"),
                    link.callback(move |_: MouseEvent| Msg::ArmRemoveLane(Some(track_id))),
                ).danger().disabled(recording).render()}
                if recording {
                    <menu-note data-test="lane-remove-recording">{self.l10n.text("tracks-remove-track-recording")}</menu-note>
                }
            </ContextMenu>
        }
    }

    /// What a lane is called: its own name, or the strip it taps.
    pub(crate) fn lane_name(&self, track: &Track) -> String {
        track_name(&self.global, &self.l10n, track)
    }

    /// How far one lane is from another down the column, as a delta
    /// `reorder_track` takes.
    pub(crate) fn lane_distance(&self, source: TrackId, landing: TrackId) -> Option<i32> {
        let tracks = self.global.tracks().borrow();

        let at = |id: TrackId| tracks.values().position(|t| t.id == id);

        let from = at(source)?;
        let to = at(landing)?;

        (from != to).then(|| to as i32 - from as i32)
    }
}
