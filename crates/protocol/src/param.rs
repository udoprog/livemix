//! Helper types for interacting with parameter objects.

use pod::{Id, Readable, Writable};

use crate::id;

/// A [`PARAM_IO`] object type.
#[derive(Readable, Writable)]
#[pod(object(type = id::ObjectType::PARAM_IO, id = id::Param::IO))]
pub struct Io {
    #[pod(property(key = id::ParamIo::ID))]
    pub ty: id::IoType,
    #[pod(property(key = id::ParamIo::SIZE))]
    pub size: usize,
}

/// A [`PARAM_META`] object type.
#[derive(Readable, Writable)]
#[pod(object(type = id::ObjectType::PARAM_META, id = id::Param::META))]
pub struct Meta {
    #[pod(property(key = id::ParamMeta::TYPE))]
    pub ty: id::Meta,
    #[pod(property(key = id::ParamMeta::SIZE))]
    pub size: usize,
}

/// A [`PARAM_LATENCY`] object type.
#[derive(Debug, Clone, Copy, PartialEq, Readable, Writable)]
#[pod(object(type = id::ObjectType::PARAM_LATENCY, id = id::Param::LATENCY))]
pub struct Latency {
    #[pod(property(key = id::ParamLatency::DIRECTION))]
    pub direction: Id<u32>,
    #[pod(property(key = id::ParamLatency::MIN_QUANTUM))]
    pub min_quantum: f32,
    #[pod(property(key = id::ParamLatency::MAX_QUANTUM))]
    pub max_quantum: f32,
    #[pod(property(key = id::ParamLatency::MIN_RATE))]
    pub min_rate: i32,
    #[pod(property(key = id::ParamLatency::MAX_RATE))]
    pub max_rate: i32,
    #[pod(property(key = id::ParamLatency::MIN_NS))]
    pub min_ns: i64,
    #[pod(property(key = id::ParamLatency::MAX_NS))]
    pub max_ns: i64,
}
