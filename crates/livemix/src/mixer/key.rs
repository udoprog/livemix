//! Copies of the signals a keyed plugin detects from.

use api::{KeySource, MAX_CHANNELS};

use crate::audio_math as math;
use crate::plugins::Signal;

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

    /// Resolve every link into a copy of what it names.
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
            let delivery = link.channels.resolve(count, count);

            let (start, end) = source.source_ramp(link.insertion);

            scratch.begin(count, duration);

            for from in 0..count {
                let Some(block) = source.source_block(link.insertion, from) else {
                    continue;
                };

                for to in 0..count {
                    if !delivery.get(from, to) {
                        continue;
                    }

                    let Some(out) = scratch.channels.get_mut(to) else {
                        continue;
                    };

                    let len = out.len().min(block.len());
                    math::add_ramp(&mut out[..len], &block[..len], start, end);
                }
            }
        }
    }

    /// The most recent copy of one link, for a detector to read.
    #[inline]
    pub(crate) fn signal(&self, link: KeySource) -> Option<Signal<'_>> {
        if link.port.is_empty() {
            return None;
        }

        let index = self.wanted.iter().position(|l| *l == link)?;
        let scratch = self.scratch.get(index)?;

        Some(Signal::new(
            scratch.channels[..scratch.len].iter().map(|c| c.as_slice()),
        ))
    }
}
