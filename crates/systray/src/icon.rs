//! What a tray is handed to draw with.

use anyhow::{Context, Result};
use image::ImageFormat;

use crate::status::Level;

/// One rendering of the icon at one size, as ARGB32 in network byte order, which
/// is what StatusNotifierItem asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    pub data: Vec<u8>,
}

impl Pixmap {
    /// Decode a PNG.
    pub fn from_png(bytes: &[u8]) -> Result<Self> {
        let image = image::load_from_memory_with_format(bytes, ImageFormat::Png)
            .context("Decoding tray icon")?
            .into_rgba8();

        let (width, height) = image.dimensions();
        let mut data = image.into_raw();

        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }

        Ok(Self {
            width: width as i32,
            height: height as i32,
            data,
        })
    }
}

/// The pixmaps a tray draws with, keyed by the [`Level`] each stands for.
#[derive(Debug, Default, Clone)]
pub struct Icons {
    levels: [Vec<Pixmap>; Level::ALL.len()],
}

impl Icons {
    /// An empty set, which is a tray that publishes no icon at all.
    pub fn new() -> Self {
        Self::default()
    }

    /// The sizes to offer a host for `level`, replacing whatever was there.
    pub fn with(mut self, level: Level, pixmaps: impl IntoIterator<Item = Pixmap>) -> Self {
        self.levels[level.index()] = pixmaps.into_iter().collect();
        self
    }

    /// What to draw for `level`, empty if nothing was configured for it.
    pub(crate) fn get(&self, level: Level) -> &[Pixmap] {
        &self.levels[level.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::{Icons, Pixmap};
    use crate::status::Level;

    /// A 1x1 opaque red PNG, which is enough to prove the channels come out in
    /// the order a host reads them in.
    const RED: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x56, 0xc7, 0x2f, 0x0d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// The one thing this crate is responsible for about an icon: that the bytes
    /// leave in the order StatusNotifierItem reads them, alpha first.
    #[test]
    fn png_decodes_to_argb32() {
        let pixmap = Pixmap::from_png(RED).unwrap();

        assert_eq!((pixmap.width, pixmap.height), (1, 1));
        assert_eq!(pixmap.data, [0xff, 0xff, 0x00, 0x00]);
    }

    #[test]
    fn anything_that_is_not_a_png_is_an_error() {
        assert!(Pixmap::from_png(b"not a png").is_err());
    }

    /// A tray with no icons is a supported configuration, so a lookup for a
    /// level nobody configured has to answer rather than panic.
    #[test]
    fn unconfigured_levels_are_empty() {
        let icons = Icons::new().with(Level::Clear, [Pixmap::from_png(RED).unwrap()]);

        assert_eq!(icons.get(Level::Clear).len(), 1);
        assert!(icons.get(Level::Over).is_empty());
        assert!(Icons::new().get(Level::Clear).is_empty());
    }
}
