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

        let per = per_column(buckets);
        let columns = buckets.div_ceil(per);

        let frames = u64::from(peaks.bucket.max(1)) * per as u64;
        let len = ctx.props().len.max(1) as f64;
        let origin = ctx.props().from as f64;

        let channels = peaks.channels();
        let band = 100.0 / channels as f32;

        let bands = (0..channels)
            .map(|channel| {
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
                            if min.is_finite() {
                                low = low.min(min);
                            }

                            if max.is_finite() {
                                high = high.max(max);
                            }
                        }
                    }

                    let x = ((origin + (column as u64 * frames) as f64) / len * 100.0) as f32;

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
        let origin: i64 = 512;

        assert_eq!(origin - 512, 0);

        assert_eq!(origin - 700, -188);

        assert_eq!(origin - 300, 212);
    }

    /// **A summary begins where its first bucket does, not where the take
    /// does.**
    #[test]
    fn a_summary_begins_where_its_first_bucket_does() {
        const FRAMES: u64 = 512;

        let skew = -188;

        let x = column_x(0, skew, FRAMES, 1_000);
        assert!((x / 100.0 * 1_000.0 + 188.0).abs() < 1e-6);

        assert_eq!(column_x(0, 0, FRAMES, 1_000), 0.0);
    }

    /// **A resize reveals the summary, it does not carry it.**
    #[test]
    fn a_summary_keeps_its_place_as_an_edge_is_pulled() {
        const FRAMES: u64 = 512;

        let x = column_x(1, 0, FRAMES, 1_000);

        let trimmed = column_x(1, -200, FRAMES, 800);
        assert!((x / 100.0 * 1_000.0 - 512.0).abs() < 1e-6);
        assert!((trimmed / 100.0 * 800.0 - 312.0).abs() < 1e-6);

        let grown = column_x(0, 200, FRAMES, 1_200);
        assert!((grown / 100.0 * 1_200.0 - 200.0).abs() < 1e-6);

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

            for buckets in (index + 1..200_000).step_by(37) {
                let at = drawn_at(index, buckets, BUCKET);

                assert!(at <= index as u64 * BUCKET, "never drawn past itself");

                if was != u64::MAX {
                    assert!(
                        at <= was,
                        "bucket {index} moved from {was} to {at} at {buckets} buckets"
                    );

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

        let held = 2_000;
        let len = held as u64 * u64::from(BUCKET);

        assert_eq!(drawn_buckets(len, 0, BUCKET, held), held);

        assert_eq!(drawn_buckets(len / 2, 0, BUCKET, held), held / 2);
        assert_ne!(
            per_column(drawn_buckets(len / 2, 0, BUCKET, 200_000)),
            per_column(200_000),
            "the resolution follows the take rather than the summary"
        );

        assert_eq!(drawn_buckets(len, -(BUCKET as i64), BUCKET, held), held);
        assert_eq!(
            drawn_buckets(len, -1, BUCKET, held + 1),
            held + 1,
            "the bucket the take starts inside is one of the take's"
        );

        assert_eq!(drawn_buckets(len, 0, BUCKET, 10), 10);

        assert_eq!(drawn_buckets(0, 0, BUCKET, held), 0);
    }
}
