use super::super::*;

impl<'a> SharedState<'a> {
    /// How soloing listens.
    #[inline]
    pub(crate) fn solo_config(&self) -> api::SoloConfig {
        *self.inner.solo_config.lock()
    }
}
