use musli::{Decode, Encode};
use musli_web::api;

/// Set the volume of a port.
#[derive(Encode, Decode)]
pub struct SetVolumeRequest {
    /// The port to set the volume for.
    pub port_id: u32,
    /// The gain to set.
    pub volume: f32,
}

/// Empty response after a volume change has been processed.
#[derive(Encode, Decode)]
pub struct Empty;

/// Message sent when initialy connecting to the server, sending over the state
/// to the client.
#[derive(Encode, Decode)]
pub struct InitializeBody<'de> {
    /// The name of the server.
    pub name: &'de str,
}

api::define! {
    endpoint SetVolume {
        request = SetVolumeRequest;
        response<'de> = Empty;
    }

    broadcast Initialize {
        body<'de> = InitializeBody<'de>;
    }
}
