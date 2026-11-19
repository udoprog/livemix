//! A bounded ring per backend cursor, filled only by the track IO worker.
//! Plays both takes still recording and finished ones, so a load never waits
//! on the whole file.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use anyhow::{Context, Result, ensure};
use parking_lot::Mutex;

use super::{Frames, Player, ReadResult, Source};
use crate::tracks::file::incremental::Reader;
use crate::tracks::{Consumer, Files, Producer, Ring, file, flac, wav};

#[cfg(test)]
mod tests;

pub(crate) struct Buffered {
    files: Files,
    path: PathBuf,
    /// `None` for a finished take, which is read to its latched final length.
    recording: Option<api::RecordingId>,
    rate: u32,
    channels: usize,
    frames: AtomicU64,
    workers: Mutex<Vec<Worker>>,
}

impl Buffered {
    /// Called on a blocking worker, with recording metadata already copied.
    pub(crate) fn load(
        files: Files,
        path: PathBuf,
        recording: api::RecordingId,
        rate: u32,
        channels: u8,
        frames: u64,
        insertion: api::Insertion,
    ) -> Result<Arc<Player>> {
        let mut reader = Stream::open(&files, &path, true)?;
        reader.read_available(&mut [], true)?;
        if let Some(spec) = reader.spec() {
            ensure!(
                spec.sample_rate == rate && spec.channels == u16::from(channels),
                "Recording metadata disagrees with WAV format"
            );
        }
        let player = Self::player(
            files,
            path,
            Some(recording),
            rate,
            channels,
            frames,
            insertion,
        )?;
        // Monitoring starts just behind the last published recording head.
        // Restart remains an explicit request to hear the take from zero.
        player.position.store(
            frames.saturating_sub(u64::from(rate) / 4),
            Ordering::Release,
        );
        Ok(player)
    }

    /// A finished take, on a blocking worker. Only the header is read here;
    /// the audio streams through each cursor's ring.
    pub(crate) fn completed(
        files: Files,
        path: PathBuf,
        insertion: api::Insertion,
    ) -> Result<Arc<Player>> {
        let mut reader = Stream::open(&files, &path, false)?;
        reader.read_available(&mut [], false)?;
        let spec = reader.spec().context("WAV header is unavailable")?;
        let channels = u8::try_from(spec.channels)
            .ok()
            .filter(|&channels| (1..=api::MAX_CHANNELS).contains(&usize::from(channels)))
            .context("unsupported player channel count")?;
        let frames = reader
            .final_frames()
            .context("completed WAV has no final length")?;
        Self::player(
            files,
            path,
            None,
            spec.sample_rate,
            channels,
            frames,
            insertion,
        )
    }

    fn player(
        files: Files,
        path: PathBuf,
        recording: Option<api::RecordingId>,
        rate: u32,
        channels: u8,
        frames: u64,
        insertion: api::Insertion,
    ) -> Result<Arc<Player>> {
        let source = Arc::new(Self {
            files,
            path: path.clone(),
            recording,
            rate,
            channels: usize::from(channels),
            frames: AtomicU64::new(frames),
            workers: Mutex::new(Vec::new()),
        });
        Player::new(
            path.display().to_string(),
            rate,
            channels,
            frames,
            source,
            insertion,
        )
    }
}

impl Source for Buffered {
    fn open(&self, position: u64) -> Box<dyn Frames> {
        let (producer, consumer) = Ring::with_seconds(self.rate, self.channels, 1);
        let control = Arc::new(Control::default());
        self.workers.lock().push(Worker {
            control: Arc::downgrade(&control),
            producer,
            reader: None,
            position,
            generation: 0,
            failed: false,
            block: vec![0.0; crate::MAX_BLOCK_FRAMES * self.channels],
        });
        Box::new(Cursor {
            control,
            consumer,
            channels: self.channels,
            position,
            generation: 0,
            seeking: false,
        })
    }

    fn frames(&self) -> Option<u64> {
        Some(self.frames.load(Ordering::Acquire))
    }

    fn poll(&self, active: &HashSet<api::RecordingId>) {
        let recording = self.recording.is_some_and(|id| active.contains(&id));
        self.workers.lock().retain_mut(|worker| {
            let Some(control) = worker.control.upgrade() else {
                return false;
            };
            if !worker.failed
                && let Err(error) = worker.fill(self, &control, recording)
            {
                tracing::warn!(path = %self.path.display(), ?error, "Could not read take player");
                worker.failed = true;
                control.failed.store(true, Ordering::Release);
            }
            true
        });
    }
}

struct Control {
    failed: AtomicBool,
    requested: AtomicU64,
    generation: AtomicU64,
    acknowledged: AtomicU64,
    ready: AtomicU64,
    /// u64::MAX means the authoritative recorder has not supplied EOF yet.
    end: AtomicU64,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            failed: AtomicBool::new(false),
            requested: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            acknowledged: AtomicU64::new(0),
            ready: AtomicU64::new(0),
            end: AtomicU64::new(u64::MAX),
        }
    }
}

struct Cursor {
    control: Arc<Control>,
    consumer: Consumer,
    channels: usize,
    position: u64,
    generation: u64,
    seeking: bool,
}

