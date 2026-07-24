//! Helper types for interacting with parameter objects.

use pod::{Id, Readable, Writable};

use crate::id;

/// A [`PARAM_IO`] object type.
///
/// [`PARAM_IO`]: id::ObjectType::PARAM_IO
#[derive(Readable, Writable)]
#[pod(object(type = id::ObjectType::PARAM_IO, id = id::Param::IO))]
pub struct Io {
    #[pod(property(key = id::ParamIo::ID))]
    pub ty: id::IoType,
    #[pod(property(key = id::ParamIo::SIZE))]
    pub size: usize,
}

/// A [`PARAM_META`] object type.
///
/// [`PARAM_META`]: id::ObjectType::PARAM_META
#[derive(Readable, Writable)]
#[pod(object(type = id::ObjectType::PARAM_META, id = id::Param::META))]
pub struct Meta {
    #[pod(property(key = id::ParamMeta::TYPE))]
    pub ty: id::Meta,
    #[pod(property(key = id::ParamMeta::SIZE))]
    pub size: usize,
}

/// A [`PARAM_LATENCY`] object type.
///
/// Reports the latency a port contributes, so PipeWire can accumulate it along
/// the graph. A node that never emits this is a hole in that accumulation: its
/// delay is real but invisible to everything downstream.
///
/// [`PARAM_LATENCY`]: id::ObjectType::PARAM_LATENCY
#[derive(Readable, Writable)]
#[pod(object(type = id::ObjectType::PARAM_LATENCY, id = id::Param::LATENCY))]
pub struct Latency {
    /// The direction the reported latency applies to, as a raw `spa_direction`
    /// (`0` input, `1` output).
    #[pod(property(key = id::ParamLatency::DIRECTION))]
    pub direction: Id<u32>,
    /// Minimum latency as a multiple of the graph quantum.
    #[pod(property(key = id::ParamLatency::MIN_QUANTUM))]
    pub min_quantum: f32,
    /// Maximum latency as a multiple of the graph quantum.
    #[pod(property(key = id::ParamLatency::MAX_QUANTUM))]
    pub max_quantum: f32,
    /// Minimum latency in samples at the graph rate.
    #[pod(property(key = id::ParamLatency::MIN_RATE))]
    pub min_rate: i32,
    /// Maximum latency in samples at the graph rate.
    #[pod(property(key = id::ParamLatency::MAX_RATE))]
    pub max_rate: i32,
    /// Minimum latency in nanoseconds.
    #[pod(property(key = id::ParamLatency::MIN_NS))]
    pub min_ns: i64,
    /// Maximum latency in nanoseconds.
    #[pod(property(key = id::ParamLatency::MAX_NS))]
    pub max_ns: i64,
}
