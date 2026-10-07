//! Copies of the signals a keyed plugin detects from.

use api::{KeySource, MAX_CHANNELS};

use crate::audio_math as math;

use super::buffers::Scratch;
use super::port::InputPort;

/// The links something is keyed by, and the most recent copy of each.
#[derive(Default)]
pub(crate) struct Keys {
    wanted: Vec<KeySource>,
    scratch: Vec<Scratch>,
}

impl Keys {
    /// Whether anything at all is keyed, which is what lets the capture be
    /// skipped outright in the overwhelmingly common case.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Declare the complete set of links anything is keyed by. A key off an
    /// earlier plugin is its chain's to carry, so only strips are kept here.
    pub(crate) fn want(&mut self, links: impl IntoIterator<Item = KeySource>) {
        self.wanted.clear();

        for link in links {
            if link.port.is_empty() || self.wanted.contains(&link) {
                continue;
            }

            self.wanted.push(link);
        }

        while self.scratch.len() < self.wanted.len() {
            self.scratch.push(Scratch::preallocated());
        }
    }

    /// Copy what every link names, channel for channel. A link's map is read
    /// where it is heard, against the width of the plugin hearing it.
    pub(crate) fn capture(&mut self, inputs: &[InputPort], duration: usize) {
        for (index, link) in self.wanted.iter().enumerate() {
            let Some(scratch) = self.scratch.get_mut(index) else {
                continue;
            };

            let Some(source) = inputs.iter().find(|d| d.id == link.port && d.active) else {
                scratch.begin(1, duration);
                continue;
            };

            let count = source.audio_channels().min(MAX_CHANNELS);

            let (start, end) = source.source_ramp(link.insertion);

            scratch.begin(count, duration);

            for channel in 0..count {
                let (Some(block), Some(out)) = (
                    source.source_block(link.insertion, channel),
                    scratch.channels.get_mut(channel),
                ) else {
                    continue;
                };

                let len = out.len().min(block.len());
                math::add_ramp(&mut out[..len], &block[..len], start, end);
            }
        }
    }

    /// The most recent copy of one link, for a detector to read.
    #[inline]
    pub(crate) fn captured(&self, link: KeySource) -> Option<&Scratch> {
        if link.port.is_empty() {
            return None;
        }

        let index = self.wanted.iter().position(|l| *l == link)?;
        self.scratch.get(index)
    }
}