impl Frames for Cursor {
    fn read(&mut self, position: u64, out: &mut [f32]) -> ReadResult {
        if self.control.failed.load(Ordering::Acquire) {
            return ReadResult {
                frames: 0,
                finished: true,
            };
        }
        if position != self.position {
            self.position = position;
            self.generation = self.generation.wrapping_add(1);
            self.control.requested.store(position, Ordering::Relaxed);
            self.control
                .generation
                .store(self.generation, Ordering::Release);
            self.seeking = true;
        }
        if self.seeking {
            if self.control.acknowledged.load(Ordering::Acquire) != self.generation {
                return ReadResult {
                    frames: 0,
                    finished: false,
                };
            }
            // The producer has stopped. Clear old samples before allowing it
            // to write at the requested position, including a second rapid seek.
            self.consumer.clear();
            self.control.ready.store(self.generation, Ordering::Release);
            self.seeking = false;
        }
        let count = self.consumer.available().min(out.len()) / self.channels * self.channels;
        self.consumer.read(&mut out[..count]);
        self.position += (count / self.channels) as u64;
        ReadResult {
            frames: count / self.channels,
            finished: self.position >= self.control.end.load(Ordering::Acquire),
        }
    }
}

struct Worker {
    control: Weak<Control>,
    producer: Producer,
    reader: Option<Stream>,
    position: u64,
    generation: u64,
    failed: bool,
    block: Vec<f32>,
}

impl Worker {
    fn fill(&mut self, source: &Buffered, control: &Control, recording: bool) -> Result<()> {
        let generation = control.generation.load(Ordering::Acquire);
        if generation != self.generation {
            self.generation = generation;
            self.position = control.requested.load(Ordering::Relaxed);
            if let Some(reader) = &mut self.reader {
                reader.seek(self.position)?;
            }
            control.end.store(u64::MAX, Ordering::Release);
            control.acknowledged.store(generation, Ordering::Release);
        }
        if control.ready.load(Ordering::Acquire) != generation {
            return Ok(());
        }
        if control.end.load(Ordering::Acquire) != u64::MAX {
            return Ok(());
        }
        if self.reader.is_none() {
            let mut reader = Stream::open(&source.files, &source.path, source.recording.is_some())?;
            reader.seek(self.position)?;
            self.reader = Some(reader);
        }
        let Some(reader) = &mut self.reader else {
            return Ok(());
        };
        // Bound a pass even if the consumer is running as fast as the producer.
        let mut remaining = self.producer.free() / source.channels;
        while remaining > 0 {
            let count = remaining.min(self.block.len() / source.channels) * source.channels;
            let read = reader.read_available(&mut self.block[..count], recording)?;
            if let Some(spec) = reader.spec() {
                ensure!(
                    spec.sample_rate == source.rate
                        && usize::from(spec.channels) == source.channels,
                    "Recording metadata disagrees with WAV format"
                );
            }
            let count = read.frames * source.channels;
            for sample in &mut self.block[..count] {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            ensure!(
                self.producer.write_interleaved(&self.block[..count]),
                "Take player buffer is full"
            );
            self.position += read.frames as u64;
            source.frames.fetch_max(self.position, Ordering::Release);
            remaining -= read.frames;
            if read.finished {
                control.end.store(self.position, Ordering::Release);
            }
            if read.frames == 0 || read.finished {
                break;
            }
        }
        Ok(())
    }
}

/// A take as the worker reads it: a WAV through the incremental reader, which
/// also follows one still being recorded, a FLAC still being recorded, or a
/// finished FLAC.
#[allow(clippy::large_enum_variant)] // each is built once and moved, not stored in bulk
enum Stream {
    Wav(Reader),
    Growing(flac::Growing),
    Flac(flac::Reader),
}

impl Stream {
    fn open(files: &Files, path: &std::path::Path, recording: bool) -> Result<Self> {
        if !file::is_flac(path) {
            return Ok(Self::Wav(Reader::open(files.storage(), path)?));
        }

        if recording {
            return Ok(Self::Growing(flac::Growing::open(files.storage(), path)?));
        }

        let handle = files
            .storage()
            .open(path)
            .with_context(|| format!("Opening {}", path.display()))?;
        let reader = flac::Reader::new(handle).context("FLAC header is unavailable")?;
        Ok(Self::Flac(reader))
    }

    fn spec(&self) -> Option<wav::WavSpec> {
        match self {
            Self::Wav(reader) => reader.spec(),
            Self::Growing(reader) => reader.spec(),
            Self::Flac(reader) => Some(reader.spec()),
        }
    }

    fn final_frames(&self) -> Option<u64> {
        match self {
            Self::Wav(reader) => reader.final_frames(),
            Self::Growing(reader) => reader.final_frames(),
            Self::Flac(reader) => Some(reader.duration()),
        }
    }

    fn seek(&mut self, frame: u64) -> Result<()> {
        match self {
            Self::Wav(reader) => {
                reader.seek(frame);
                Ok(())
            }
            Self::Growing(reader) => {
                reader.seek(frame);
                Ok(())
            }
            Self::Flac(reader) => reader.seek(frame),
        }
    }

    /// A finished FLAC is never recording, so `recording` does not apply.
    fn read_available(&mut self, out: &mut [f32], recording: bool) -> Result<ReadResult> {
        match self {
            Self::Wav(reader) => reader.read_available(out, recording),
            Self::Growing(reader) => reader.read_available(out, recording),
            Self::Flac(reader) => {
                let width = usize::from(reader.spec().channels.max(1));
                let whole = out.len() / width * width;
                let read = reader.read(&mut out[..whole])?;
                Ok(ReadResult {
                    frames: read / width,
                    finished: reader.finished(),
                })
            }
        }
    }
}
