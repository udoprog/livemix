//! A take's waveform, drawn from its peak summary.

use std::ops::Range;
use std::rc::Rc;

use yew::prelude::*;

use crate::state::Peaks;

/// The maximum columns across the viewport, excluding edge neighbours.
const COLUMNS: u64 = 4096;

/// A power-of-two bucket stride chosen by zoom, independent of cached length.
fn per_column(span: u64, bucket: u32) -> u64 {
    let buckets = span.div_ceil(u64::from(bucket.max(1)));
    let mut per = 1;
    while buckets.div_ceil(per) > COLUMNS {
        per *= 2;
    }
    per
}

/// Recording-frame grid and the cached buckets intersecting the played range.
struct Grid {
    groups: Range<u64>,
    frames: u64,
    buckets: Range<usize>,
}

impl Grid {
    fn new(peaks: &Peaks, offset: u64, len: u64, visible: &Range<u64>, span: u64) -> Self {
        let bucket = u64::from(peaks.bucket.max(1));
        let frames = bucket * per_column(span, peaks.bucket);
        let end = offset.saturating_add(len);
        let first = offset.saturating_sub(peaks.origin) / bucket;
        let last = end.saturating_sub(peaks.origin).div_ceil(bucket);
        let buckets = first.min(peaks.len() as u64) as usize..last.min(peaks.len() as u64) as usize;
        let near = visible.start.max(offset).max(peaks.origin);
        let far = visible
            .end
            .min(end)
            .min(peaks.origin.saturating_add(peaks.len() as u64 * bucket));

        // Keep a neighbouring vertex on each side for polygon interpolation.
        // Groups stay on the recording's grid when a ranged cache starts later.
        let groups = if near < far && !buckets.is_empty() {
            let first = (near / frames).saturating_sub(1).max(peaks.origin / frames);
            let last = far.div_ceil(frames).saturating_add(1).min(
                peaks
                    .origin
                    .saturating_add(buckets.end as u64 * bucket)
                    .div_ceil(frames),
            );
            first..last
        } else {
            0..0
        };
        Self {
            groups,
            frames,
            buckets,
        }
    }

    /// Absolute frame position and envelope, shared by SVG rendering and tests.
    fn channel(&self, peaks: &Peaks, channel: usize) -> Vec<(u64, f32, f32)> {
        let bucket = u64::from(peaks.bucket.max(1));
        self.groups
            .clone()
            .filter_map(|group| {
                let frame = group * self.frames;
                let first = frame.saturating_sub(peaks.origin).div_ceil(bucket) as usize;
                let last = frame
                    .saturating_add(self.frames)
                    .saturating_sub(peaks.origin)
                    .div_ceil(bucket) as usize;
                let from = first.max(self.buckets.start);
                let to = last.min(self.buckets.end);
                if from >= to {
                    return None;
                }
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
                Some((frame, low, high))
            })
            .collect()
    }
}

pub(crate) struct Waveform;

#[derive(Properties)]
pub(crate) struct WaveformProps {
    pub(crate) peaks: Option<Rc<Peaks>>,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    /// Visible recording frames; span is the whole viewport width in frames.
    pub(crate) visible: Range<u64>,
    pub(crate) span: u64,
}

