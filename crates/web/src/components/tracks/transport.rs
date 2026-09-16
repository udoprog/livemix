use super::*;

use crate::components::{Choice, ChoiceBar};

impl Tracks {
    /// Where the playhead is, drawn.
    pub(crate) fn playhead_mark(&self) -> Html {
        let at = (self.playhead() - self.start) / self.span * 100.0;

        if !(0.0..=100.0).contains(&at) {
            return Html::default();
        }

        html! {
            <span class="tracks-playhead" style={format!("left: {at:.4}%")} />
        }
    }

    /// Where a drag would put the playhead.
    pub(crate) fn ghost_mark(&self) -> Html {
        let Some(position) = self.hovering else {
            return Html::default();
        };

        let seconds = position as f64 / self.rate();
        let at = (seconds - self.start) / self.span * 100.0;

        if !(0.0..=100.0).contains(&at) {
            return Html::default();
        }

        html! {
            <span class="tracks-ghost" style={format!("left: {at:.4}%")}>
                <span class="tracks-ghost-at">{self.reading(seconds)}</span>
            </span>
        }
    }

    /// How far apart the ruler's readings are when they follow the grid.
    fn ruler_grid(&self, count: usize) -> Option<f64> {
        let config = self.global.tracks_config();

        if !config.has_grid() {
            return None;
        }

        let grid = config.grid();

        if !grid.is_finite() || grid <= 0.0 || self.span <= 0.0 {
            return None;
        }

        let per = (self.span / grid / count as f64).ceil().max(1.0);
        let step = grid * per;

        (step <= self.span).then_some(step)
    }

    /// Where the playhead is, in seconds.
    pub(crate) fn playhead(&self) -> f64 {
        self.global.transport().borrow().transport.position as f64 / self.rate()
    }

    /// How far a drag has actually moved, once it has been allowed to land on
    /// something.
    pub(crate) fn snapped(&self, drag: Drag) -> i64 {
        self.held(self.aimed(drag))
    }

    /// **The nearest thing `frame` would land on**, if snapping is on and
    /// anything is near enough.
    ///
    /// A note lands on the grid and on nothing else. The playhead and the edges
    /// of other takes are what a take is placed against, and a note is placed
    /// inside a take that has already been placed against them; the ruler's own
    /// lines are the only thing a note is read off.
    pub(crate) fn snap_point(&self, frame: u64, landing: Landing) -> Option<u64> {
        let config = self.global.tracks_config();

        if !config.snap || self.shifted {
            return None;
        }

        let near = (self.span * SNAP_NEAR * self.rate()) as u64;
        let mut best: Option<u64> = None;

        let mut offer = |candidate: u64| {
            if candidate.abs_diff(frame) > near {
                return;
            }

            if best.is_none_or(|best| candidate.abs_diff(frame) < best.abs_diff(frame)) {
                best = Some(candidate);
            }
        };

        // The edges of other takes, offered to the two landings that are
        // placed against them.
        let offer_edges = |offer: &mut dyn FnMut(u64)| {
            let tracks = self.global.tracks().borrow();

            for snippet in tracks.values().flat_map(|t| t.snippets.values()) {
                if self.selected.contains(&snippet.id) {
                    continue;
                }

                offer(snippet.at);
                offer(snippet.at.saturating_add(snippet.len()));
            }
        };

        match landing {
            // A note lands on the grid and on nothing else: it is placed
            // inside a take that has already been placed against the edges.
            Landing::Note => {}
            Landing::Playhead => offer_edges(&mut offer),
            Landing::Take => {
                offer(self.global.transport().borrow().transport.position);
                offer_edges(&mut offer);
            }
        }

        best.or_else(|| {
            let grid = config.has_grid().then(|| config.grid() * self.rate())?;

            (grid >= 1.0).then(|| ((frame as f64 / grid).round() * grid).max(0.0) as u64)
        })
    }

    /// Note where a drag on the playhead has reached.
    pub(crate) fn hover_playhead(&mut self, at: f64) -> bool {
        let frame = self.frames_of(at);
        let position = Some(self.snap_point(frame, Landing::Playhead).unwrap_or(frame));

        if self.hovering == position {
            return false;
        }

        self.hovering = position;
        true
    }

    /// Move the view so that `focus` seconds sits `at` across it.
    pub(crate) fn focus_view(&mut self, focus: f64, at: f64) {
        self.start = (focus - at.clamp(0.0, 1.0) * self.span).max(0.0);
    }

