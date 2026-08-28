//! Allocation-free exchange of spectrum frames from the sampler to each client.

use std::sync::atomic::{AtomicBool, Ordering};

use api::{Insertion, SampleTarget};
use parking_lot::Mutex;
use tokio::sync::Notify;

use super::shared::AtomicSpectrum;

/// Locates one target's magnitudes within a [`SpectraFrame`]'s flat data
/// buffer.
#[derive(Clone, Copy)]
pub(crate) struct SpectraHeader {
    pub(crate) target: SampleTarget,
    pub(crate) insertion: Insertion,
    offset: usize,
    len: usize,
    channels: usize,
    bands: usize,
}

/// A reusable frame of per-target spectrum magnitudes, stored as two flat
/// arrays rather than a nested list: a `headers` list of [`SpectraHeader`] and a
/// single contiguous `data` buffer that each header indexes into.
#[derive(Default)]
pub(crate) struct SpectraFrame {
    headers: Vec<SpectraHeader>,
    data: Vec<f32>,
}

impl SpectraFrame {
    /// Discard the current contents while keeping both buffers for reuse.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.headers.clear();
        self.data.clear();
    }

    /// Whether the frame currently holds no entries.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.headers.is_empty()
    }

    /// Iterate the frame's entries as `(target, channels, bands, values)`.
    #[inline]
    pub(crate) fn iter(
        &self,
    ) -> impl Iterator<Item = (SampleTarget, Insertion, usize, usize, &[f32])> {
        self.headers.iter().map(|h| {
            (
                h.target,
                h.insertion,
                h.channels,
                h.bands,
                self.data
                    .get(h.offset..h.offset.saturating_add(h.len))
                    .unwrap_or_default(),
            )
        })
    }

    /// Append `target`'s latest magnitudes, read from its shared cell onto the
    /// end of the contiguous data buffer.
    #[inline]
    pub(crate) fn push_cell(
        &mut self,
        target: SampleTarget,
        insertion: Insertion,
        cell: &AtomicSpectrum,
    ) {
        let offset = self.data.len();
        let (len, channels, bands) = cell.extend_into(&mut self.data);
        self.headers.push(SpectraHeader {
            target,
            insertion,
            offset,
            len,
            channels,
            bands,
        });
    }

    /// Overwrite this frame with a copy of `other` as two linear copies.
    #[inline]
    fn copy_from(&mut self, other: &SpectraFrame) {
        self.headers.clear();
        self.headers.extend_from_slice(&other.headers);
        self.data.clear();
        self.data.extend_from_slice(&other.data);
    }
}

/// A double-buffered, single-producer / single-consumer exchange of the latest
/// [`SpectraFrame`] for one client.
pub(crate) struct SpectraExchange {
    back: Mutex<SpectraFrame>,
    front: Mutex<SpectraFrame>,
    fresh: AtomicBool,
    notify: Notify,
}

impl Default for SpectraExchange {
    #[inline]
    fn default() -> Self {
        Self {
            back: Mutex::new(SpectraFrame::default()),
            front: Mutex::new(SpectraFrame::default()),
            fresh: AtomicBool::new(false),
            notify: Notify::new(),
        }
    }
}

impl SpectraExchange {
    /// Publish `source` as the latest frame for the consumer.
    pub(crate) fn publish(&self, source: &SpectraFrame) {
        let mut back = self.back.lock();
        back.copy_from(source);

        {
            let mut front = self.front.lock();
            core::mem::swap(&mut *back, &mut *front);
        }

        drop(back);
        self.fresh.store(true, Ordering::Release);
        self.notify.notify_one();
    }

    /// Wait until a fresh frame has been published.
    #[inline]
    pub(crate) async fn notified(&self) {
        self.notify.notified().await;
    }

    /// Take the latest published frame into `out`, returning whether a fresh
    /// frame was available.
    pub(crate) fn take(&self, out: &mut SpectraFrame) -> bool {
        if !self.fresh.swap(false, Ordering::Acquire) {
            return false;
        }

        let mut front = self.front.lock();
        core::mem::swap(&mut *front, out);
        true
    }
}

#[cfg(test)]
mod tests {
    use api::Insertion;
    use api::{PortId, SampleTarget};

    use super::{SpectraFrame, SpectraHeader};

    fn target(id: u64) -> SampleTarget {
        SampleTarget::Port {
            id: PortId::new(id),
        }
    }

    fn fill(frame: &mut SpectraFrame, entries: &[(SampleTarget, usize, &[f32])]) {
        frame.clear();

        for (target, channels, bins) in entries {
            let offset = frame.data.len();
            frame.data.extend_from_slice(bins);
            frame.headers.push(SpectraHeader {
                insertion: Insertion::PostFaderEffects,
                target: *target,
                offset,
                len: bins.len(),
                channels: *channels,
                bands: bins.len() / (*channels).max(1),
            });
        }
    }

    fn collect(frame: &SpectraFrame) -> Vec<(SampleTarget, usize, Vec<f32>)> {
        frame
            .iter()
            .map(|(t, _, channels, _, bins)| (t, channels, bins.to_vec()))
            .collect()
    }

    #[test]
    fn publish_take_roundtrip() {
        let exchange = super::SpectraExchange::default();
        let mut source = SpectraFrame::default();
        let mut out = SpectraFrame::default();

        assert!(!exchange.take(&mut out), "nothing published yet");

        fill(
            &mut source,
            &[(target(1), 2, &[1.0, 2.0]), (target(2), 1, &[3.0])],
        );
        exchange.publish(&source);

        assert!(exchange.take(&mut out));
        assert_eq!(
            collect(&out),
            vec![(target(1), 2, vec![1.0, 2.0]), (target(2), 1, vec![3.0])]
        );

        // Nothing fresh after taking.
        assert!(!exchange.take(&mut out));
    }

    #[test]
    fn latest_frame_wins() {
        let exchange = super::SpectraExchange::default();
        let mut source = SpectraFrame::default();
        let mut out = SpectraFrame::default();

        fill(&mut source, &[(target(1), 1, &[1.0])]);
        exchange.publish(&source);

        fill(&mut source, &[(target(9), 1, &[9.0])]);
        exchange.publish(&source);

        assert!(exchange.take(&mut out));
        assert_eq!(collect(&out), vec![(target(9), 1, vec![9.0])]);
    }

    #[test]
    fn reuses_buffers_across_frames() {
        let mut frame = SpectraFrame::default();

        fill(
            &mut frame,
            &[(target(1), 1, &[1.0, 2.0, 3.0]), (target(2), 1, &[4.0])],
        );
        let data_cap = frame.data.capacity();
        let data_ptr = frame.data.as_ptr();
        let headers_ptr = frame.headers.as_ptr();

        // A smaller frame reuses both flat buffers rather than reallocating.
        fill(&mut frame, &[(target(3), 1, &[5.0])]);
        assert_eq!(frame.headers.len(), 1);
        assert_eq!(frame.data.as_ptr(), data_ptr);
        assert_eq!(frame.data.capacity(), data_cap);
        assert_eq!(frame.headers.as_ptr(), headers_ptr);
    }
}
