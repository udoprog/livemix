use super::*;

/// **How long to wait on one outstanding request before giving up on it, in
/// milliseconds of real time.** `want_peaks` runs on every `Msg::Changed` --
/// one per model update from the desk, and not only ones about the take
/// asking -- plus every other lane's own `Msg::Peaks` reply, so a count of
/// *passes* conflates "this request is slow" with "the desk is busy" and
/// gives up sooner the busier things get, exactly backwards from what a
/// give-up policy should do. Measuring wall time instead makes the two
/// independent: this is generous on purpose, well past any request that is
/// merely slow, never so tight it fires on a healthy one, and it does not
/// shrink just because other lanes are chatty. A request whose callback
/// never fires at all -- a dropped or replaced `ws::Request` handle invokes
/// nothing -- has no other way back into `want_peaks`'s reach; see
/// `a_lost_response_wedges_a_live_lane_for_good` below.
///
/// `pub(crate)` rather than `pub(super)`: the take player window
/// (`ui::window::player_waveform`) reuses this and `continuation_from` for its
/// own single-take ask, rather than growing its own give-up-and-retry cadence.
pub(crate) const ASKING_TIMEOUT_MS: f64 = 8_000.0;

/// Continue in the request's units, provided the held window still covers its
/// beginning. A decimated tail alone must first be replaced by the full window.
pub(crate) fn continuation_from(held: &Peaks, ask: &Ask) -> Option<u32> {
    let stride = u64::from(held.bucket.max(1));
    let want = u64::from(ask.bucket.max(1));
    let start = ask.offset.saturating_add(u64::from(ask.from) * want);

    if held.bucket < ask.bucket || held.origin > start / stride * stride {
        return None;
    }

    let end = held.origin.saturating_add(held.len() as u64 * stride);
    Some((end.saturating_sub(ask.offset) / want).min(u64::from(u32::MAX)) as u32)
}

/// How long the first retry of an ask the desk could not answer waits, in
/// milliseconds; each retry after it waits twice as long as the one before.
pub(crate) const RETRY_FIRST_MS: f64 = 250.0;

/// How often [`RetrySchedule`] is checked for a retry that has come due.
pub(crate) const RETRY_POLL_MS: i32 = 100;

/// **When each unanswered or failed waveform ask may be asked again.**
///
/// An answer with `answered` false short of [`MAX_EMPTY_RETRIES`], or a
/// transport error, forgets the ask -- and on a quiet page nothing else runs
/// another `want_peaks` pass, so the take sat on its placeholder bar for good.
/// Chaining a pass straight off the reply would instead ask an unanswering desk
/// as fast as the round trip allows. This holds each such key back until its
/// back-off has run out, and `Msg::RetryTick` runs the pass that asks again.
#[derive(Debug)]
pub(crate) struct RetrySchedule<K> {
    at: HashMap<K, f64>,
}

impl<K> Default for RetrySchedule<K> {
    fn default() -> Self {
        Self { at: HashMap::new() }
    }
}