    /// Explicit manual horizontal panning is inspection, not following, so it
    /// turns follow off rather than fighting the next pan with a page of its
    /// own. A no-op, including no extra write, once follow is already off.
    pub(crate) fn stop_following(&mut self) {
        if !self.follow {
            return;
        }

        self.follow = false;
        view::store_follow(false);
    }

    /// Page the view to keep the playhead inside its padded edges: still
    /// until the playhead reaches a padded edge, then moved as far as that
    /// direction allows, landing the playhead just inside the padding on the
    /// side it crossed from -- never merely nudged along an edge, and never
    /// continuously recentred. A jump larger than one viewport, a loop wrap,
    /// or a seek across the left edge are all just the playhead landing
    /// outside the padded band by the time this runs, so the same rule
    /// places it the same way regardless of how far or which way it moved to
    /// get there. Returns whether the view moved.
    pub(crate) fn follow_playhead(&mut self) -> bool {
        let padding = follow_padding_fraction(self.ruler_width) * self.span;

        let Some(start) = follow_target(self.start, self.span, padding, self.playhead()) else {
            return false;
        };

        self.start = start;
        self.store_view();
        true
    }

    /// The transport bar: what the playhead is doing, and the zoom.
    pub(crate) fn transport(&self, ctx: &Context<Self>) -> Html {
        let link = ctx.link();

        let edits = (!self.selected.is_empty()).then(|| {
            let cut = Block::new("cut", "cut", self.l10n.text("tracks-cut"))
                .icon("scissors")
                .onclick(link.callback(|_: MouseEvent| Msg::Cut));

            let remove = Block::new(
                "remove-snippet",
                "remove-snippet",
                self.l10n.text("tracks-remove"),
            )
            .icon("trash")
            .active(self.removing_takes)
            .danger(true)
            .anchor(self.remove_takes_anchor.clone())
            .onclick(link.callback(|_: MouseEvent| Msg::ArmRemoveTakes(true)));

            html! { {block_row([cut, remove])} }
        });

        let takes = (!self.selected.is_empty()).then(|| {
            Block::new(
                "export",
                "export-takes",
                self.l10n.text("tracks-export-takes"),
            )
            .icon("arrow-down-on-square")
            .onclick(link.callback(|_: MouseEvent| Msg::Export(true)))
        });

        let export = block_row(
            [
                Block::new("export", "export", self.l10n.text("tracks-export"))
                    .icon("arrow-down-tray")
                    .onclick(link.callback(|_: MouseEvent| Msg::Export(false))),
            ]
            .into_iter()
            .chain(takes),
        );

        let config = self.global.tracks_config();

        let tools = {
            let options = vec![
                Choice::new(Tool::Hand, self.l10n.text("tracks-tool-drag"))
                    .key("hand")
                    .hint(self.l10n.text("tracks-tool-drag-hint"))
                    .glyph(html! {
                        <icon name="hand-raised" class="block-glyph" aria-hidden="true" />
                    }),
                Choice::new(Tool::Cut, self.l10n.text("tracks-tool-cut"))
                    .key("cut")
                    .hint(self.l10n.text("tracks-tool-cut-hint"))
                    .glyph(html! {
                        <icon name="scissors" class="block-glyph" aria-hidden="true" />
                    }),
                Choice::new(Tool::Paint, self.l10n.text("tracks-tool-paint"))
                    .key("paint")
                    .hint(self.l10n.text("tracks-tool-paint-hint"))
                    .glyph(html! {
                        <icon name="paint-brush" class="block-glyph" aria-hidden="true" />
                    }),
            ];

            html! {
                <ChoiceBar<Tool>
                    current={self.tool}
                    {options}
                    named={false}
                    prompt={self.l10n.text("tracks-tool")}
                    test="tracks-tools"
                    onchange={link.callback(Msg::SetTool)}
                />
            }
        };

        let snap = Block::new("snap", "snap", self.l10n.text("tracks-snap"))
            .icon("cursor-arrow-rays")
            .pressed(config.snap)
            .onclick(link.callback(|_: MouseEvent| Msg::ToggleSnap));

        let grid = Block::new("snap", "grid", self.l10n.text("tracks-grid"))
            .icon("view-columns")
            .pressed(config.has_grid())
            .anchor(self.snap_anchor.clone())
            .onclick(link.callback(|_: MouseEvent| Msg::SnapMenu(true)));

        let history = block_row([
            Block::new("source", "undo", self.l10n.text("tracks-undo"))
                .icon("arrow-uturn-left")
                .onclick(link.callback(|_: MouseEvent| Msg::Undo(false))),
            Block::new("source", "redo", self.l10n.text("tracks-redo"))
                .icon("arrow-uturn-right")
                .onclick(link.callback(|_: MouseEvent| Msg::Undo(true))),
        ]);

        let follow = Block::new("follow", "follow", self.l10n.text("tracks-follow"))
            .icon("viewfinder-circle")
            .pressed(self.follow)
            .onclick(link.callback(|_: MouseEvent| Msg::ToggleFollow));

        let zoom = html! {
            <readout
                class="tracks-span clickable"
                data-test="tracks-span"
                title={self.l10n.text("tracks-zoom-hint")}
                oncontextmenu={link.callback(|e: MouseEvent| {
                    e.prevent_default();
                    Msg::ZoomMenu(Some((f64::from(e.client_x()), f64::from(e.client_y()))))
                })}
            >
                {span_label(self.span)}
            </readout>
        };

        html! {
            <row class="tracks-bar center" data-test="tracks-transport">
                <TransportBar ready={ctx.props().ready} />
                {history}
                {edits}
                {export}
                {tools}
                {block_row([snap, grid])}
                if self.shortened {
                    <Note
                        text={self.l10n.text("tracks-note-shortened")}
                        test="tracks-note-shortened"
                        class="tracks-said"
                    />
                }
                {self.snap_menu(ctx)}
                {block_row([follow])}
                <section class="tracks-zoom">{zoom}</section>
                {self.zoom_menu(ctx)}
                {self.seam_menu(ctx)}
                {self.fade_menu(ctx)}
                {self.picker(ctx)}
            </row>
        }
    }

