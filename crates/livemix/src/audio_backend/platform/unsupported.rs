use anyhow::{Result, bail};

use crate::{SharedClient, Wake};

/// A mixer for a target with no audio stack livemix knows how to speak to.
///
/// **It refuses at construction rather than running silently.** A backend that
/// started and then processed nothing would leave a desk that looks live —
/// faders move, meters sit at zero, and nothing ever says why. Failing here is
/// reported once, at the point the thread was asked for, and `--without-audio`
/// is the switch for a run that is *meant* to have no mixer.
pub(crate) struct AudioBackend<'a> {
    _shutdown: &'a Wake,
    _notify: &'a Wake,
    _client: &'a SharedClient,
}

impl<'a> AudioBackend<'a> {
    pub(crate) fn new(
        _: &'a Wake,
        _: &'a Wake,
        _: &'a SharedClient,
        _: Option<String>,
    ) -> Result<Self> {
        bail!("No audio backend is available for this platform");
    }

    pub(crate) fn run(&mut self) -> Result<()> {
        bail!("No audio backend is available for this platform");
    }
}
