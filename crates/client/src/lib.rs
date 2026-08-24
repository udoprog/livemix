//! A PipeWire client: the connection, the client node it stands up, and the
//! shared memory a cycle's buffers live in.
//!
//! **Empty on anything that is not Linux, and that is the honest answer rather
//! than a gap.** Unlike `protocol`, which is the wire *format* and describes the
//! same messages on every machine, everything here is the connection itself — a
//! unix socket, file descriptors passed over it, and `mmap` on what they name.
//! There is no PipeWire daemon on a Windows machine to hold any of that against.
//!
//! It is gated at the crate root rather than left to fail, so that
//! `cargo check --workspace` means the same thing everywhere and the one
//! dependent (`livemix`, whose PipeWire backend is gated the same way) is not
//! reaching for something that only sometimes compiles.
#![cfg(target_os = "linux")]
#![no_std]
// TODO: REMOVE THIS ONCE THE CRATE IS READY
#![allow(unused)]
#![allow(clippy::enum_variant_names)]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

mod client;
use self::client::Client;

mod stream;
pub use self::stream::Stream;

pub mod memory;
use self::memory::{Memory, Region};

mod buffer;
use self::buffer::Buffers;

mod client_node;
pub use self::client_node::{ClientNode, ClientNodeId, ClientNodes, Clock};

mod direction;
pub use self::direction::Direction;

mod graph;
pub use self::graph::{GraphConnection, GraphLinkObjectId, GraphNode, GraphPort};

mod ports;
pub use self::ports::{
    Handover, MixId, Mixes, Port, PortId, PortInputBuffer, PortMix, PortOutputBuffer, PortParam,
    Ports,
};

mod activation;
pub use self::activation::PeerActivation;

pub mod events;
pub mod ptr;
pub mod utils;

mod stats;
pub use self::stats::Stats;

mod parameters;
pub use self::parameters::Parameters;

mod settings;
pub use self::settings::GraphSettings;

mod id;
pub use self::id::{GlobalId, LocalId};