    /// What a zoom holds still, as stored.
    pub(crate) fn zoom_focus(&self) -> api::ZoomFocus {
        self.global.tracks_config().zoom_focus
    }

    /// The grid, drawn down every lane.
    pub(crate) fn grid_marks(&self) -> Html {
        let config = self.global.tracks_config();

        if !config.has_grid() {
            return Html::default();
        }

        let grid = config.grid();
        let count = self.span / grid;

        if !(1.0..=MAX_GRID_LINES).contains(&count) {
            return Html::default();
        }

        let first = (self.start / grid).ceil();
        let lines = (count.ceil() as usize) + 1;

        let bar = config.bar();

        (0..lines)
            .map(|n| {
                let line = first + n as f64;
                let at = line * grid;
                let x = (at - self.start) / self.span * 100.0;

                let downbeat = bar.is_some_and(|bar| (line as i64).rem_euclid(bar as i64) == 0);

                html! {
                    <span
                        class={classes!("tracks-grid", downbeat.then_some("bar"))}
                        style={format!("left: {x:.4}%")}
                    />
                }
            })
            .collect()
    }

    /// The sweep, drawn.
    pub(crate) fn band_mark(&self) -> Html {
        let Some(band) = self.band else {
            return Html::default();
        };

        let (from_at, to_at, from_y, to_y) = band.bounds();

        let Some(lanes) = self.lanes.cast::<web_sys::Element>() else {
            return Html::default();
        };

        let Some(ruler) = self.ruler.cast::<web_sys::Element>() else {
            return Html::default();
        };

        let lanes = lanes.get_bounding_client_rect();
        let ruler = ruler.get_bounding_client_rect();

        let offset = ruler.left() - lanes.left();
        let width = ruler.width();

        let left = offset + self.percent_of(from_at) / 100.0 * width;
        let right = offset + self.percent_of(to_at) / 100.0 * width;

        html! {
            <span
                class="tracks-band"
                style={format!(
                    "left: {left:.1}px; width: {:.1}px; top: {from_y:.1}px; height: {:.1}px",
                    (right - left).max(0.0),
                    (to_y - from_y).max(0.0),
                )}
            />
        }
    }

