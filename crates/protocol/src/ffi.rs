use core::ffi::CStr;
use core::ffi::c_char;
use core::fmt;

use crate::consts;
use crate::flags;
use crate::flags::ActivationFlags;

/** the maximum number of segments visible in the future */
const IO_POSITION_MAX_SEGMENTS: usize = 8;

pod::macros::flags! {
    /// Describes `SPA_IO_VIDEO_SIZE_FLAG_*`
    #[examples = [VALID]]
    #[not_set = []]
    #[module = protocol::ffi]
    pub struct IoVideoSizeFlags(u32) {
        NONE;
        /// The value of the struct is valid.
        VALID = 1 << 0;
    }


    /// Describes `SPA_IO_SEGMENT_BAR_FLAG_*`
    #[examples = [VALID]]
    #[not_set = []]
    #[module = protocol::ffi]
    pub struct IoSegmentBarFlags(u32) {
        NONE;
        /// The value of the struct is valid.
        VALID = 1 << 0;
    }

    /// Describes `SPA_IO_SEGMENT_FLAG_*`
    #[examples = [LOOPING]]
    #[not_set = [NO_POSITION]]
    #[module = protocol::ffi]
    pub struct IoSegmentFlags(u32) {
        NONE;
        /// after the duration, the segment repeats.
        LOOPING = 1 << 0;
        /// position is invalid. The position can be invalid after a seek, for
        /// example, when the exact mapping of the extra segment info (bar,
        /// video, ...) to position has not been determined yet.
        NO_POSITION = 1 << 1;
    }

    /// Describes `SPA_IO_SEGMENT_VIDEO_FLAG_*`
    #[examples = [VALID]]
    #[not_set = [DROP_FRAME]]
    #[module = protocol::ffi]
    pub struct IoSegmentVideoFlags(u32) {
        NONE;
        VALID = 1 << 0;
        DROP_FRAME = 1 << 1;
        PULL_DOWN = 1 << 2;
        INTERLACED = 1 << 3;
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
#[repr(transparent)]
struct Pad<T>(T);

impl<T> fmt::Debug for Pad<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pad")
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct ActivationState {
    pub status: flags::Status,
    pub required: u32,
    pub pending: u32,
}

/// The position information adds extra meaning to the raw clock times.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct IoPosition {
    pub clock: IoClock,
    pub video: IoVideoSize,
    pub offset: i64,
    pub state: u32,
    pub n_segments: u32,
    pub segments: [IoSegment; IO_POSITION_MAX_SEGMENTS],
}

/// This is the equivalent of `struct spa_io_video_size`.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IoVideoSize {
    pub flags: IoVideoSizeFlags,
    pub stride: u32,
    pub size: Rectangle,
    pub framerate: Fraction,
    _pad: Pad<[u32; 4]>,
}

/// A segment converts a running time to a segment (stream) position.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct IoSegment {
    pub version: u32,
    pub flags: IoSegmentFlags,
    pub start: u64,
    pub duration: u64,
    pub rate: f64,
    pub position: u64,
    pub bar: IoSegmentBar,
    pub video: IoSegmentVideo,
}

/// Video frame segment.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IoSegmentVideo {
    pub flags: IoSegmentVideoFlags,
    pub offset: u32,
    pub framerate: Fraction,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
    pub frames: u32,
    pub field_count: u32,
    _pad: Pad<[u32; 11]>,
}

#[repr(C)]
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Fraction {
    pub num: u32,
    pub denom: u32,
}

impl fmt::Debug for Fraction {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} / {}", self.num, self.denom)
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Rectangle {
    pub width: u32,
    pub height: u32,
}

/// Bar and beat segment.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct IoSegmentBar {
    pub flags: IoSegmentBarFlags,
    pub offset: u32,
    pub signature_num: f32,
    pub signature_denom: f32,
    pub bpm: f64,
    pub beat: f64,
    _pad: Pad<[u32; 8]>,
}

/// This is the equivalent of `struct pw_node_activation`.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct NodeActivation {
    pub status: consts::Activation,
    pub header_bits: u32,
    pub state: [ActivationState; 2],
    pub signal_time: u64,
    pub awake_time: u64,
    pub finish_time: u64,
    pub prev_signal_time: u64,
    pub reposition: IoSegment,
    pub segment: IoSegment,
    pub segment_owner: [u32; 16],
    pub prev_awake_time: u64,
    pub prev_finish_time: u64,
    _pad: Pad<[u32; 7]>,
    pub client_version: u32,
    pub server_version: u32,
    pub active_driver_id: u32,
    pub driver_id: u32,
    pub flags: ActivationFlags,
    pub position: IoPosition,
    pub sync_timeout: u64,
    pub sync_left: u64,
    pub cpu_load: [f32; 3],
    pub xrun_count: u32,
    pub xrun_time: u64,
    pub xrun_delay: u64,
    pub max_delay: u64,
    pub command: u32,
    pub reposition_owner: u32,
}

#[test]
fn test_layout() {
    use core::mem;

    assert_eq!(mem::size_of::<NodeActivation>(), 2312);
    assert_eq!(mem::offset_of!(NodeActivation, client_version), 540);
}

#[derive(Copy, Clone, PartialEq)]
#[repr(transparent)]
pub struct ArrayCString<const N: usize>([c_char; N]);

impl<const N: usize> ArrayCString<N> {
    /// Get the C string as a CStr.
    pub fn as_c_str(&self) -> &CStr {
        unsafe { CStr::from_ptr(self.0.as_ptr()) }
    }
}

impl<const N: usize> fmt::Debug for ArrayCString<N> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_c_str().fmt(f)
    }
}

/// Absolute time reporting.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct IoClock {
    pub flags: flags::IoClockFlag,
    pub id: u32,
    pub name: ArrayCString<64>,
    pub nsec: u64,
    pub rate: Fraction,
    pub position: u64,
    pub duration: u64,
    pub delay: i64,
    pub rate_diff: f64,
    pub read_nsec: u64,
    pub target_rate: Fraction,
    pub target_duration: u64,
    pub target_seq: u32,
    pub cycle: u32,
    pub xrun: u64,
}

/// IO area to exchange buffers.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IoBuffers {
    pub status: flags::Status,
    pub buffer_id: i32,
}

/// Async IO area to exchange buffers across a cycle boundary.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct IoAsyncBuffers {
    pub buffers: [IoBuffers; 2],
}

/// Describes essential buffer header metadata such as flags and timestamps.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct MetaHeader {
    pub flags: flags::MetaHeaderFlags,
    pub offset: u32,
    pub pts: i64,
    pub dts_offset: i64,
    pub seq: u64,
}

/// Chunk of memory, can change for each buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chunk {
    pub offset: u32,
    pub size: u32,
    pub stride: i32,
    pub flags: flags::ChunkFlags,
}

#[cfg(feature = "test-pipewire-sys")]
#[test]
fn test_sizes() {
    use core::mem;

    assert_eq!(
        mem::size_of::<IoPosition>(),
        mem::size_of::<libspa_sys::spa_io_position>()
    );
    assert_eq!(
        mem::size_of::<IoClock>(),
        mem::size_of::<libspa_sys::spa_io_clock>()
    );
    assert_eq!(
        mem::align_of::<IoClock>(),
        mem::align_of::<libspa_sys::spa_io_clock>()
    );
}
