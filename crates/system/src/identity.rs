//! Who is running this process and on which machine, as a desktop names them.
//!
//! What it is for is the audio stack: a PipeWire client is expected to say
//! which user and host it runs as, and libpipewire would normally fill that in.
//! Both answers come from the system's user database and hostname, which may be
//! a file or a network service, so ask once, away from any realtime thread.

cfg_select! {
    unix => {
        #[path = "identity/unix.rs"]
        mod imp;
    }
    _ => {
        #[path = "identity/unsupported.rs"]
        mod imp;
    }
}

pub use self::imp::{host_name, user_name};