    /// **The take being painted, drawn where it would land.** It stands on the
    /// lane the press began on and only across it, because that is where the
    /// take is going: the sweep's band crosses lanes and this one cannot.
    pub(crate) fn paint_mark(&self) -> Html {
        let Some(Gesture::Paint { lane, from, to }) = self.pressed else {
            return Html::default();
        };

        let (Some(lanes), Some(ruler)) = (
            self.lanes.cast::<web_sys::Element>(),
            self.ruler.cast::<web_sys::Element>(),
        ) else {
            return Html::default();
        };

        let tracks = self.global.tracks().borrow();

        let Some(track) = tracks.values().nth(lane) else {
            return Html::default();
        };

        let mut top = ruler.get_bounding_client_rect().height();

        for other in tracks.values().take(lane) {
            top += f64::from(self.lane_height(other.id));
        }

        let height = f64::from(self.lane_height(track.id));

        let lanes = lanes.get_bounding_client_rect();
        let ruler = ruler.get_bounding_client_rect();

        let offset = ruler.left() - lanes.left();
        let width = ruler.width();

        let left = offset + self.percent_of(from.min(to)) / 100.0 * width;
        let right = offset + self.percent_of(from.max(to)) / 100.0 * width;

        html! {
            <span
                class="tracks-paint"
                data-test="paint-mark"
                style={format!(
                    "left: {left:.1}px; width: {:.1}px; top: {top:.1}px; height: {height:.1}px",
                    (right - left).max(1.0),
                )}
            />
        }
    }

    /// Zooming with the wheel, and panning it sideways. **Built once**: a lane
    /// asks for this on every frame it is drawn, so what it carries is a
    /// fraction of the view rather than the seconds that fraction is worth,
    /// which are the view's to work out when the press arrives.
    pub(crate) fn wheel(link: &html::Scope<Self>, ruler: &NodeRef) -> Callback<WheelEvent> {
        let ruler = ruler.clone();

        link.batch_callback(move |e: WheelEvent| {
            let sideways = if e.ctrl_key() {
                e.delta_y()
            } else {
                e.delta_x()
            };

            if sideways != 0.0 {
                e.prevent_default();

                let width = ruler
                    .cast::<web_sys::Element>()
                    .map(|ruler| ruler.get_bounding_client_rect().width())
                    .unwrap_or_default();

                if width <= 0.0 {
                    return None;
                }

                return Some(Msg::PanAcross(sideways / width));
            }

            let delta = e.delta_y();

            if delta == 0.0 {
                return None;
            }

            e.prevent_default();

            let pointer = fraction_of(&ruler, &e).unwrap_or(0.5);

            Some(Msg::Zoom(if delta > 0.0 { 1 } else { -1 }, pointer))
        })
    }