impl PartialEq for WaveformProps {
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len
            || self.offset != other.offset
            || self.visible != other.visible
            || self.span != other.span
        {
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

    // Struct components receive props on every parent render. Compare the cache
    // by identity so unchanged meter updates do not rebuild waveform geometry.
    fn changed(&mut self, ctx: &Context<Self>, old: &Self::Properties) -> bool {
        ctx.props() != old
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let props = ctx.props();
        let Some(peaks) = props.peaks.as_deref().filter(|p| !p.is_empty()) else {
            return html! {
                <svg class="tracks-wave" viewBox="0 0 100 100" preserveAspectRatio="none">
                    <rect x="0" y="45" width="100" height="10" />
                </svg>
            };
        };
        let grid = Grid::new(peaks, props.offset, props.len, &props.visible, props.span);
        let band = 100.0 / peaks.channels() as f32;
        let bands = (0..peaks.channels())
            .map(|channel| {
                let columns = grid.channel(peaks, channel);
                let middle = band * (channel as f32 + 0.5);
                let reach = band * 0.5;
                let mut points = String::new();

                // Integer recording frames avoid percentage rounding as a take grows.
                for &(frame, _, high) in &columns {
                    use std::fmt::Write;
                    let y = middle - high.clamp(-1.0, 1.0) * reach;
                    let _ = write!(points, "{frame},{y:.2} ");
                }
                for &(frame, low, _) in columns.iter().rev() {
                    use std::fmt::Write;
                    let y = middle - low.clamp(-1.0, 1.0) * reach;
                    let _ = write!(points, "{frame},{y:.2} ");
                }
                html! { <polygon key={channel} {points} /> }
            })
            .collect::<Html>();
        html! {
            <svg class="tracks-wave"
                data-peak-count={peaks.len().to_string()}
                data-peak-bucket={peaks.bucket.to_string()}
                viewBox={format!("{} 0 {} 100", props.offset, props.len.max(1))}
                preserveAspectRatio="none">
                {bands}
            </svg>
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peaks(count: usize, origin: u64) -> Peaks {
        Peaks {
            bucket: 512,
            channels: 1,
            origin,
            first: (origin / 512) as usize,
            min: vec![-0.1; count],
            max: vec![0.1; count],
        }
    }

    #[test]
    fn appending_across_stride_thresholds_preserves_transient_position_and_envelope() {
        for count in [4096, 8192] {
            let mut peaks = peaks(count, 0);
            peaks.min[101] = -0.75;
            peaks.max[101] = 1.0;
            let visible = 0..2048 * 512;
            let draw = |p: &Peaks| {
                Grid::new(p, 0, p.len() as u64 * 512, &visible, visible.end).channel(p, 0)
            };
            let before = draw(&peaks);
            assert_eq!(
                before.iter().find(|p| p.2 == 1.0),
                Some(&(101 * 512, -0.75, 1.0))
            );
            for appended in [1, 37, 4096] {
                let len = peaks.len();
                assert!(peaks.absorb(
                    len,
                    512,
                    1,
                    len as u64 * 512,
                    &vec![-0.1; appended],
                    &vec![0.1; appended]
                ));
                assert_eq!(
                    draw(&peaks),
                    before,
                    "cache growth from {count} changed visible geometry"
                );
                assert_eq!(peaks.channel_column(101, 0), Some((-0.75, 1.0)));
            }
        }
    }

    #[test]
    fn groups_use_recording_frames_when_the_cache_start_changes() {
        let mut whole = peaks(40_000, 0);
        whole.max[10_103] = 1.0;
        let visible = 10_000 * 512..20_000 * 512;
        let span = visible.end - visible.start;
        let draw =
            |p: &Peaks| Grid::new(p, 9000 * 512 + 188, 20_000 * 512, &visible, span).channel(p, 0);
        let before = draw(&whole);
        assert_eq!(
            before.iter().find(|p| p.2 == 1.0).map(|p| p.0),
            Some(10_100 * 512)
        );
        let mut ranged = peaks(0, 9001 * 512);
        ranged.min = whole.min[9001..].to_vec();
        ranged.max = whole.max[9001..].to_vec();
        assert_eq!(draw(&ranged), before);
    }

    #[test]
    fn rendering_is_bounded_by_the_view_and_clipped_to_the_played_range() {
        let peaks = peaks(100_000, 0);
        for span in [1, 512, 4096 * 512, 8193 * 512, 30_000 * 512] {
            let visible = 5000 * 512 + 188..5000 * 512 + 188 + span;
            let grid = Grid::new(&peaks, 0, 100_000 * 512, &visible, span);
            assert!(grid.channel(&peaks, 0).len() <= COLUMNS as usize + 3);
            assert!(per_column(span, 512).is_power_of_two());
        }
        let visible = 0..10_000 * 512;
        let grid = Grid::new(&peaks, 100 * 512 + 188, 10 * 512, &visible, 2048 * 512);
        let columns = grid.channel(&peaks, 0);
        assert_eq!(columns.first().unwrap().0, 100 * 512);
        assert_eq!(columns.last().unwrap().0, 110 * 512);
        assert!(
            Grid::new(&peaks, 0, 0, &visible, visible.end)
                .channel(&peaks, 0)
                .is_empty()
        );
        assert!(
            Grid::new(&peaks, 0, 512, &(1024..2048), 1024)
                .channel(&peaks, 0)
                .is_empty()
        );
    }

    #[test]
    fn trimming_or_extending_a_take_does_not_move_its_interior_geometry() {
        let peaks = peaks(2048, 512);
        let visible = 400 * 512..500 * 512;
        let draw =
            |offset, len| Grid::new(&peaks, offset, len, &visible, 1024 * 512).channel(&peaks, 0);
        let before = draw(0, 2049 * 512);
        for (offset, len) in [(188, 2000 * 512), (512, 1800 * 512), (0, 3000 * 512)] {
            assert_eq!(draw(offset, len), before);
        }
    }
}
