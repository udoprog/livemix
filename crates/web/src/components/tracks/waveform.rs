use super::*;

/// Continue in the request's units, provided the held window still covers its
/// beginning. A decimated tail alone must first be replaced by the full window.
fn continuation_from(held: &Peaks, ask: &Ask) -> Option<u32> {
    let stride = u64::from(held.bucket.max(1));
    let want = u64::from(ask.bucket.max(1));
    let start = ask.offset.saturating_add(u64::from(ask.from) * want);

    if held.bucket < ask.bucket || held.origin > start / stride * stride {
        return None;
    }

    let end = held.origin.saturating_add(held.len() as u64 * stride);
    Some((end.saturating_sub(ask.offset) / want).min(u64::from(u32::MAX)) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_peaks_continue_in_requested_units() {
        let mut ask = Ask {
            recording_id: api::RecordingId::new(1),
            offset: 0,
            len: 1024,
            bucket: 64,
            from: 3,
            to: 16,
        };
        let mut held = Peaks {
            bucket: 128,
            channels: 2,
            first: 1,
            origin: 128,
            min: vec![-0.5; 6],
            max: vec![0.5; 6],
        };
        assert_eq!(continuation_from(&held, &ask), Some(8));

        ask.bucket = 128;
        ask.from = 1;
        assert_eq!(continuation_from(&held, &ask), Some(4));

        ask.from = 0;
        assert_eq!(continuation_from(&held, &ask), None);
        held.origin = 0;
        held.first = 0;
        assert_eq!(continuation_from(&held, &ask), Some(3));

        ask.bucket = 256;
        assert_eq!(continuation_from(&held, &ask), None);
    }

    /// **A live lane keeps finding something new to ask for past a real
    /// decimation.** `live_peaks_continue_in_requested_units` above proves the
    /// arithmetic with a fixture already sitting past the boundary; this drives
    /// the same `continues`/`continuation_from`/`Peaks::absorb` sequence
    /// `want_peaks` runs, tick by tick, across a take that actually grows past
    /// its first decimation (524_288 * 64 frames -- `LIVE_MAX_BUCKETS *
    /// PEAK_BUCKET` in crates/livemix), so a stall that only shows up once a
    /// take has genuinely crossed it -- `from` catching up to `to` and staying
    /// there, which is what draws flat and never redraws -- has somewhere to
    /// happen.
    #[test]
    fn a_live_lane_keeps_drawing_past_a_real_decimation() {
        const BOUNDARY: u64 = 524_288 * 64;
        const STEP: u64 = 48_000;

        let mut drawn: Option<Ask> = None;
        let mut held = Peaks::default();
        let mut frames: u64 = 0;
        let mut stuck_after_boundary = 0u32;

        while frames < BOUNDARY + STEP * 50 {
            frames += STEP;

            let server_bucket: u32 = if frames < BOUNDARY { 64 } else { 128 };

            let ask = Ask {
                recording_id: api::RecordingId::new(1),
                offset: 0,
                len: frames,
                bucket: 64,
                from: 0,
                to: (frames / 64) as u32,
            };

            let carries_on = drawn.as_ref().is_some_and(|was| continues(was, &ask));

            let from = if carries_on {
                continuation_from(&held, &ask).unwrap_or(ask.from)
            } else {
                ask.from
            };

            if from >= ask.to {
                if frames >= BOUNDARY {
                    stuck_after_boundary += 1;
                }
                drawn = Some(ask);
                continue;
            }

            let stride = u64::from(server_bucket);
            let want = u64::from(ask.bucket.max(1));
            let start = ((from as u64) * want / stride) as usize;
            let end = (((ask.to as u64) * want).div_ceil(stride) as usize).max(start);

            let min: Vec<f32> = (start..end).map(|i| i as f32).collect();
            let max = min.clone();

            held.absorb(start, server_bucket, 1, start as u64 * stride, &min, &max);

            drawn = Some(ask);
        }

        assert_eq!(
            stuck_after_boundary, 0,
            "the lane found nothing new to ask for on {stuck_after_boundary} ticks \
             after the take crossed its first decimation, though the take kept \
             growing -- that is what draws flat and never redraws"
        );

        let covered = held.origin + held.len() as u64 * u64::from(held.bucket.max(1));
        assert!(
            covered + u64::from(held.bucket.max(1)) >= frames,
            "the lane last held a waveform reaching {covered}, well short of the \
             {frames} frames actually recorded"
        );
    }

    /// **A zoom or viewport change during a recording does not stall the
    /// lane, or answer it with nothing where real data already exists.** The
    /// reporter's own account of what preceded the symptom -- "I had moved
    /// the tracks view and possibly zoomed and moved the viewport" -- changes
    /// two things `a_live_lane_keeps_drawing_past_a_real_decimation` above
    /// holds fixed for the whole run: the requested bucket, and where `from`
    /// points. This drives the same `continues`/`continuation_from`/
    /// `Peaks::absorb` sequence, but part way through -- past the first
    /// decimation -- switches to a coarser bucket and a window pinned to the
    /// live edge rather than the take's start, the way zooming out and
    /// following the recording would. The simulated answer follows the same
    /// `level_for`/`fold_from` arithmetic the server actually uses (checked
    /// against `live_peaks_keep_frame_coordinates_after_decimation`'s table
    /// in crates/livemix/src/web.rs), not a fixture.
    #[test]
    fn a_live_lane_keeps_drawing_through_a_zoom_and_pan_mid_recording() {
        const BOUNDARY: u64 = 524_288 * 64;
        const STEP: u64 = 48_000;
        const ZOOM_AT: u64 = BOUNDARY + STEP * 20;
        const NEW_BUCKET: u32 = 256;
        const RECENT_WINDOW: u64 = STEP * 10;

        fn server_answer(frames: u64, want: u32, from: u32, to: u32) -> (u32, usize, Vec<f32>) {
            let server_bucket: u64 = if frames < BOUNDARY { 64 } else { 128 };
            let fine_len: u64 = if frames < BOUNDARY {
                frames / server_bucket
            } else {
                262_144 + (frames - BOUNDARY) / server_bucket
            };

            let want64 = u64::from(want.max(1));
            let mut level = 0u64;
            while server_bucket << (level + 1) <= want64 {
                level += 1;
            }
            let stride = server_bucket << level;
            let per = 1u64 << level;

            let start = (u64::from(from) * want64) / stride;
            let end = (u64::from(to) * want64).div_ceil(stride);
            let groups = (fine_len / per).min(end);

            if start >= groups {
                return (stride as u32, start as usize, Vec::new());
            }

            let n = (groups - start) as usize;
            let min: Vec<f32> = (start as usize..start as usize + n)
                .map(|i| i as f32)
                .collect();
            (stride as u32, start as usize, min)
        }

        let mut drawn: Option<Ask> = None;
        let mut held = Peaks::default();
        let mut frames: u64 = 0;
        let mut bucket: u32 = 64;
        let mut following_edge = false;
        let mut stuck_after_zoom = 0u32;
        let mut emptied_after_zoom = 0u32;

        while frames < ZOOM_AT + STEP * 50 {
            frames += STEP;

            if frames >= ZOOM_AT {
                bucket = NEW_BUCKET;
                following_edge = true;
            }

            let window_from = if following_edge {
                frames.saturating_sub(RECENT_WINDOW)
            } else {
                0
            };

            let want = u64::from(bucket);
            let ask = Ask {
                recording_id: api::RecordingId::new(1),
                offset: 0,
                len: frames,
                bucket,
                from: (window_from / want) as u32,
                to: (frames / want) as u32,
            };

            let carries_on = drawn.as_ref().is_some_and(|was| continues(was, &ask));

            let from = if carries_on {
                continuation_from(&held, &ask).unwrap_or(ask.from)
            } else {
                ask.from
            };

            if from >= ask.to {
                if frames >= ZOOM_AT {
                    stuck_after_zoom += 1;
                }
                drawn = Some(ask);
                continue;
            }

            let (resp_bucket, start, min) = server_answer(frames, bucket, from, ask.to);

            if frames >= ZOOM_AT && min.is_empty() {
                emptied_after_zoom += 1;
            }

            let max = min.clone();
            held.absorb(
                start,
                resp_bucket,
                1,
                start as u64 * u64::from(resp_bucket),
                &min,
                &max,
            );

            drawn = Some(ask);
        }

        assert_eq!(
            stuck_after_zoom, 0,
            "the lane found nothing new to ask for on {stuck_after_zoom} ticks after \
             zooming and panning mid-recording, though the take kept growing"
        );
        assert_eq!(
            emptied_after_zoom, 0,
            "the desk answered {emptied_after_zoom} post-zoom ticks with nothing, \
             though the requested window was already recorded"
        );

        let covered = held.origin + held.len() as u64 * u64::from(held.bucket.max(1));
        assert!(
            covered + u64::from(held.bucket.max(1)) >= frames,
            "the lane last held a waveform reaching {covered}, well short of the \
             {frames} frames actually recorded"
        );
    }
}

impl Tracks {
    /// Where a take begins and what stretch of its recording it plays.
    pub(crate) fn stretch(&self, snippet_id: SnippetId) -> Option<Stretch> {
        let tracks = self.global.tracks().borrow();

        tracks
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .map(|s| Stretch {
                at: s.at,
                lead: s.lead(),
                offset: s.offset(),
                len: s.played(),
            })
    }

    /// A part's fade length at one end, read fresh off the model.
    pub(crate) fn fade_of(&self, snippet_id: SnippetId, part: usize, tail: bool) -> Option<u64> {
        self.global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part))
            .map(|p| match tail {
                true => p.fade_out,
                false => p.fade_in,
            })
    }

    /// Where a part sits inside its take, read fresh off the model.
    pub(crate) fn part_start(&self, snippet_id: SnippetId, part: usize) -> Option<u64> {
        self.global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part))
            .map(|p| p.start)
    }

    /// **What the level does across one seam**, drawn over the two parts it
    /// joins: one line falling and one rising, which is the pair of levels the
    /// mixer is about to read.
    pub(crate) fn crossing(
        &self,
        ctx: &Context<Self>,
        snippet: &Snippet,
        at: usize,
        from: u64,
        to: u64,
    ) -> Html {
        let take = snippet.len().max(1) as f64;

        let Some(part) = snippet.parts.get(at) else {
            return Html::default();
        };

        let shape = part.shape;
        let snippet_id = snippet.id;
        let link = ctx.link();

        const STEPS: usize = 24;

        let line = |rising: bool| {
            let mut points = String::new();

            for step in 0..=STEPS {
                let over = step as f32 / STEPS as f32;

                let level = match rising {
                    true => shape.level(over),
                    false => shape.opposite(over),
                };

                use std::fmt::Write;
                let _ = write!(points, "{:.3},{:.3} ", over * 100.0, 100.0 - level * 100.0);
            }

            points
        };

        let left = from as f64 / take * 100.0;
        let width = (to.saturating_sub(from)) as f64 / take * 100.0;

        let ongrip = link.callback(move |e: PointerEvent| {
            e.stop_propagation();

            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                let _ = target.set_pointer_capture(e.pointer_id());
            }

            Msg::GrabSeam(snippet_id, at)
        });

        let onmenu = link.callback(move |e: MouseEvent| {
            e.prevent_default();
            e.stop_propagation();
            Msg::SeamMenu(Some((
                snippet_id,
                at,
                (f64::from(e.client_x()), f64::from(e.client_y())),
            )))
        });

        html! {
            <span
                class="tracks-crossing"
                data-test="crossing"
                data-part={at.to_string()}
                data-shape={shape.key()}
                style={format!("left: {left:.4}%; width: {width:.4}%")}
                oncontextmenu={onmenu}
            >
                <svg viewBox="0 0 100 100" preserveAspectRatio="none">
                    <polyline class="tracks-crossing-out" points={line(false)} />
                    <polyline class="tracks-crossing-in" points={line(true)} />
                </svg>
                <span
                    class="tracks-seam-grip"
                    data-test="take-seam"
                    data-part={at.to_string()}
                    onpointerdown={ongrip}
                />
            </span>
        }
    }

    /// **The fade at one end of a take**: the level it travels, and the handle
    /// that lengthens it.
    pub(crate) fn fade_handle(&self, ctx: &Context<Self>, snippet: &Snippet, tail: bool) -> Html {
        let at = match tail {
            true => snippet.parts.len().saturating_sub(1),
            false => 0,
        };

        let Some(part) = snippet.parts.get(at) else {
            return Html::default();
        };

        let frames = match tail {
            true => part.fade_out,
            false => part.fade_in,
        };

        let take = snippet.len().max(1) as f64;
        let snippet_id = snippet.id;
        let shape = part.fade_shape;

        let onpointerdown = ctx.link().callback(move |e: PointerEvent| {
            e.stop_propagation();

            if let Some(target) = e.target_dyn_into::<web_sys::Element>() {
                let _ = target.set_pointer_capture(e.pointer_id());
            }

            Msg::GrabFade(snippet_id, at, tail)
        });

        let line = (frames > 0).then(|| {
            const STEPS: usize = 16;
            let mut points = String::new();

            for step in 0..=STEPS {
                let over = step as f32 / STEPS as f32;

                let level = match tail {
                    true => shape.opposite(over),
                    false => shape.level(over),
                };

                use std::fmt::Write;
                let _ = write!(points, "{:.3},{:.3} ", over * 100.0, 100.0 - level * 100.0);
            }

            html! {
                <svg viewBox="0 0 100 100" preserveAspectRatio="none">
                    <polyline class="tracks-fade-line" points={points} />
                </svg>
            }
        });

        let width = frames as f64 / take * 100.0;

        let style = match tail {
            true => format!("right: 0; width: {width:.4}%"),
            false => format!("left: 0; width: {width:.4}%"),
        };

        html! {
            <span
                class={classes!("tracks-fade", tail.then_some("tracks-fade-tail"))}
                data-test="take-fade"
                data-tail={tail.to_string()}
                style={style}
                {onpointerdown}
                oncontextmenu={ctx.link().callback(move |e: MouseEvent| {
                    e.prevent_default();
                    e.stop_propagation();

                    Msg::FadeMenu(Some((
                        snippet_id,
                        at,
                        tail,
                        (f64::from(e.client_x()), f64::from(e.client_y())),
                    )))
                })}
            >
                {line}
                <span class="tracks-fade-grip" />
            </span>
        }
    }

    /// **The menu a crossfade opens on itself**, which is where its shape is
    /// chosen. Opened by a right-click on the crossing rather than on the take,
    /// so the two questions -- what this take is, and how this seam travels --
    /// are asked of the thing each is about.
    pub(crate) fn seam_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((snippet_id, part, at)) = self.seam_menu else {
            return Html::default();
        };

        let link = ctx.link();

        let held = self
            .global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part))
            .map(|p| p.shape);

        let shapes = api::FadeShape::ALL.into_iter().map(|shape| {
            let on = held == Some(shape);

            html! {
                <MenuItem
                    key={shape.key()}
                    active={on}
                    pressed={on}
                    test="crossing-shape"
                    shape={shape.key()}
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::SetShape(snippet_id, part, shape, false)
                    })}
                >
                    {self.l10n.text(shape_key(shape))}
                </MenuItem>
            }
        });

        html! {
            <ContextMenu
                icon="arrows-right-left"
                prompt={self.l10n.text("tracks-crossing")}
                {at}
                on_close={link.callback(|()| Msg::SeamMenu(None))}
            >
                <menu-label>{self.l10n.text("tracks-crossing-shape")}</menu-label>
                <menu-group>{for shapes}</menu-group>
            </ContextMenu>
        }
    }

    /// **The menu one end fade opens on itself**, which is where it is taken
    /// back to nothing and where its curve is chosen.
    pub(crate) fn fade_menu(&self, ctx: &Context<Self>) -> Html {
        let Some((snippet_id, part, tail, at)) = self.fade_menu else {
            return Html::default();
        };

        let link = ctx.link();

        let held = self
            .global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .and_then(|s| s.parts.get(part).map(|p| p.fade_shape));

        let shape = held.unwrap_or_default();

        let shapes = api::FadeShape::ALL.into_iter().map(|choice| {
            let on = shape == choice;

            html! {
                <MenuItem
                    key={choice.key()}
                    active={on}
                    pressed={on}
                    test="fade-shape"
                    shape={choice.key()}
                    onclick={link.callback(move |_: MouseEvent| {
                        Msg::SetShape(snippet_id, part, choice, true)
                    })}
                >
                    {self.l10n.text(shape_key(choice))}
                </MenuItem>
            }
        });

        html! {
            <ContextMenu
                icon="arrow-trending-up"
                prompt={self.l10n.text(match tail {
                    true => "tracks-fade-out",
                    false => "tracks-fade-in",
                })}
                {at}
                on_close={link.callback(|()| Msg::FadeMenu(None))}
            >
                <menu-group>
                    <MenuItem
                        test="fade-reset"
                        onclick={link.callback(move |_: MouseEvent| {
                            Msg::ResetFade(snippet_id, part, tail)
                        })}
                    >
                        {self.l10n.text("tracks-fade-reset")}
                    </MenuItem>
                </menu-group>

                <menu-label>{self.l10n.text("tracks-fade-shape")}</menu-label>
                <menu-group>{for shapes}</menu-group>
            </ContextMenu>
        }
    }

    /// Ask for the part of every drawn take's waveform this copy has not got.
    pub(crate) fn want_peaks(&mut self, ctx: &Context<Self>) {
        let dragging = match self.pressed {
            Some(Gesture::Edge { snippet, .. }) => Some(snippet),
            _ => None,
        };

        let bucket = api::peak_bucket(self.want_bucket());
        let mut wanted = Vec::new();

        let live = {
            let tracks = self.global.tracks().borrow();

            tracks
                .values()
                .flat_map(|track| track.snippets.values())
                .flat_map(|snippet| (0..snippet.parts.len()).map(move |at| (snippet.id, at)))
                .collect::<std::collections::HashSet<_>>()
        };

        self.peaks.retain(|key, _| live.contains(key));
        self.drawn.retain(|key, _| live.contains(key));
        self.asking.retain(|key, _| live.contains(key));
        self.retried.retain(|key, _| live.contains(key));

        {
            let tracks = self.global.tracks().borrow();

            for track in tracks.values() {
                for snippet in track.snippets.values() {
                    for (at, part) in snippet.parts.iter().enumerate() {
                        let key = (snippet.id, at);

                        if self.asking.contains_key(&key) || Some(snippet.id) == dragging {
                            continue;
                        }

                        let ask = self.ask_for(snippet, part, bucket);

                        if self.drawn.get(&key) == Some(&ask) {
                            continue;
                        }

                        if ask.to <= ask.from {
                            self.drawn.insert(key, ask);
                            continue;
                        }

                        let held = self.peaks.get(&key);

                        let carries_on = snippet.recording
                            && self.drawn.get(&key).is_some_and(|was| continues(was, &ask));

                        let from = match (carries_on, held) {
                            (true, Some(held)) => continuation_from(held, &ask).unwrap_or(ask.from),
                            _ => ask.from,
                        };

                        if from >= ask.to {
                            self.drawn.insert(key, ask);
                            continue;
                        }

                        wanted.push((key, ask, from));
                    }
                }
            }
        }

        for (key, ask, from) in wanted {
            let on_peaks = ctx.link().callback(move |tail| Msg::Peaks(key, tail));

            let Some(request) = self.global.snippet_peaks(
                key.0,
                key.1,
                ask.recording_id,
                ask.offset,
                ask.len,
                from,
                ask.to,
                ask.bucket,
                on_peaks,
            ) else {
                continue;
            };

            self.asking.insert(key, request);

            self.drawn.insert(key, ask);
        }
    }

    /// How many frames one drawn column of a waveform is worth at this zoom.
    fn want_bucket(&self) -> u32 {
        let frames = self.span * self.rate() / VIEW_COLUMNS;
        frames.max(1.0).min(f64::from(u32::MAX)) as u32
    }

    /// What a take's waveform is wanted at: which stretch it plays, at what
    /// resolution, and which window of it is on screen.
    fn ask_for(&self, snippet: &Snippet, part: &crate::state::Part, bucket: u32) -> Ask {
        let rate = self.rate();

        let at = snippet.at.saturating_add(part.start) as f64 / rate;

        let near = ((self.start - self.span * VIEW_MARGIN) - at).max(0.0) * rate;
        let far = ((self.start + self.span * (1.0 + VIEW_MARGIN)) - at).max(0.0) * rate;

        let stride = u64::from(bucket.max(1));

        let len = part.len;

        let from = (near as u64).min(len) / stride;
        let to = (far as u64).min(len).div_ceil(stride);

        Ask {
            recording_id: part.recording_id,
            offset: part.offset,
            len,
            bucket,
            from: from.min(u64::from(u32::MAX)) as u32,
            to: to.min(u64::from(u32::MAX)) as u32,
        }
    }

    /// How wide the strip a lane is heard through is, if this copy knows.
    fn feed_width(&self, track: &Track) -> Option<usize> {
        let (target, _) = track.feeds()?;

        match target {
            TrackTarget::Port { id } => self
                .global
                .ports()
                .borrow()
                .get(&id)
                .map(|p| p.kind.channels()),
            TrackTarget::Bus { id } => self
                .global
                .buses()
                .borrow()
                .get(&id)
                .map(|b| b.kind.channels()),
        }
    }

    /// The recording's width and the feed's, when the two do not agree.
    ///
    /// **A MIDI take has no width to disagree about.** Its channel count is a
    /// column a recording row has rather than a fact about what it plays, so
    /// comparing it against a stereo strip marked every MIDI take as one that
    /// would not fit.
    pub(crate) fn widths(&self, track: &Track, snippet: &Snippet) -> Option<(usize, usize)> {
        let feed = self.feed_width(track)?.max(1);

        let recordings = self.global.recordings();
        let recordings = recordings.borrow();
        let recording = recordings.get(&snippet.recording_id())?;

        if recording.signal.is_midi() {
            return None;
        }

        let take = usize::from(recording.channels.max(1));

        (take != feed).then_some((take, feed))
    }

    /// Whether a take can be played where its lane is heard.
    pub(crate) fn fits(&self, track: &Track, snippet: &Snippet) -> bool {
        track.fold != api::Fold::Refuse || self.widths(track, snippet).is_none()
    }

    /// The two widths that do not agree, said as a sentence.
    pub(crate) fn mismatch(&self, track: &Track, snippet: &Snippet) -> Option<String> {
        let (take, feed) = self.widths(track, snippet)?;

        Some(self.l10n.msg(
            "tracks-take-mismatch",
            &args([
                ("take", take.to_string()),
                ("feed", feed.to_string()),
                ("name", self.feed_name(track)),
            ]),
        ))
    }

    /// Which channel the lane is heard through, as a word.
    pub(crate) fn feed_name(&self, track: &Track) -> String {
        match track.feeds() {
            Some((target, _)) => self.strip_name(target),
            None => self.l10n.text("tracks-source-none").to_string(),
        }
    }
}