impl<K> RetrySchedule<K>
where
    K: Copy + Eq + std::hash::Hash,
{
    /// How long to wait after the `tries`-th ask in a row went unanswered.
    pub(crate) fn delay_ms(tries: u32) -> f64 {
        RETRY_FIRST_MS * f64::from(1u32 << tries.saturating_sub(1).min(MAX_EMPTY_RETRIES))
    }

    /// Hold `key` back after its `tries`-th failed ask in a row, answering
    /// whether a retry was scheduled: none is once `tries` passes the cap.
    pub(crate) fn schedule(&mut self, key: K, tries: u32, now: f64) -> bool {
        if tries > MAX_EMPTY_RETRIES {
            self.at.remove(&key);
            return false;
        }

        self.at.insert(key, now + Self::delay_ms(tries));
        true
    }

    /// Whether `key` is still waiting out its back-off, so a pass skips it.
    pub(crate) fn waiting(&self, key: &K, now: f64) -> bool {
        self.at.get(key).is_some_and(|&at| now < at)
    }

    /// Let go of every key whose back-off has run out, answering whether any
    /// did -- which is when a pass has something to ask again.
    pub(crate) fn take_due(&mut self, now: f64) -> bool {
        let before = self.at.len();
        self.at.retain(|_, &mut at| now < at);
        self.at.len() != before
    }

    pub(crate) fn forget(&mut self, key: &K) {
        self.at.remove(key);
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) {
        self.at.retain(|key, _| keep(key));
    }

    pub(crate) fn clear(&mut self) {
        self.at.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.at.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **An ask the desk could not answer is asked again on its own, backing
    /// off, and not after the cap.** Each failure holds the key back twice as
    /// long as the last, a pass run meanwhile skips it rather than asking at
    /// round-trip speed, the tick after the back-off lets it go, and the
    /// failure after the [`MAX_EMPTY_RETRIES`]th retry schedules nothing --
    /// that last retry's answer is the one `resolved` trusts anyway.
    #[test]
    fn a_failed_ask_is_retried_on_a_backing_off_timer_up_to_the_cap() {
        let key = (SnippetId::new(1), 0usize);
        let mut schedule = RetrySchedule::default();
        let mut now = 1_000.0;
        let mut waits = Vec::new();

        for tries in 1..=MAX_EMPTY_RETRIES {
            assert!(
                schedule.schedule(key, tries, now),
                "try {tries} was not rescheduled"
            );
            assert!(
                schedule.waiting(&key, now),
                "try {tries} was asked again at once"
            );

            let wait = RetrySchedule::<(SnippetId, usize)>::delay_ms(tries);
            assert!(
                schedule.waiting(&key, now + wait - 1.0),
                "try {tries} was let go before its back-off ran out"
            );
            assert!(
                !schedule.take_due(now + wait - 1.0),
                "a tick before the back-off ran out said a retry was due"
            );

            now += wait;
            assert!(
                schedule.take_due(now),
                "the tick at try {tries}'s deadline let nothing go"
            );
            assert!(!schedule.waiting(&key, now));
            assert!(schedule.is_empty());

            waits.push(wait);
        }

        assert!(waits[0] >= RETRY_FIRST_MS);
        assert!(
            waits.windows(2).all(|w| w[1] == w[0] * 2.0),
            "the back-off did not double: {waits:?}"
        );

        assert!(
            !schedule.schedule(key, MAX_EMPTY_RETRIES + 1, now),
            "an ask past the cap was scheduled again"
        );
        assert!(schedule.is_empty(), "the cap left a retry pending");
    }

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

    /// **A single lost response wedges a lane's waveform for good.**
    /// `want_peaks` keeps at most one outstanding request per take --
    /// `self.asking` -- and skips a key outright while one is in flight. Every
    /// path that clears an entry (`Msg::Peaks`'s three branches,
    /// `Msg::Reconnected`, the liveness `retain` in `Msg::Changed`) requires
    /// either that request's own response to arrive or the take to die.
    /// Nothing clears a request whose callback simply never fires -- which is
    /// exactly what a dropped or replaced `musli_web::web03::Request` handle
    /// does: its `Drop`/`clear()` remove the pending entry from the channel's
    /// own map without ever invoking the callback that would send
    /// `Msg::Peaks`. This drives the same want_peaks/Msg::Peaks sequence the
    /// other tests here do, but loses exactly one response, and checks
    /// whether a take that keeps growing for a long time afterwards ever
    /// draws again. It does not -- this is what "it drew fine for a while and
    /// then stopped being updated" looks like, with no error and no recovery
    /// short of a reconnect.
    #[test]
    fn a_lost_response_wedges_a_live_lane_for_good() {
        const STEP: u64 = 48_000;
        const LOSE_AT_TICK: u32 = 5;
        const TOTAL_TICKS: u32 = 200;

        let mut asking = false;
        let mut drawn: Option<Ask> = None;
        let mut retried = 0u32;
        let mut held = Peaks::default();
        let mut frames: u64 = 0;
        let mut coverage_at_loss = None;

        for tick in 0..TOTAL_TICKS {
            frames += STEP;

            let ask = Ask {
                recording_id: api::RecordingId::new(1),
                offset: 0,
                len: frames,
                bucket: 64,
                from: 0,
                to: (frames / 64) as u32,
            };

            if asking {
                continue;
            }

            if drawn.as_ref() == Some(&ask) {
                continue;
            }

            let carries_on = drawn.as_ref().is_some_and(|was| continues(was, &ask));

            let from = if carries_on {
                continuation_from(&held, &ask).unwrap_or(ask.from)
            } else {
                ask.from
            };

            if from >= ask.to {
                drawn = Some(ask);
                continue;
            }

            // The request goes out -- `self.asking.insert(key, request);
            // self.drawn.insert(key, ask);` in the real `want_peaks`.
            asking = true;
            let to = ask.to;
            drawn = Some(ask);

            if tick == LOSE_AT_TICK {
                coverage_at_loss =
                    Some(held.origin + held.len() as u64 * u64::from(held.bucket.max(1)));
                continue;
            }

            // Every other tick's response arrives synchronously, as the
            // other tests here model, mirroring `Msg::Peaks`'s success path.
            asking = false;

            let min: Vec<f32> = (u64::from(from)..u64::from(to)).map(|i| i as f32).collect();
            let max = min.clone();
            let tail = PeaksTail {
                first: from as usize,
                bucket: 64,
                channels: 1,
                origin: u64::from(from) * 64,
                min,
                max,
                answered: true,
            };

            if !resolved(&tail, retried) {
                drawn = None;
                retried += 1;
                continue;
            }
            retried = 0;

            held.absorb(
                tail.first,
                tail.bucket,
                tail.channels,
                tail.origin,
                &tail.min,
                &tail.max,
            );
        }

        let coverage_at_loss = coverage_at_loss.expect("test setup never lost a response");
        let final_coverage = held.origin + held.len() as u64 * u64::from(held.bucket.max(1));

        assert_eq!(
            final_coverage, coverage_at_loss,
            "the lane kept absorbing new peaks after tick {LOSE_AT_TICK}'s response was \
             lost, though nothing in want_peaks clears an outstanding request except \
             that same response arriving"
        );

        assert!(
            final_coverage + 64 < frames,
            "the lane's last held waveform reaches {final_coverage}, far short of the \
             {frames} frames the take actually grew to over the {TOTAL_TICKS} ticks \
             after one response was lost"
        );
    }

    /// **`ASKING_TIMEOUT_MS` is what turns the wedge above into a stall
    /// instead of a dead end.** Same setup as
    /// `a_lost_response_wedges_a_live_lane_for_good` -- one response lost,
    /// nothing else changed -- but this time the loop also tracks simulated
    /// wall time the way the fixed one does, and gives the request up once
    /// that clock has advanced `ASKING_TIMEOUT_MS` past when it went out. The
    /// lane goes quiet for that long and then keeps drawing, converging on
    /// the take's current length rather than staying frozen at the point of
    /// loss.
    #[test]
    fn a_stale_request_is_abandoned_and_asked_again() {
        const STEP: u64 = 48_000;
        const DT_MS: f64 = 10.0;
        const LOSE_AT_TICK: u32 = 5;
        const TOTAL_TICKS: u32 = 5_000;

        let mut asking = false;
        let mut asking_since: Option<f64> = None;
        let mut drawn: Option<Ask> = None;
        let mut retried = 0u32;
        let mut held = Peaks::default();
        let mut frames: u64 = 0;
        let mut now = 0.0;

        for tick in 0..TOTAL_TICKS {
            now += DT_MS;
            frames += STEP;

            let ask = Ask {
                recording_id: api::RecordingId::new(1),
                offset: 0,
                len: frames,
                bucket: 64,
                from: 0,
                to: (frames / 64) as u32,
            };

            if asking {
                let since = asking_since.unwrap_or(now);

                if now - since < ASKING_TIMEOUT_MS {
                    continue;
                }

                asking = false;
                asking_since = None;
                drawn = None;
            }

            if drawn.as_ref() == Some(&ask) {
                continue;
            }

            let carries_on = drawn.as_ref().is_some_and(|was| continues(was, &ask));

            let from = if carries_on {
                continuation_from(&held, &ask).unwrap_or(ask.from)
            } else {
                ask.from
            };

            if from >= ask.to {
                drawn = Some(ask);
                continue;
            }

            asking = true;
            asking_since = Some(now);
            let to = ask.to;
            drawn = Some(ask);

            if tick == LOSE_AT_TICK {
                continue;
            }

            asking = false;
            asking_since = None;

            let min: Vec<f32> = (u64::from(from)..u64::from(to)).map(|i| i as f32).collect();
            let max = min.clone();
            let tail = PeaksTail {
                first: from as usize,
                bucket: 64,
                channels: 1,
                origin: u64::from(from) * 64,
                min,
                max,
                answered: true,
            };

            if !resolved(&tail, retried) {
                drawn = None;
                retried += 1;
                continue;
            }
            retried = 0;

            held.absorb(
                tail.first,
                tail.bucket,
                tail.channels,
                tail.origin,
                &tail.min,
                &tail.max,
            );
        }

        let covered = held.origin + held.len() as u64 * u64::from(held.bucket.max(1));

        assert!(
            covered + u64::from(held.bucket.max(1)) >= frames,
            "the lane never caught back up after its lost request went stale -- \
             last held waveform reaches {covered}, well short of the {frames} \
             frames actually recorded over {TOTAL_TICKS} ticks"
        );
    }

    /// **A take that has stopped growing recovers from a lost request too.**
    /// The two tests above only ever lose a request for a take that is still
    /// growing, where the very next `ask_for` computes something different
    /// from what was lost -- the mismatch alone would force a fresh request
    /// even if give-up only cleared `asking`. A finished take's `ask` never
    /// changes pass to pass, so a give-up that dropped only
    /// `asking`/`asking_since` would leave `self.drawn.get(&key) ==
    /// Some(&ask)` true forever, and the `continue` right after that check
    /// would skip this key for the rest of the session -- freed from
    /// `asking`, but never asked again. This is what the lead's own reading
    /// caught and this test guards: drop `drawn` alongside `asking` on
    /// give-up, or a finished take whose one request is lost never draws.
    #[test]
    fn a_stale_request_on_an_unchanging_ask_is_asked_again() {
        const DT_MS: f64 = 10.0;
        const TOTAL_TICKS: u32 = 5_000;

        let ask = Ask {
            recording_id: api::RecordingId::new(1),
            offset: 0,
            len: 100_000,
            bucket: 64,
            from: 0,
            to: 1_000,
        };

        let mut asking = false;
        let mut asking_since: Option<f64> = None;
        let mut drawn: Option<Ask> = None;
        let mut held = Peaks::default();
        let mut answered = false;
        let mut now = 0.0;

        for tick in 0..TOTAL_TICKS {
            now += DT_MS;

            if asking {
                let since = asking_since.unwrap_or(now);

                if now - since < ASKING_TIMEOUT_MS {
                    continue;
                }

                asking = false;
                asking_since = None;
                drawn = None;
            }

            if drawn == Some(ask) {
                continue;
            }

            let carries_on = drawn.as_ref().is_some_and(|was| continues(was, &ask));

            let from = if carries_on {
                continuation_from(&held, &ask).unwrap_or(ask.from)
            } else {
                ask.from
            };

            if from >= ask.to {
                drawn = Some(ask);
                continue;
            }

            asking = true;
            asking_since = Some(now);
            drawn = Some(ask);

            if tick == 0 {
                // The one and only request this finished take ever needs is
                // exactly the one that gets lost.
                continue;
            }

            asking = false;
            asking_since = None;

            let min: Vec<f32> = (u64::from(from)..u64::from(ask.to))
                .map(|i| i as f32)
                .collect();
            let max = min.clone();
            let tail = PeaksTail {
                first: from as usize,
                bucket: 64,
                channels: 1,
                origin: u64::from(from) * 64,
                min,
                max,
                answered: true,
            };

            held.absorb(
                tail.first,
                tail.bucket,
                tail.channels,
                tail.origin,
                &tail.min,
                &tail.max,
            );
            answered = true;
        }

        assert!(
            answered,
            "a finished take whose only request was lost was never asked again once \
             want_peaks gave up on it -- its ask never changes, so a give-up that \
             clears only `asking` leaves `drawn` matching it forever"
        );

        assert_eq!(
            held.len(),
            (ask.to - ask.from) as usize,
            "the recovered request did not cover the take's full requested window"
        );
    }

    /// One lane's outstanding-request bookkeeping, standing in for the
    /// per-key fields `want_peaks` keeps in `Tracks` -- `asking`,
    /// `asking_since`, `drawn`, `peaks` and `retried` -- so a test can drive
    /// several lanes through the give-up policy side by side.
    #[derive(Default)]
    struct Lane {
        asking: bool,
        since: Option<f64>,
        drawn: Option<Ask>,
        retried: u32,
        held: Peaks,
        requests_sent: u32,
    }

    impl Lane {
        /// One `want_peaks`-shaped pass over this lane's single key, at
        /// simulated time `now`. Every call models one invocation of the
        /// real `want_peaks` -- whatever triggered it, a `Changed` event
        /// about this take or an entirely unrelated one, another lane's own
        /// `Msg::Peaks`, a drag -- since the real per-key check has no way to
        /// tell those apart either. Returns whether this pass just sent a
        /// fresh request, so a caller can script that request's answer to
        /// land later, or never.
        fn pass(&mut self, now: f64, ask: &Ask) -> bool {
            if self.asking {
                let since = self.since.unwrap_or(now);

                if now - since < ASKING_TIMEOUT_MS {
                    return false;
                }

                self.asking = false;
                self.since = None;
                self.drawn = None;
            }

            if self.drawn.as_ref() == Some(ask) {
                return false;
            }

            let carries_on = self.drawn.as_ref().is_some_and(|was| continues(was, ask));

            let from = if carries_on {
                continuation_from(&self.held, ask).unwrap_or(ask.from)
            } else {
                ask.from
            };

            if from >= ask.to {
                self.drawn = Some(*ask);
                return false;
            }

            self.asking = true;
            self.since = Some(now);
            self.drawn = Some(*ask);
            self.requests_sent += 1;
            true
        }

        /// Apply an answer landing asynchronously -- some passes after the
        /// request still marked `asking` went out, mirroring `Msg::Peaks`
        /// arriving later rather than inside the call that sent it.
        fn resolve(&mut self, from: u32, to: u32) {
            self.asking = false;
            self.since = None;

            let min: Vec<f32> = (u64::from(from)..u64::from(to)).map(|i| i as f32).collect();
            let max = min.clone();
            let tail = PeaksTail {
                first: from as usize,
                bucket: 64,
                channels: 1,
                origin: u64::from(from) * 64,
                min,
                max,
                answered: true,
            };

            if !resolved(&tail, self.retried) {
                self.drawn = None;
                self.retried += 1;
                return;
            }
            self.retried = 0;

            self.held.absorb(
                tail.first,
                tail.bucket,
                tail.channels,
                tail.origin,
                &tail.min,
                &tail.max,
            );
        }

        fn covered(&self) -> u64 {
            self.held.origin + self.held.len() as u64 * u64::from(self.held.bucket.max(1))
        }
    }

    /// **A response that is merely slow survives any number of unrelated
    /// `want_peaks` passes, as long as real time has not run out -- and a
    /// response that never arrives at all is still recovered once it has.**
    /// `want_peaks` runs once for every model update from the desk and every
    /// other lane's own reply, not only ones bearing on the key being
    /// checked, so counting those passes -- the old policy this replaces --
    /// made give-up race however busy the desk's other traffic happened to
    /// be, rather than how long any one request had actually been waiting: a
    /// take with a chatty neighbour could have its own healthy request
    /// cancelled in a fraction of the time a quiet one would tolerate. This
    /// drives two lanes through several hundred passes each -- far more than
    /// the old `MAX_ASKING_PASSES` of 50 ever tolerated -- standing in for
    /// continuous `Changed` events and each lane's own replies, but
    /// compressed into a few seconds of simulated wall time. Lane A's answer
    /// is merely slow: it lands with time to spare before
    /// `ASKING_TIMEOUT_MS`, and must be accepted without ever being abandoned
    /// or re-sent. Lane B's answer never arrives at all, and must still be
    /// abandoned and asked again once `ASKING_TIMEOUT_MS` has actually
    /// elapsed -- no sooner, and no later just because of how many passes
    /// went by -- with its retry then resolving normally.
    #[test]
    fn a_slow_reply_survives_traffic_and_a_lost_one_still_recovers() {
        const DT_MS: f64 = 5.0;
        const A_ANSWERS_AT_MS: f64 = 3_000.0;
        const B_RETRY_ANSWERS_AFTER_MS: f64 = 200.0;
        const TOTAL_MS: f64 = ASKING_TIMEOUT_MS + 2_000.0;

        let ask_a = Ask {
            recording_id: api::RecordingId::new(1),
            offset: 0,
            len: 100_000,
            bucket: 64,
            from: 0,
            to: 1_000,
        };
        let ask_b = Ask {
            recording_id: api::RecordingId::new(2),
            offset: 0,
            len: 200_000,
            bucket: 64,
            from: 0,
            to: 2_000,
        };

        let mut a = Lane::default();
        let mut b = Lane::default();

        let mut a_answered = false;
        let mut b_retry_due = None;
        let mut b_retry_answered = false;

        let mut now = 0.0;
        let mut passes = 0u32;

        while now < TOTAL_MS {
            now += DT_MS;
            passes += 1;

            a.pass(now, &ask_a);
            let b_sent = b.pass(now, &ask_b);

            if !a_answered && a.asking && now >= A_ANSWERS_AT_MS {
                a.resolve(ask_a.from, ask_a.to);
                a_answered = true;
            }

            if b_sent && b.requests_sent == 2 {
                b_retry_due = Some(now + B_RETRY_ANSWERS_AFTER_MS);
            }

            if !b_retry_answered && b.asking && b_retry_due.is_some_and(|due| now >= due) {
                b.resolve(ask_b.from, ask_b.to);
                b_retry_answered = true;
            }
        }

        assert!(
            passes > 1_000,
            "test setup drove only {passes} passes, not enough to exercise a policy \
             that used to give up after 50"
        );

        assert_eq!(
            a.requests_sent, 1,
            "lane A's merely-slow reply was abandoned or re-sent before it had a \
             chance to arrive, though only {A_ANSWERS_AT_MS}ms of the \
             {ASKING_TIMEOUT_MS}ms it is owed had elapsed when it landed"
        );
        assert!(a_answered, "test setup never resolved lane A's request");
        assert_eq!(
            a.covered(),
            u64::from(ask_a.to) * u64::from(a.held.bucket.max(1)),
            "lane A's slow-but-eventually-successful reply was not absorbed"
        );

        assert_eq!(
            b.requests_sent, 2,
            "lane B's permanently unanswered request was never abandoned and asked \
             again, though {TOTAL_MS}ms passed -- well past ASKING_TIMEOUT_MS"
        );
        assert!(
            b_retry_answered,
            "test setup never resolved lane B's retried request"
        );
        assert!(
            b.covered() > 0,
            "lane B never recovered a waveform after its first request was lost"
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
    /// that lengthens it. The handle sits at the boundary the fade is growing
    /// towards, not at the take's own edge, so it moves as the fade is dragged
    /// rather than sitting fixed at one end.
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
                {for shapes}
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

    /// **The viewport every [`Ask`] is built from**, as `(start, span,
    /// ruler_width)`. See [`Tracks::asked_view`].
    pub(crate) fn view_asked(&self) -> (f64, f64, f64) {
        (self.start, self.span, self.ruler_width)
    }

    /// Whether the take's recording is being rebuilt, so a pass over it is
    /// left to `RebuildTick`'s pace rather than chained off each reply.
    pub(crate) fn take_rebuilding(&self, snippet_id: SnippetId) -> bool {
        self.global
            .tracks()
            .borrow()
            .values()
            .find_map(|t| t.snippets.get(&snippet_id))
            .is_some_and(|snippet| {
                self.rebuilding_peaks.contains(&snippet.recording_id())
                    || self.global.recording_rebuilding(snippet.recording_id())
            })
    }

    /// Hold `key` back after its `tries`-th failed ask in a row and keep the
    /// clock running that asks again once the back-off runs out.
    pub(crate) fn retry_later(&mut self, ctx: &Context<Self>, key: (SnippetId, usize), tries: u32) {
        if self.retry.schedule(key, tries, now_ms()) && self.retry_ticker.is_none() {
            self.retry_ticker = Some(Ticker::every(ctx, RETRY_POLL_MS, || Msg::RetryTick));
        }
    }

    /// Ask for the part of every drawn take's waveform this copy has not got.
    pub(crate) fn want_peaks(&mut self, ctx: &Context<Self>) {
        self.asked_view = Some(self.view_asked());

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
        self.asking_since.retain(|key, _| live.contains(key));
        self.retried.retain(|key, _| live.contains(key));
        self.retry.retain(|key| live.contains(key));

        {
            let tracks = self.global.tracks().borrow();

            for track in tracks.values() {
                for snippet in track.snippets.values() {
                    for (at, part) in snippet.parts.iter().enumerate() {
                        let key = (snippet.id, at);

                        if Some(snippet.id) == dragging || self.retry.waiting(&key, now_ms()) {
                            continue;
                        }

                        if self.asking.contains_key(&key) {
                            let since = self.asking_since.get(&key).copied().unwrap_or_else(now_ms);

                            if now_ms() - since < ASKING_TIMEOUT_MS {
                                continue;
                            }

                            // The request has outlived any plausible round
                            // trip without its callback ever firing -- lost,
                            // not merely slow. Dropping the handle here is
                            // what actually gives it up: `ws::Request` cancels
                            // on drop, and nothing else was ever going to
                            // remove this key from `asking`. `drawn` has to go
                            // with it: it was written optimistically when the
                            // lost request went out, and for a take whose ask
                            // never changes -- one that has stopped recording
                            // -- the ask computed just below would still match
                            // it, and the `continue` right after would skip
                            // this key forever without ever asking again.
                            self.asking.remove(&key);
                            self.asking_since.remove(&key);
                            self.drawn.remove(&key);
                        }

                        let ask = self.ask_for(snippet, part, bucket);

                        // A finished take's own ask never changes just
                        // because its summary is being rebuilt, so the drawn
                        // check below would otherwise skip it for good the
                        // moment it is first drawn. Asking again anyway is
                        // what lets each pass pick up more of what the
                        // rebuild has reached; `RebuildTick` is what drives a
                        // pass to happen at all while nothing else about the
                        // take is changing.
                        let rebuilding = self.rebuilding_peaks.contains(&snippet.recording_id())
                            || self.global.recording_rebuilding(snippet.recording_id());

                        if !rebuilding && self.drawn.get(&key) == Some(&ask) {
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
            self.asking_since.insert(key, now_ms());

            self.drawn.insert(key, ask);
        }
    }

    /// How many frames one drawn column of a waveform is worth at this zoom --
    /// from the lane's own measured, device-pixel-ratio-aware width where that
    /// has been measured, so a docked lane a few hundred pixels wide is not
    /// fetched (or drawn) at the same resolution as one filling a wide
    /// high-DPI monitor. `VIEW_COLUMNS` is only the fallback before the ruler
    /// has ever reported its width.
    fn want_bucket(&self) -> u32 {
        let columns = match self.ruler_width {
            width if width > 0.0 => width * crate::ui::device_pixel_ratio(),
            _ => VIEW_COLUMNS,
        };
        let frames = self.span * self.rate() / columns.max(1.0);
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
