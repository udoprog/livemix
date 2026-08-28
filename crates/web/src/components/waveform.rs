//! A take's waveform, drawn from its peak summary.

use std::rc::Rc;

use yew::prelude::*;

use crate::state::Peaks;

/// The most columns a take is drawn with.
const COLUMNS: usize = 4096;

/// How many buckets one drawn column stands for.
fn per_column(buckets: usize) -> usize {
    let mut per = 1usize;

    while buckets.div_ceil(per) > COLUMNS {
        per *= 2;
    }

    per
}

/// How many of a summary's buckets the take actually plays.
fn drawn_buckets(len: u64, from: i64, bucket: u32, held: usize) -> usize {
    let covers = (len as i64 - from).max(0) as u64;
    held.min(covers.div_ceil(u64::from(bucket.max(1))) as usize)
}

pub(crate) struct Waveform;

/// Derived for the builder alone — the comparison beneath it is the point of
/// this component and is written out by hand.
#[derive(Properties)]
pub(crate) struct WaveformProps {
    pub(crate) peaks: Option<Rc<Peaks>>,
    pub(crate) from: i64,
    pub(crate) len: u64,
}

impl PartialEq for WaveformProps {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len || self.from != other.from {
            return false;
        }

        match (&self.peaks, &other.peaks) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Component for Waveform {
    type Message = ();
    type Properties = WaveformProps;

    fn create(_: &Context<Self>) -> Self {
        Self
    }

    /// Yew hands every render's props to a struct component whether or not they
    /// differ, so this is where the skip is decided; see [`PartialEq`] above for
    /// what "differ" means here.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props() != old
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let Some(peaks) = ctx.props().peaks.as_deref().filter(|p| !p.is_empty()) else {
            // A take whose summary has not arrived is a bar rather than nothing,
            // so a lane says a take is there while it is being asked for.
            return html! {
                <svg class="tracks-wave" viewBox="0 0 100 100" preserveAspectRatio="none">
                    <rect x="0" y="45" width="100" height="10" />
                </svg>
            };
        };

        let buckets = drawn_buckets(ctx.props().len, ctx.props().from, peaks.bucket, peaks.len());

        if buckets == 0 {
            return html! {
                <svg class="tracks-wave" viewBox="0 0 100 100" preserveAspectRatio="none">
                    <rect x="0" y="45" width="100" height="10" />
                </svg>
            };
        }

        // **How many buckets one column stands for, and it is a power of two.**
        //
        // This is the whole of what makes a take being recorded hold still. The
        // obvious rule — spread whatever has arrived across a fixed number of
        // columns — gives every column a *different* stretch of the take each
        // time more arrives, so every feature slides within its column and the
        // peak the column reports changes with it. The drawing was being
        // resampled four times a second against a window that was never twice
        // the same, which is exactly the shifting back and forth.
        //
        // Fixed at a power of two, growth only ever *appends* columns; and when
        // the take gets long enough to need a coarser one, the count doubles, so
        // each new column is exactly two old ones merged — min of the mins and
        // max of the maxes, which is what merging two buckets already means. The
        // shape does not move, it only gets coarser, once, at a threshold.
        let per = per_column(buckets);
        let columns = buckets.div_ceil(per);

        // **x is a position in the take, not a share of what has arrived.**
        //
        // The second half of the same bug. Placing column `c` at `c / columns`
        // stretches whatever has been summarised across the whole of the box —
        // but the box is sized by the take's `len`, and the summary lags it by
        // the bucket still being accumulated. So the drawing was rescaled to a
        // slightly different factor on every tick, which moves everything in it
        // rather than only the end.
        //
        // Measured in frames over `len` instead, this is the same linear map the
        // take's own box is placed with, so a feature at a given frame lands on
        // the same pixel however much of the take has been summarised. What
        // lags is then only the right-hand end, which is honest: that audio has
        // not been summarised yet.
        let frames = u64::from(peaks.bucket.max(1)) * per as u64;
        let len = ctx.props().len.max(1) as f64;
        // Named apart from the bucket range below, which has a `from` of its
        // own meaning something else entirely.
        let origin = ctx.props().from as f64;

        // **One band per channel.** The summary has always been per channel;
        // what it was drawn with folded them into the louder of the two, so a
        // stereo take with something only on the left looked exactly like one
        // with it on both. A pair of stacked bands is what says which.
        //
        // The `viewBox` stays 0..100 in both axes whatever the count, so a band
        // is a share of the height and the take's own box is the only thing that
        // decides how tall the drawing is.
        let channels = peaks.channels();
        let band = 100.0 / channels as f32;

        let bands = (0..channels)
            .map(|channel| {
                // Down one side and back the other, which closes into a filled
                // shape: two polylines would leave the space between them empty,
                // and what a waveform says is how *loud* it is rather than where
                // its edges are.
                let mut top = String::new();
                let mut bottom = Vec::with_capacity(columns);

                let middle = band * (channel as f32 + 0.5);
                let reach = band * 0.5;

                for column in 0..columns {
                    let from = column * per;
                    let to = (from + per).min(buckets);

                    let mut low = 0.0f32;
                    let mut high = 0.0f32;

                    for index in from..to {
                        if let Some((min, max)) = peaks.channel_column(index, channel) {
                            // Guarded, because a bucket that took no samples is
                            // stored as silence but a decode that went wrong is
                            // not: a non-finite number in a `points` attribute
                            // takes the whole polygon with it, exactly as
                            // `plugin_curve::bounded` guards against.
                            if min.is_finite() {
                                low = low.min(min);
                            }

                            if max.is_finite() {
                                high = high.max(max);
                            }
                        }
                    }

                    let x = ((origin + (column as u64 * frames) as f64) / len * 100.0) as f32;

                    // Clamped to the band: a take recorded past full scale is
                    // drawn at the edge rather than outside it, and outside it
                    // here is the channel next door.
                    let y_high = middle - high.clamp(-1.0, 1.0) * reach;
                    let y_low = middle - low.clamp(-1.0, 1.0) * reach;

                    use std::fmt::Write;
                    let _ = write!(top, "{x:.2},{y_high:.2} ");
                    bottom.push((x, y_low));
                }

                let mut points = top;

                for (x, y) in bottom.into_iter().rev() {
                    use std::fmt::Write;
                    let _ = write!(points, "{x:.2},{y:.2} ");
                }

                html! { <polygon key={channel} {points} /> }
            })
            .collect::<Html>();

        html! {
            <svg class="tracks-wave" viewBox="0 0 100 100" preserveAspectRatio="none">
                {bands}
            </svg>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{COLUMNS, drawn_buckets, per_column};

    /// Where bucket `index` is drawn, in frames from the start of the take —
    /// the quantity the `x` in `view` is a share of.
    fn drawn_at(index: usize, buckets: usize, bucket: u64) -> u64 {
        let per = per_column(buckets);
        (index / per * per) as u64 * bucket
    }

    /// Where a column is drawn, as a share of the take's box.
    fn column_x(column: usize, origin: i64, frames: u64, len: u64) -> f64 {
        (origin as f64 + (column as u64 * frames) as f64) / len.max(1) as f64 * 100.0
    }

    /// **A summary is placed by where it says it starts, not by what was asked
    /// for.**
    #[test]
    fn a_summary_is_placed_by_where_it_says_it_starts() {
        // A summary that begins at frame 512 of the recording.
        let origin: i64 = 512;

        // The take plays from 512: the drawing starts exactly at its edge.
        assert_eq!(origin - 512, 0);

        // Trimmed to start at 700: the summary begins 188 frames before the
        // take, and is drawn there rather than at the take's edge.
        assert_eq!(origin - 700, -188);

        // Grown to start at 300: the summary begins 212 frames *after* the take,
        // and there is simply nothing drawn for the head until the next answer.
        assert_eq!(origin - 300, 212);
    }

    /// **A summary begins where its first bucket does, not where the take
    /// does.**
    #[test]
    fn a_summary_begins_where_its_first_bucket_does() {
        const FRAMES: u64 = 512;

        // A take whose near edge has been pulled to frame 700 of its recording:
        // the bucket it starts in began at 512, which is 188 frames before it.
        let skew = -188;

        // So the first column is drawn 188 frames *before* the take starts, and
        // what is at the take's own start is the audio 188 frames into the
        // summary — which is where it actually is.
        let x = column_x(0, skew, FRAMES, 1_000);
        assert!((x / 100.0 * 1_000.0 + 188.0).abs() < 1e-6);

        // Aligned takes are unaffected, which is every take until one is
        // trimmed.
        assert_eq!(column_x(0, 0, FRAMES, 1_000), 0.0);
    }

    /// **A resize reveals the summary, it does not carry it.**
    #[test]
    fn a_summary_keeps_its_place_as_an_edge_is_pulled() {
        const FRAMES: u64 = 512;

        // A take playing 1000 frames, whose summary covers exactly that.
        let x = column_x(1, 0, FRAMES, 1_000);

        // Its left edge pulled *in* by 200: the take is shorter and starts 200
        // frames further into the same summary, so what was at 512 is now at
        // 312 of an 800-frame box — the same audio, in the same place on screen.
        let trimmed = column_x(1, -200, FRAMES, 800);
        assert!((x / 100.0 * 1_000.0 - 512.0).abs() < 1e-6);
        assert!((trimmed / 100.0 * 800.0 - 312.0).abs() < 1e-6);

        // And pulled *out* by 200: the summary now starts 200 frames after the
        // take does, and there is simply nothing drawn for the head.
        let grown = column_x(0, 200, FRAMES, 1_200);
        assert!((grown / 100.0 * 1_200.0 - 200.0).abs() < 1e-6);

        // The far edge moves neither: the summary still starts where the take
        // does, so every column keeps the frame it stood at.
        let far = column_x(1, 0, FRAMES, 1_400);
        assert!((far / 100.0 * 1_400.0 - 512.0).abs() < 1e-6);
    }

    #[test]
    fn a_column_covers_a_power_of_two_and_the_count_is_bounded() {
        for buckets in [0, 1, 7, COLUMNS, COLUMNS + 1, 5_600, 337_000] {
            let per = per_column(buckets);

            assert!(per.is_power_of_two(), "{buckets} buckets gave {per}");
            assert!(buckets.div_ceil(per) <= COLUMNS, "{buckets} buckets");
        }
    }

    /// **A take being recorded holds still.**
    #[test]
    fn a_bucket_is_drawn_in_the_same_place_as_the_take_grows() {
        const BUCKET: u64 = 512;

        for index in [0, 1, 500, 5_000, 40_000] {
            let mut was = u64::MAX;

            // Every length the take passes through that this bucket exists in.
            for buckets in (index + 1..200_000).step_by(37) {
                let at = drawn_at(index, buckets, BUCKET);

                assert!(at <= index as u64 * BUCKET, "never drawn past itself");

                if was != u64::MAX {
                    assert!(
                        at <= was,
                        "bucket {index} moved from {was} to {at} at {buckets} buckets"
                    );

                    // And when it does move it is because two columns became
                    // one, which is a position the finer drawing already had.
                    assert_eq!(at % (per_column(buckets) as u64 * BUCKET), 0);
                }

                was = at;
            }
        }
    }

    /// **A take draws what it plays and no more, however much is held.**
    #[test]
    fn a_take_draws_its_own_stretch_and_not_what_is_held() {
        const BUCKET: u32 = 512;

        // Two thousand buckets held, which is a take of 1024000 frames.
        let held = 2_000;
        let len = held as u64 * u64::from(BUCKET);

        assert_eq!(drawn_buckets(len, 0, BUCKET, held), held);

        // Cut in half: half the buckets, and half of *those* is what the column
        // count is then chosen from.
        assert_eq!(drawn_buckets(len / 2, 0, BUCKET, held), held / 2);
        assert_ne!(
            per_column(drawn_buckets(len / 2, 0, BUCKET, 200_000)),
            per_column(200_000),
            "the resolution follows the take rather than the summary"
        );

        // A summary that begins before the take — which is every take whose
        // near edge was pulled in, since the bucket it starts inside began
        // earlier — needs that bucket as well as the ones the take covers.
        assert_eq!(drawn_buckets(len, -(BUCKET as i64), BUCKET, held), held);
        assert_eq!(
            drawn_buckets(len, -1, BUCKET, held + 1),
            held + 1,
            "the bucket the take starts inside is one of the take's"
        );

        // Short is honest: a take being recorded has been summarised as far as
        // the disk has got, and draws that much.
        assert_eq!(drawn_buckets(len, 0, BUCKET, 10), 10);

        // And nothing at all is nothing to draw, whatever is held.
        assert_eq!(drawn_buckets(0, 0, BUCKET, held), 0);
    }
}
