//! livemix's icon, drawn rather than shipped.
//!
//! Three faders, which is livemix in as few pixels as it takes to be told apart
//! from everything else in a tray. It has to carry a [`Level`] as well as the
//! identity, so a set is one drawing per band; the `systray` crate holds no
//! opinion about any of that and is handed the finished pixels.
//!
//! It is rendered two ways from one description of the geometry ([`rects`]),
//! because the tray and a browser tab want different things and the icon is only
//! recognisably the same icon for as long as the two agree:
//!
//! - [`pngs`] rasterizes it at the sizes a host picks between. PNG rather than
//!   the raw ARGB32 a tray eventually wants, because these are committed files:
//!   a fifth of the size, and any viewer will open one to show what changed.
//!   `systray` unpacks them at startup.
//! - [`svg`] emits markup, which is what the frontend's favicon is.

use std::fmt::Write;
use std::io::Cursor;

use anyhow::{Context, Result, anyhow};
use image::{ImageFormat, RgbaImage};
use systray::Level;

/// The sizes offered to a host. Two is enough: a tray at 1x takes the 22 and a
/// tray at 2x takes the 44, rather than smearing one of them into the other.
pub(crate) const SIZES: [i32; 2] = [22, 44];

/// Where each fader's track sits across the icon.
///
/// Coordinates are fractions of the icon so the same drawing serves every size.
const TRACKS: [f32; 3] = [0.24, 0.5, 0.76];
/// Where each fader's cap sits along its track, measured from the top. Uneven
/// on purpose: three caps in a row reads as a progress bar rather than a mixer.
const CAPS: [f32; 3] = [0.62, 0.34, 0.72];

const TRACK_WIDTH: f32 = 0.09;
const TRACK_TOP: f32 = 0.16;
const TRACK_BOTTOM: f32 = 0.84;
const CAP_WIDTH: f32 = 0.26;
const CAP_HEIGHT: f32 = 0.13;

/// The track is the same colour as the cap, held back far enough that the caps
/// are what the eye lands on.
const TRACK_ALPHA: f32 = 0.35;

/// The side of the box SVG coordinates are stated in. A hundred units means the
/// numbers in the markup read as the percentages the constants above already
/// are.
const VIEW_BOX: f32 = 100.0;

/// One rectangle of the drawing, in fractions of the icon so that the same
/// description serves a 22 pixel pixmap and an SVG at whatever size it is put.
struct Rect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    alpha: f32,
}

/// The drawing, once, for both renderers to read.
fn rects() -> impl Iterator<Item = Rect> {
    TRACKS.into_iter().zip(CAPS).flat_map(|(track, cap)| {
        [
            Rect {
                x0: track - TRACK_WIDTH / 2.0,
                y0: TRACK_TOP,
                x1: track + TRACK_WIDTH / 2.0,
                y1: TRACK_BOTTOM,
                alpha: TRACK_ALPHA,
            },
            Rect {
                x0: track - CAP_WIDTH / 2.0,
                y0: cap - CAP_HEIGHT / 2.0,
                x1: track + CAP_WIDTH / 2.0,
                y1: cap + CAP_HEIGHT / 2.0,
                alpha: 1.0,
            },
        ]
    })
}

/// The palette the web UI bands by, so that a tray icon and the strip beside it
/// never disagree about how bad things are.
fn rgb(level: Level) -> (u8, u8, u8) {
    match level {
        Level::Unknown => (0x99, 0x99, 0x99),
        Level::Clear => (0x87, 0xe4, 0x75),
        Level::Tight => (0xd9, 0xa3, 0x00),
        Level::Over => (0xf5, 0x5b, 0x56),
    }
}

/// The filename and identifier stem for a level.
///
/// Exhaustive on purpose: a level added to `systray` has to be drawn here before
/// this compiles again, which is the only thing keeping the two in step.
pub(crate) fn name(level: Level) -> &'static str {
    match level {
        Level::Unknown => "unknown",
        Level::Clear => "clear",
        Level::Tight => "tight",
        Level::Over => "over",
    }
}

/// Every size of the icon for a level, as `(size, png)`. Icons are square, so
/// one number is the whole of the geometry a caller needs back.
pub(crate) fn pngs(level: Level) -> Result<Vec<(i32, Vec<u8>)>> {
    let mut out = Vec::new();

    for size in SIZES {
        out.push((size, encode(size, draw(size, level))?));
    }

    Ok(out)
}

/// Wrap raw RGBA8 up as a PNG.
///
/// `image` compresses deterministically, so an icon which has not moved encodes
/// to the same bytes and `write_bytes` leaves the file alone. Upgrading `image`
/// may rewrite all eight once, which is a diff of noise and nothing else.
fn encode(size: i32, data: Vec<u8>) -> Result<Vec<u8>> {
    let size = size as u32;

    let image = RgbaImage::from_raw(size, size, data)
        .ok_or_else(|| anyhow!("Drawing at {size} did not fill a {size}x{size} image"))?;

    let mut out = Vec::new();

    image
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .context("Encoding PNG")?;

    Ok(out)
}

