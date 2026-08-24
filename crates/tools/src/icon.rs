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
/// `systray` spells it, because the same word is also what the tray interface
/// puts on the wire for the GNOME extension to pick an icon by: a file named
/// here and a level named there would be two words for one thing, free to drift.
pub(crate) fn name(level: Level) -> &'static str {
    level.name()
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

/// The icon at one size, as RGBA8, which is what a PNG holds. The tray's ARGB32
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

/// The sizes an `.ico` carries.
///
/// More than the tray's two, because this file is what Windows draws the binary
/// with and the shell picks a size per place it is shown: 16 in a title bar, 32
/// on the desktop, 48 in a folder, 256 in the extra-large view. Every one of
/// them is drawn rather than scaled from a neighbour, which is the whole reason
/// an icon file holds several pictures.
pub(crate) const ICO_SIZES: [i32; 7] = [16, 20, 24, 32, 48, 64, 256];

/// Above this size the picture goes into the file as a PNG rather than as a
/// bitmap.
///
/// A 256 pixel bitmap is a quarter of a megabyte and a PNG of it is two
/// kilobytes; every shell since Vista reads either. Below it the bitmap is kept,
/// since that is what every reader has always understood and the saving is
/// nothing.
const ICO_PNG_FROM: i32 = 256;

/// livemix's icon as a Windows `.ico`, at every size in [`ICO_SIZES`].
///
/// **The one rendering that is not for a tray.** It is what the shell draws the
/// executable with — in Explorer, on the taskbar, in alt-tab and on the shortcut
/// `livemix --install` writes — so it is drawn at [`Level::Clear`] like the
/// favicon: a binary sitting on the desktop is not the thing on screen reporting
/// how the DSP is doing.
pub(crate) fn ico(level: Level) -> Result<Vec<u8>> {
    let mut images = Vec::new();

    for size in ICO_SIZES {
        let rgba = draw(size, level);

        let image = if size >= ICO_PNG_FROM {
            encode(size, rgba)?
        } else {
            dib(size, &rgba)
        };

        images.push((size, image));
    }

    // The directory is fixed-width, so where each picture lands is known before
    // any of them are written.
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(u16::try_from(images.len())?).to_le_bytes());

    let mut offset = u32::try_from(6 + images.len() * 16)?;

    for (size, image) in &images {
        out.extend_from_slice(&entry(*size, image.len())?);
        out.extend_from_slice(&offset.to_le_bytes());
        offset += u32::try_from(image.len())?;
    }

    for (_, image) in &images {
        out.extend_from_slice(image);
    }

    Ok(out)
}

/// The twelve bytes every directory entry starts with, in a file and in the
/// resource a build embeds. What follows them is the only difference between the
/// two: a file says where the picture is, a resource says which resource it is.
///
/// A side of 256 is written as `0`, which is the format's way of saying that the
/// byte it is stored in cannot hold it.
fn entry(size: i32, len: usize) -> Result<[u8; 12]> {
    let side = u8::try_from(size % 256).context("Icon side does not fit a byte")?;
    let len = u32::try_from(len)?;

    let mut out = [0u8; 12];
    out[0] = side;
    out[1] = side;
    // Colour count and a reserved byte, both zero for a 32-bit picture.
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&32u16.to_le_bytes());
    out[8..12].copy_from_slice(&len.to_le_bytes());
    Ok(out)
}

/// One picture as the bitmap an icon holds: a header claiming twice the height,
/// the colour rows bottom-up as BGRA, and a one-bit mask after them.
///
/// **The mask is all zeroes and still has to be there.** Every pixel of a 32-bit
/// icon is decided by its own alpha, so the mask says "draw this" everywhere;
/// leaving it out is a file that some readers show and others do not.
fn dib(size: i32, rgba: &[u8]) -> Vec<u8> {
    let size = size as usize;
    // One bit per pixel, rows padded out to whole four-byte words.
    let mask_stride = size.div_ceil(32) * 4;

    let mut out = Vec::with_capacity(40 + size * size * 4 + mask_stride * size);

    // BITMAPINFOHEADER. The height is doubled because it counts the mask rows
    // as well as the colour ones, which is the one thing about this header that
    // is peculiar to icons.
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size as i32) * 2).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    // Uncompressed, and the remaining fields — image size, both resolutions and
    // both palette counts — are all zero or unused for a 32-bit bitmap.
    out.extend_from_slice(&[0u8; 24]);

    for y in (0..size).rev() {
        for x in 0..size {
            let i = (y * size + x) * 4;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }

    out.resize(out.len() + mask_stride * size, 0);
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

    use super::{ICO_PNG_FROM, ICO_SIZES, SIZES, dib, draw, ico, pngs, rects, rgb, svg};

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
    /// Everything the shell reads out of the file is read back here: a reader
    /// which disagrees about a single offset shows a blank icon and says
    /// nothing, so the one guard worth having is parsing it the way Windows
    /// does.
    #[test]
    fn every_size_is_in_the_icon_file_where_the_directory_says() {
        let ico = ico(Level::Clear).unwrap();

        assert_eq!(&ico[0..2], &[0, 0], "reserved");
        assert_eq!(&ico[2..4], &[1, 0], "an icon rather than a cursor");

        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        assert_eq!(count, ICO_SIZES.len());

        for (at, size) in ICO_SIZES.into_iter().enumerate() {
            let entry = &ico[6 + at * 16..][..16];

            // A side of 256 is stored as zero, which is what the byte can say.
            assert_eq!(entry[0], (size % 256) as u8);
            assert_eq!(entry[1], (size % 256) as u8);
            assert_eq!(u16::from_le_bytes([entry[6], entry[7]]), 32);

            let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;

            // Wholly inside the file, which is the fault a hand-built directory
            // makes and no reader reports.
            let picture = &ico[offset..offset + len];

            if size >= ICO_PNG_FROM {
                assert!(picture.starts_with(b"\x89PNG"));
                continue;
            }

            // A bitmap, claiming twice its height because the mask rows are
            // counted with the colour ones.
            let size = size as usize;
            assert_eq!(u32::from_le_bytes(picture[0..4].try_into().unwrap()), 40);
            assert_eq!(
                i32::from_le_bytes(picture[4..8].try_into().unwrap()),
                size as i32
            );
            assert_eq!(
                i32::from_le_bytes(picture[8..12].try_into().unwrap()),
                size as i32 * 2
            );
            assert_eq!(len, 40 + size * size * 4 + size.div_ceil(32) * 4 * size);
        }
    }

    /// The rows go in bottom-up and the channels are ordered blue first, which
    /// is the one thing about a bitmap that is easy to get backwards and
    /// impossible to see in a diff.
    #[test]
    fn a_bitmap_row_is_the_bottom_one_in_blue_green_red_order() {
        let size = 32;
        let rgba = draw(size, Level::Over);
        let dib = dib(size, &rgba);
        let (r, g, b) = rgb(Level::Over);

        // The middle fader's cap again, at the same place the tray test looks.
        let (x, y) = ((size / 2) as usize, (size / 3) as usize);
        let src = (y * size as usize + x) * 4;
        assert_eq!(rgba[src..src + 4], [r, g, b, 0xff]);

        // Which is this far up from the bottom of the bitmap.
        let row = size as usize - 1 - y;
        let at = 40 + (row * size as usize + x) * 4;
        assert_eq!(dib[at..at + 4], [b, g, r, 0xff]);
    }
}