    /// **The ruler: where the playhead is, and where a press puts it.**
    ///
    /// It is drawn twice - once over the list, once over the note editor's roll
    /// - and the two are the same ruler rather than a ruler and a copy of one,
    /// so everything that could differ between them is passed in: the element
    /// each measures a press against, the name a test finds it by, and the
    /// wheel the surface beneath it answers. Everything else - the readings,
    /// their spacing, the playhead and the ghost - is worked out here once and
    /// so cannot drift apart.
    pub(crate) fn ruler(
        &self,
        ctx: &Context<Self>,
        ruler: &NodeRef,
        test: &'static str,
        onwheel: Callback<WheelEvent>,
    ) -> Html {
        let link = ctx.link();

        let ruler = ruler.clone();

        let onpointerdown = {
            let ruler = ruler.clone();
            let tool = self.tool;

            link.batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                if matches!(tool, Tool::Cut) {
                    return Some(Msg::CutAt(fraction_of(&ruler, &e)?));
                }

                if let Some(ruler) = ruler.cast::<web_sys::Element>() {
                    let _ = ruler.set_pointer_capture(e.pointer_id());
                }

                let shifted = e.shift_key();
                fraction_of(&ruler, &e).map(move |at| Msg::GrabPlayhead(at, shifted))
            })
        };

        let onpointermove = {
            let ruler = ruler.clone();

            link.batch_callback(move |e: PointerEvent| {
                e.stop_propagation();

                let held = e.buttons() != 0;
                let shifted = e.shift_key();
                fraction_of(&ruler, &e).map(move |at| Msg::DragPlayhead(at, held, shifted))
            })
        };

        let onpointerup = link.callback(|e: PointerEvent| {
            e.stop_propagation();
            Msg::DropPlayhead
        });

        let count = ruler_ticks(self.ruler_width);

        let ticks = match self.ruler_grid(count) {
            Some(step) => {
                let first = (self.start / step).ceil();
                let lines = (self.span / step).ceil() as usize + 1;

                (0..lines)
                    .map(|n| {
                        let seconds = (first + n as f64) * step;
                        let at = (seconds - self.start) / self.span * 100.0;

                        let downbeat = self
                            .global
                            .tracks_config()
                            .bar()
                            .is_some_and(|bar| ((first as i64 + n as i64) % bar as i64) == 0);

                        html! {
                            <span
                                class={classes!("tracks-tick", downbeat.then_some("bar"))}
                                style={format!("left: {at:.4}%")}
                            >
                                {self.reading(seconds)}
                            </span>
                        }
                    })
                    .collect::<Html>()
            }
            None => (0..=count)
                .map(|n| {
                    let at = n as f64 / count as f64;
                    let seconds = self.start + at * self.span;

                    html! {
                        <span class="tracks-tick" style={format!("left: {:.4}%", at * 100.0)}>
                            {timecode(seconds)}
                        </span>
                    }
                })
                .collect::<Html>(),
        };

        html! {
            <section
                ref={ruler}
                class="tracks-ruler"
                data-test={test}
                {onpointerdown}
                {onpointermove}
                {onpointerup}
                onpointercancel={link.callback(|_: PointerEvent| Msg::DropPlayhead)}
                onpointerleave={link.callback(|_: PointerEvent| Msg::LeftTimeline)}
                {onwheel}
            >
                {ticks}
                {self.playhead_mark()}
                {self.ghost_mark()}
            </section>
        }
    }

    /// How far apart the grid lines are, and whether there are any.
    fn zoom_menu(&self, ctx: &Context<Self>) -> Html {
        let Some(at) = self.zoom_menu else {
            return Html::default();
        };

        let link = ctx.link();
        let focus = self.zoom_focus();

        let showing = span_label(self.span);

        let stops = ZOOM_STOPS.into_iter().map(|span| {
            let label = span_label(span);
            let on = label == showing;
            let key = label.clone();

            html! {
                <MenuItem
                    {key}
                    active={on}
                    test="zoom-stop"
                    onclick={link.callback(move |_: MouseEvent| Msg::SetSpan(span))}
                >
                    {label}
                </MenuItem>
            }
        });

        let focuses = api::ZoomFocus::ALL.into_iter().map(|choice| {
            let on = choice == focus;

            let key = match choice {
                api::ZoomFocus::Playhead => "tracks-zoom-focus-playhead",
                api::ZoomFocus::Pointer => "tracks-zoom-focus-pointer",
            };

            html! {
                <MenuItem
                    key={key}
                    active={on}
                    test="zoom-focus"
                    choice={key}
                    onclick={link.callback(move |_: MouseEvent| Msg::SetZoomFocus(choice))}
                >
                    {self.l10n.text(key)}
                </MenuItem>
            }
        });

        html! {
            <ContextMenu
                icon="magnifying-glass"
                prompt={self.l10n.text("tracks-zoom")}
                {at}
                on_close={link.callback(|()| Msg::ZoomMenu(None))}
            >
                <menu-label>{self.l10n.text("tracks-zoom-span")}</menu-label>
                <menu-group>
                    {for stops}

                    <MenuItem
                        test="zoom-fit"
                        onclick={link.callback(|_: MouseEvent| Msg::ZoomToFit)}
                    >
                        {self.l10n.text("tracks-zoom-fit")}
                    </MenuItem>
                </menu-group>

                <menu-label>{self.l10n.text("tracks-zoom-focus")}</menu-label>
                <menu-group>{for focuses}</menu-group>
            </ContextMenu>
        }
    }

    /// What a take is placed against, put up by the grid button in the head.
    fn snap_menu(&self, ctx: &Context<Self>) -> Html {
        if !self.snap_open {
            return Html::default();
        }

        html! {
            <GridMenu
                anchor={self.snap_anchor.clone()}
                onclose={ctx.link().callback(|()| Msg::SnapMenu(false))} />
        }
    }

    /// What one strip is called.
    /// Show this much of the timeline, keeping whatever `ZoomFocus` says still.
    pub(crate) fn set_span(&mut self, span: f64) {
        let next = span.clamp(MIN_SPAN, MAX_SPAN);

        if next == self.span {
            return;
        }

        let playhead = self.playhead();
        let held = ((playhead - self.start) / self.span).clamp(0.0, 1.0);

        self.span = next;
        self.focus_view(playhead, held);
        self.store_view();

        if self.follow {
            self.follow_playhead();
        }
    }
}