/// The icon at one size, as RGBA8 — which is what a PNG holds. The tray's ARGB32
/// is the same four bytes rotated, and `systray` does that when it reads one
/// back, since the order is a fact about StatusNotifierItem rather than about
/// the drawing.
fn draw(size: i32, level: Level) -> Vec<u8> {
    let (r, g, b) = rgb(level);
    let (r, g, b) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let mut data = vec![0u8; (size * size * 4) as usize];
    let scale = size as f32;

    // Rectangles are filled by how much of each pixel they cover rather than by
    // rounding to whole pixels: a 22 pixel icon has no room to spare for a
    // fader landing half a pixel off its track.
    let mut rect = |x0: f32, y0: f32, x1: f32, y1: f32, alpha: f32| {
        for y in 0..size {
            let cover_y = (y1.min((y + 1) as f32) - y0.max(y as f32)).clamp(0.0, 1.0);

            if cover_y <= 0.0 {
                continue;
            }

            for x in 0..size {
                let cover_x = (x1.min((x + 1) as f32) - x0.max(x as f32)).clamp(0.0, 1.0);

                if cover_x <= 0.0 {
                    continue;
                }

                let src_a = cover_x * cover_y * alpha;
                // Alpha trails the colour in RGBA8, so it is read and written at
                // `i + 3` while the three channels composited against it are
                // `i`, `i + 1` and `i + 2`.
                let i = ((y * size + x) * 4) as usize;
                let dst_a = f32::from(data[i + 3]) / 255.0;
                let out_a = src_a + dst_a * (1.0 - src_a);

                if out_a <= 0.0 {
                    continue;
                }

                let mut over = |offset: usize, src: f32| {
                    let dst = f32::from(data[i + offset]) / 255.0;
                    let out = (src * src_a + dst * dst_a * (1.0 - src_a)) / out_a;
                    data[i + offset] = (out * 255.0).round() as u8;
                };

                over(0, r);
                over(1, g);
                over(2, b);
                data[i + 3] = (out_a * 255.0).round() as u8;
            }
        }
    };

    for it in rects() {
        rect(
            it.x0 * scale,
            it.y0 * scale,
            it.x1 * scale,
            it.y1 * scale,
            it.alpha,
        );
    }

    data
}

/// The same icon as markup, for a browser rather than a tray.
///
/// The level tints the root element and every rectangle inherits it, so the one
/// thing about the icon that varies appears once. There is no background: an
/// icon sits on a tab strip or a tray whose colour is not ours to pick, exactly
/// as the pixmap does.
pub(crate) fn svg(level: Level) -> String {
    let (r, g, b) = rgb(level);

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {v} {v}\" fill=\"#{r:02x}{g:02x}{b:02x}\">\n",
        v = num(VIEW_BOX)
    );

    for rect in rects() {
        let (x, y) = (rect.x0 * VIEW_BOX, rect.y0 * VIEW_BOX);
        let (w, h) = (
            (rect.x1 - rect.x0) * VIEW_BOX,
            (rect.y1 - rect.y0) * VIEW_BOX,
        );

        _ = write!(
            out,
            "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
            num(x),
            num(y),
            num(w),
            num(h)
        );

        // Opacity is the exception rather than the rule here, and an attribute
        // which is only ever `1` is noise in a file meant to be read.
        if rect.alpha < 1.0 {
            _ = write!(out, " fill-opacity=\"{}\"", num(rect.alpha));
        }

        out.push_str("/>\n");
    }

    out.push_str("</svg>\n");
    out
}

/// A number as short as it can be written without moving.
///
/// The geometry is stated as fractions, so printing a scaled one plainly leaves
/// a trail of binary-rounding digits behind it; three decimals of a hundred-unit
/// box is a hundred-thousandth of the icon, which is far finer than any renderer
/// will resolve.
fn num(value: f32) -> String {
    let formatted = format!("{value:.3}");

    if !formatted.contains('.') {
        return formatted;
    }

    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use systray::Level;

    use super::{SIZES, draw, pngs, rects, rgb, svg};

    #[test]
    fn every_offered_size_is_drawn_rgba8() {
        for size in SIZES {
            let data = draw(size, Level::Clear);
            assert_eq!(data.len(), (size * size * 4) as usize);
            // A blank icon is a bug the host has no way of reporting.
            assert!(data.chunks(4).any(|p| p[3] > 0));
        }
    }

    /// The two renderings have to agree about which byte is which, or the tray
    /// shows the icon in a colour the favicon never uses.
    #[test]
    fn a_cap_is_the_level_colour_at_full_alpha() {
        let (size, png) = pngs(Level::Tight).unwrap().remove(0);
        assert_eq!(size, SIZES[0]);
        assert!(png.starts_with(b"\x89PNG"));

        // The middle fader's cap, which `CAPS` puts a third of the way down.
        let data = draw(size, Level::Tight);
        let i = (((size / 3) * size + size / 2) * 4) as usize;
        let (r, g, b) = rgb(Level::Tight);
        assert_eq!(data[i..i + 4], [r, g, b, 0xff]);
    }

    /// The level has to reach the pixels, or the tray shows the same icon
    /// whatever the DSP is doing.
    #[test]
    fn levels_are_drawn_differently() {
        assert_ne!(draw(SIZES[0], Level::Clear), draw(SIZES[0], Level::Over));
        assert_ne!(svg(Level::Clear), svg(Level::Over));
    }

    /// The SVG is committed to the frontend's assets rather than rendered at
    /// build time, so what it must not do is stop being an SVG of the same icon.
    #[test]
    fn svg_draws_every_rectangle_in_the_level_colour() {
        let svg = svg(Level::Tight);

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>\n"));
        assert_eq!(svg.matches("<rect ").count(), rects().count());
        // The tint appears once, on the root, for the rectangles to inherit.
        assert_eq!(svg.matches("#d9a300").count(), 1);
    }

    /// Coordinates are fractions of the icon, and `0.24 - 0.09 / 2` in binary
    /// is not `0.195`. What lands in the file has to be the short form.
    #[test]
    fn coordinates_are_written_short() {
        let svg = svg(Level::Clear);
        assert!(svg.contains("x=\"19.5\""), "{svg}");
        assert!(svg.contains("width=\"9\""), "{svg}");
    }
}
