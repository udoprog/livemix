//! Well-known node identifiers used in the protocol.

/// The current version of the native protocol.
pub const VERSION: u32 = 3;

/// The fixed identifier for the core id.
pub const CORE_ID: u32 = 0;

/// The fixed identifier for the client id.
pub const CLIENT_ID: u32 = 1;

/// The current registry version.
pub const REGISTRY_VERSION: u32 = 3;

/// The type of interface factories.
pub const INTERFACE_FACTORY: &str = "PipeWire:Interface:Factory";

/// The type of interface client.
pub const INTERFACE_CLIENT: &str = "PipeWire:Interface:Client";

/// The type of interface node.
pub const INTERFACE_NODE: &str = "PipeWire:Interface:Node";

/// The type of interface port.
pub const INTERFACE_PORT: &str = "PipeWire:Interface:Port";

/// The type of interface link.
pub const INTERFACE_LINK: &str = "PipeWire:Interface:Link";

/// The type of interface metadata.
///
/// A metadata object is a keyed store the server keeps on behalf of every
/// client: the daemon's own graph settings live in the one named `settings`, and
/// that is how a client asks for a quantum rather than merely observing one.
pub const INTERFACE_METADATA: &str = "PipeWire:Interface:Metadata";

/// The version of the metadata interface this client speaks.
pub const METADATA_VERSION: u32 = 3;

/// The name of the metadata object holding the daemon's graph settings.
pub const METADATA_SETTINGS: &str = "settings";

pod::macros::consts! {
    /// The direction of a port.
    #[example = OUTPUT]
    #[module = protocol::consts]
    pub struct Direction(u32) {
        UNKNOWN;
        INPUT = 0;
        OUTPUT = 1;
    }

    /// Describes `PW_NODE_ACTIVATION_*`.
    ///
    /// See [`crate::ffi::NodeActivation`] for more information.
    ///
    /// Nodes start as `INACTIVE`, when they are ready to be scheduled, they add
    /// their fd to the loop and change status to FINISHED. When the node shuts
    /// down, the status is set back to `INACTIVE`.
    ///
    /// We have status changes (using compare-and-swap) from
    ///
    /// * `INACTIVE -> FINISHED` (node is added to loop and can be scheduled)
    /// * `* -> INACTIVE` (node can not be scheduled anymore)
    /// * `!INACTIVE -> NOT_TRIGGERED` (node is prepared by the driver)
    /// * `NOT_TRIGGERED -> TRIGGERED` (eventfd is written)
    /// * `TRIGGERED -> AWAKE` (eventfd is read, node starts processing)
    /// * AWAKE -> FINISHED (node completed processing and triggered the peers)
    #[example = NOT_TRIGGERED]
    #[module = protocol::consts]
    pub struct Activation(u32) {
        UNKNOWN;
        NOT_TRIGGERED = 0;
        TRIGGERED = 1;
        AWAKE = 2;
        FINISHED = 3;
        INACTIVE = 4;
    }
}