/// How wide the padding kept around the playhead while following is, as a
/// share of `span`: [`FOLLOW_PADDING`] of the timeline surface width, widened
/// on a narrow pane so the padded band stays at least [`FOLLOW_PADDING_MIN_PX`]
/// wide, and capped at [`FOLLOW_PADDING_MAX`] so widening it never closes the
/// travel room between the two padded edges. `ruler_width` of `0.0` -- before
/// the ruler has ever reported its measured width -- falls back to the plain
/// default.
fn follow_padding_fraction(ruler_width: f64) -> f64 {
    if ruler_width <= 0.0 {
        return FOLLOW_PADDING;
    }

    (FOLLOW_PADDING_MIN_PX / ruler_width).clamp(FOLLOW_PADDING, FOLLOW_PADDING_MAX)
}

/// Where a padded playhead-follow view would page to, if anywhere. `padding`
/// is in the same time units as `start`, `span` and `playhead`, and is
/// expected to already be held below half of `span` so the two padded edges
/// never invert.
///
/// `None` means the playhead is already inside its padded edges and the view
/// stays exactly where it is -- not nudged, not recentred. Otherwise the
/// playhead crossed a padded edge -- forward past the right one, or backward
/// (a seek or a loop wrap) past the left one -- by however much, and the view
/// pages as far as it can in that direction: the playhead lands just inside
/// the padding on the edge it came from, clamped so the view never starts
/// before timeline zero.
fn follow_target(start: f64, span: f64, padding: f64, playhead: f64) -> Option<f64> {
    let next = if playhead > start + span - padding {
        playhead - padding
    } else if playhead < start + padding {
        playhead - (span - padding)
    } else {
        return None;
    };

    let next = next.max(0.0);

    (next != start).then_some(next)
}

#[cfg(test)]
mod follow_tests {
    use super::*;

    /// Well inside the padded band, on either side of the playhead's own
    /// position, the view holds still.
    #[test]
    fn inside_the_padded_area_the_view_does_not_move() {
        assert_eq!(follow_target(0.0, 100.0, 10.0, 50.0), None);
        assert_eq!(follow_target(0.0, 100.0, 10.0, 11.0), None);
        assert_eq!(follow_target(0.0, 100.0, 10.0, 89.0), None);
    }

    /// The instant the playhead reaches the right padded edge, the view pages
    /// forward as far as it can: the playhead lands just inside the left
    /// padding, exposing almost a full viewport of what is coming, not nudged
    /// along the edge it crossed.
    #[test]
    fn crossing_the_right_edge_pages_the_view_maximally_forward() {
        assert_eq!(follow_target(0.0, 100.0, 10.0, 95.0), Some(85.0));
        assert_eq!(follow_target(200.0, 100.0, 10.0, 295.0), Some(285.0));
    }

    /// A backward jump or a loop wrap across the left padded edge pages the
    /// other way: the playhead lands just inside the right padding instead.
    #[test]
    fn crossing_the_left_edge_pages_the_view_maximally_backward() {
        assert_eq!(follow_target(200.0, 100.0, 10.0, 205.0), Some(115.0));
    }

    /// However the playhead reached zero, the view never starts negative.
    #[test]
    fn the_view_clamps_at_timeline_zero() {
        assert_eq!(follow_target(200.0, 100.0, 10.0, 5.0), Some(0.0));
        assert_eq!(follow_target(0.0, 100.0, 10.0, 0.0), None);
    }

    /// A seek (or a loop back to a mid-timeline start point) can land the
    /// playhead well past a single viewport away in either direction; the
    /// same rule still places it the same way, because it only ever looks at
    /// where the playhead ended up relative to the current padded band.
    #[test]
    fn a_jump_larger_than_one_viewport_still_lands_correctly() {
        assert_eq!(follow_target(0.0, 100.0, 10.0, 10_000.0), Some(9_990.0));
        assert_eq!(follow_target(10_000.0, 100.0, 10.0, 40.0), Some(0.0));
    }

    /// The padding share defaults to plain 10%, before it is ever widened for
    /// a narrow pane or before the ruler has reported a width at all.
    #[test]
    fn padding_defaults_to_a_plain_share() {
        assert_eq!(follow_padding_fraction(0.0), FOLLOW_PADDING);
        assert_eq!(follow_padding_fraction(2000.0), FOLLOW_PADDING);
    }

    /// A pane too narrow for a plain 10% to mean anything in pixels widens
    /// the share instead, up to the cap that keeps a travel zone between the
    /// two padded edges.
    #[test]
    fn narrow_panes_widen_the_padding_share_up_to_the_cap() {
        assert_eq!(
            follow_padding_fraction(100.0),
            FOLLOW_PADDING_MIN_PX / 100.0
        );
        assert_eq!(follow_padding_fraction(10.0), FOLLOW_PADDING_MAX);
    }
}
