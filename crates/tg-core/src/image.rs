//! How big a picture says it is, read from its header before anything
//! decodes it.
//!
//! The in-process viewers decode on the GTK main loop, and a decoder
//! allocates for the pixel count the header *declares*: a few hundred bytes
//! of PNG claiming 65535 × 65535 is a 16 GiB allocation, and the process it
//! kills is the only one — every account and any call with it. A compressed
//! file's size says nothing about that, so the header is the gate. A photo in
//! an ordinary chat is re-encoded by the server; one in a secret chat, a
//! profile picture of a secret-chat peer or a document shown as a picture is
//! exactly the bytes the sender chose.
//!
//! An animation is measured whole: its frames each declare a size of their
//! own, and a decoder may keep one buffer per frame, so the budget is spent
//! on every frame rather than on the first.

/// The largest picture this client decodes in process. 50 megapixels is
/// above any real photograph and about 200 MB decoded — for an animation,
/// across all its frames.
pub const MAX_PIXELS: u64 = 50_000_000;

/// How much of a file [`declared_dimensions`] may need: JPEG puts its frame
/// header after any number of metadata segments, and TIFF puts its directory
/// wherever it likes. An animation has to fit inside it whole to be measured.
pub const HEADER_PROBE_BYTES: usize = 1 << 20;

/// What a header declares: the canvas and how many frames are drawn on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Declared {
    width: u32,
    height: u32,
    frames: u64,
}

impl Declared {
    fn still(width: u32, height: u32) -> Declared {
        Declared {
            width,
            height,
            frames: 1,
        }
    }
}

/// Whether a picture with this header may be decoded. `false` for a picture
/// too large to decode safely — every frame of an animation counted — and
/// for one whose header this client cannot read: a format it cannot measure
/// is a format it cannot bound. A zero width or height is one of those:
/// JPEG's height 0 means "given later, in a DNL marker", and no format has a
/// real picture with no pixels.
pub fn within_limits(header: &[u8]) -> bool {
    declared(header).is_some_and(|picture| {
        picture.width != 0
            && picture.height != 0
            && (u64::from(picture.width) * u64::from(picture.height)).saturating_mul(picture.frames)
                <= MAX_PIXELS
    })
}

/// The width and height a PNG, JPEG, GIF, WebP, BMP or TIFF header declares.
///
/// For a GIF that is the largest extent any of its frames reaches, not the
/// logical screen alone: each image descriptor gives its own size, and a
/// decoder may allocate for the frame rather than the screen. A WebP
/// animation's frames must lie inside the canvas measured here (libwebp's
/// demuxer refuses one that does not).
pub fn declared_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    declared(header).map(|picture| (picture.width, picture.height))
}

fn declared(header: &[u8]) -> Option<Declared> {
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (header.get(12..16)? == b"IHDR")
            .then_some(Declared::still(be32(header, 16)?, be32(header, 20)?));
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return gif(header);
    }
    if header.starts_with(b"BM") {
        let width = i32::from_le_bytes(bytes_at(header, 18)?);
        let height = i32::from_le_bytes(bytes_at(header, 22)?);
        return Some(Declared::still(width.unsigned_abs(), height.unsigned_abs()));
    }
    if header.starts_with(b"RIFF") && header.get(8..12)? == b"WEBP" {
        return webp(header);
    }
    if header.starts_with(b"\xff\xd8") {
        let (width, height) = jpeg_dimensions(header)?;
        return Some(Declared::still(width, height));
    }
    if header.starts_with(b"II*\0") || header.starts_with(b"MM\0*") {
        let (width, height) = tiff_dimensions(header)?;
        return Some(Declared::still(width, height));
    }
    None
}

/// The logical screen, widened to every frame's extent, and the number of
/// frames. The whole block structure has to be walked to the trailer: a
/// frame past the end of the probe is a frame this client has not measured,
/// so a GIF that does not end within it is not measured at all.
fn gif(header: &[u8]) -> Option<Declared> {
    let mut width = u32::from(le16(header, 6)?);
    let mut height = u32::from(le16(header, 8)?);
    let mut frames = 0u64;
    let mut at = skip_color_table(13, *header.get(10)?)?;
    loop {
        match *header.get(at)? {
            // Trailer.
            0x3b => {
                return Some(Declared {
                    width,
                    height,
                    frames: frames.max(1),
                })
            }
            // Extension: introducer, label, then data sub-blocks.
            0x21 => at = skip_sub_blocks(header, at.checked_add(2)?)?,
            // Image descriptor: left, top, width, height, packed flags.
            0x2c => {
                let field = |offset: usize| Some(u32::from(le16(header, at.checked_add(offset)?)?));
                width = width.max(field(1)? + field(5)?);
                height = height.max(field(3)? + field(7)?);
                frames += 1;
                let flags = *header.get(at.checked_add(9)?)?;
                // Past the descriptor and any local colour table, then the
                // LZW minimum code size, then the image data sub-blocks.
                let data = skip_color_table(at.checked_add(10)?, flags)?.checked_add(1)?;
                at = skip_sub_blocks(header, data)?;
            }
            _ => return None,
        }
    }
}

/// Past a colour table, if `flags` (a screen or image descriptor's packed
/// byte) says one follows: three bytes for each of 2^(n+1) entries.
fn skip_color_table(at: usize, flags: u8) -> Option<usize> {
    if flags & 0x80 == 0 {
        Some(at)
    } else {
        at.checked_add(3 << ((flags & 0x07) + 1))
    }
}

/// Past a run of GIF data sub-blocks, ending at the zero-length terminator.
fn skip_sub_blocks(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let length = usize::from(*bytes.get(at)?);
        at = at.checked_add(1)?;
        if length == 0 {
            return Some(at);
        }
        at = at.checked_add(length)?;
    }
}

fn webp(header: &[u8]) -> Option<Declared> {
    match header.get(12..16)? {
        b"VP8 " => Some(Declared::still(
            u32::from(le16(header, 26)? & 0x3fff),
            u32::from(le16(header, 28)? & 0x3fff),
        )),
        b"VP8L" => {
            let bits = u32::from_le_bytes(bytes_at(header, 21)?);
            Some(Declared::still(
                (bits & 0x3fff) + 1,
                ((bits >> 14) & 0x3fff) + 1,
            ))
        }
        b"VP8X" => {
            const ANIMATION: u8 = 0x02;
            let animated = *header.get(20)? & ANIMATION != 0;
            Some(Declared {
                width: le24(header, 24)? + 1,
                height: le24(header, 27)? + 1,
                frames: if animated { webp_frames(header)? } else { 1 },
            })
        }
        _ => None,
    }
}

/// The `ANMF` chunks of an animated WebP. Counted over the whole RIFF body,
/// which therefore has to be inside the probe.
fn webp_frames(header: &[u8]) -> Option<u64> {
    let size = usize::try_from(u32::from_le_bytes(bytes_at(header, 4)?)).ok()?;
    let end = size.checked_add(8)?;
    let body = header.get(..end)?;
    let mut frames = 0u64;
    let mut at = 12;
    while at < body.len() {
        let fourcc = body.get(at..at.checked_add(4)?)?;
        let length =
            usize::try_from(u32::from_le_bytes(bytes_at(body, at.checked_add(4)?)?)).ok()?;
        if fourcc == b"ANMF" {
            frames += 1;
        }
        // Chunks are padded to an even length.
        at = at
            .checked_add(8)?
            .checked_add(length)?
            .checked_add(length & 1)?;
    }
    Some(frames.max(1))
}

fn jpeg_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // Markers may be padded with any number of 0xFF fill bytes.
        while *header.get(at)? == 0xff && *header.get(at + 1)? == 0xff {
            at += 1;
        }
        if *header.get(at)? != 0xff {
            return None;
        }
        let marker = *header.get(at + 1)?;
        at += 2;
        match marker {
            // Stand-alone markers carry no length.
            0x01 | 0xd0..=0xd7 => continue,
            // Start of scan or end of image before any frame header.
            0xd9 | 0xda => return None,
            // Every start-of-frame marker except DHT, JPG and DAC.
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some((
                    u32::from(be16(header, at + 5)?),
                    u32::from(be16(header, at + 3)?),
                ));
            }
            _ => at += usize::from(be16(header, at)?),
        }
    }
}

/// The first directory's ImageWidth (256) and ImageLength (257), read the
/// way libtiff reads them or not at all. libtiff keeps the *first* of
/// duplicated tags and ignores the rest, and accepts these two in more types
/// than SHORT and LONG; a parser that kept the last copy, or skipped an entry
/// in a type it does not read, would measure a different picture than the
/// one decoded. So a duplicate or an unread type fails closed.
fn tiff_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    let little = header.starts_with(b"II");
    let u16_at = |at: usize| {
        let bytes = bytes_at::<2>(header, at)?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let u32_at = |at: usize| {
        let bytes = bytes_at::<4>(header, at)?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let directory = usize::try_from(u32_at(4)?).ok()?;
    let entries = usize::from(u16_at(directory)?);
    let (mut width, mut height) = (None, None);
    for index in 0..entries {
        let entry = index
            .checked_mul(12)
            .and_then(|offset| directory.checked_add(2)?.checked_add(offset))?;
        let slot = match u16_at(entry)? {
            256 => &mut width,
            257 => &mut height,
            _ => continue,
        };
        let value = match u16_at(entry.checked_add(2)?)? {
            3 => u32::from(u16_at(entry.checked_add(8)?)?),
            4 => u32_at(entry.checked_add(8)?)?,
            _ => return None,
        };
        if slot.replace(value).is_some() {
            return None;
        }
    }
    Some((width?, height?))
}

/// `N` bytes at `at`, or `None` past the end — including an `at` so large
/// that `at + N` would not fit in a `usize`.
fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes_at(bytes, at)?))
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes_at(bytes, at)?))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes_at(bytes, at)?))
}

fn le24(bytes: &[u8], at: usize) -> Option<u32> {
    let b: [u8; 3] = bytes_at(bytes, at)?;
    Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    #[test]
    fn a_png_declaring_65535_squared_is_refused_before_decoding() {
        assert_eq!(
            declared_dimensions(&png(65535, 65535)),
            Some((65535, 65535))
        );
        assert!(!within_limits(&png(65535, 65535)));
        assert!(within_limits(&png(4000, 3000)));
    }

    #[test]
    fn a_jpeg_frame_header_is_found_past_its_metadata() {
        let mut jpeg = vec![0xff, 0xd8];
        // An APP1 segment of 16 bytes (length includes itself).
        jpeg.extend_from_slice(&[0xff, 0xe1, 0x00, 0x10]);
        jpeg.extend_from_slice(&[0; 14]);
        // SOF0: length, precision, height 600, width 800.
        jpeg.extend_from_slice(&[0xff, 0xc0, 0x00, 0x11, 0x08, 0x02, 0x58, 0x03, 0x20]);
        assert_eq!(declared_dimensions(&jpeg), Some((800, 600)));
        assert!(within_limits(&jpeg));
    }

    /// A GIF: a logical screen, then for each frame a graphic control
    /// extension and an image descriptor at `(left, top)` of the given size
    /// carrying one tiny LZW block, then the trailer.
    fn gif(screen: (u16, u16), frames: &[(u16, u16, u16, u16)]) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&screen.0.to_le_bytes());
        bytes.extend_from_slice(&screen.1.to_le_bytes());
        // A global colour table of two entries, background, aspect.
        bytes.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff]);
        for &(left, top, width, height) in frames {
            bytes.extend_from_slice(&[0x21, 0xf9, 0x04, 0x00, 0x0a, 0x00, 0x00, 0x00]);
            bytes.push(0x2c);
            for value in [left, top, width, height] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.push(0);
            bytes.extend_from_slice(&[0x02, 0x02, 0x4c, 0x01, 0x00]);
        }
        bytes.push(0x3b);
        bytes
    }

    /// An animated WebP: a VP8X canvas with the animation flag and `frames`
    /// empty ANMF chunks, its RIFF size covering them all.
    fn animated_webp(width: u32, height: u32, frames: usize) -> Vec<u8> {
        let mut body = b"WEBPVP8X".to_vec();
        body.extend_from_slice(&10u32.to_le_bytes());
        body.extend_from_slice(&[0x02, 0, 0, 0]);
        body.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        body.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        for _ in 0..frames {
            body.extend_from_slice(b"ANMF");
            body.extend_from_slice(&3u32.to_le_bytes());
            // Odd-length payload, padded.
            body.extend_from_slice(&[0, 0, 0, 0]);
        }
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&body);
        bytes
    }

    #[test]
    fn gif_bmp_webp_and_tiff_headers_are_measured() {
        assert_eq!(
            declared_dimensions(&gif((16, 32), &[(0, 0, 16, 32)])),
            Some((16, 32))
        );

        let mut bmp = b"BM".to_vec();
        bmp.resize(18, 0);
        bmp.extend_from_slice(&100i32.to_le_bytes());
        bmp.extend_from_slice(&(-50i32).to_le_bytes());
        assert_eq!(declared_dimensions(&bmp), Some((100, 50)));

        let mut webp = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
        webp.resize(24, 0);
        webp.extend_from_slice(&[0xff, 0xff, 0x00, 0xff, 0xff, 0x00]);
        assert_eq!(declared_dimensions(&webp), Some((65536, 65536)));
        assert!(!within_limits(&webp));

        // Little-endian TIFF: one directory at offset 8 with width and height.
        assert_eq!(
            declared_dimensions(&tiff(&[(256, 3, 64), (257, 4, 32)])),
            Some((64, 32))
        );
    }

    /// The bypass: a 1×1 logical screen holding a frame that declares
    /// 65535 × 65535, which a decoder may allocate at the frame's size.
    #[test]
    fn a_gif_frame_larger_than_its_screen_is_what_is_measured() {
        let bomb = gif((1, 1), &[(0, 0, 1, 1), (0, 0, 65535, 65535)]);
        assert_eq!(declared_dimensions(&bomb), Some((65535, 65535)));
        assert!(!within_limits(&bomb));
        // An offset counts too: the frame reaches past the screen.
        let offset = gif((10, 10), &[(60000, 0, 1000, 10)]);
        assert_eq!(declared_dimensions(&offset), Some((61000, 10)));
        // A GIF whose end is beyond the probe has frames nobody measured.
        let whole = gif((10, 10), &[(0, 0, 10, 10)]);
        assert!(within_limits(&whole));
        assert!(!within_limits(&whole[..whole.len() - 1]));
    }

    /// Every frame of an animation is decoded memory, not just the first.
    #[test]
    fn an_animation_is_bounded_across_all_its_frames() {
        let one = gif((4000, 4000), &[(0, 0, 4000, 4000)]);
        assert!(within_limits(&one));
        let many = gif((4000, 4000), &[(0, 0, 4000, 4000); 4]);
        assert!(!within_limits(&many), "four 16-megapixel frames");

        assert!(within_limits(&animated_webp(4000, 4000, 3)));
        assert!(!within_limits(&animated_webp(4000, 4000, 4)));
        // Frames past the probe cannot be counted.
        let webp = animated_webp(100, 100, 2);
        assert!(within_limits(&webp));
        assert!(!within_limits(&webp[..webp.len() - 1]));
    }

    /// A little-endian TIFF with one directory at offset 8 holding `entries`
    /// of `(tag, type, value)`.
    fn tiff(entries: &[(u16, u16, u32)]) -> Vec<u8> {
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(tag, kind, value) in entries {
            bytes.extend_from_slice(&tag.to_le_bytes());
            bytes.extend_from_slice(&kind.to_le_bytes());
            bytes.extend_from_slice(&1u32.to_le_bytes());
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// libtiff keeps the first of duplicated tags and reads these two in
    /// more types than SHORT and LONG; reading either differently from it
    /// would measure one picture and decode another.
    #[test]
    fn a_tiff_directory_libtiff_would_read_differently_is_refused() {
        let duplicated = tiff(&[(256, 4, 65535), (257, 4, 65535), (256, 3, 1), (257, 3, 1)]);
        assert_eq!(declared_dimensions(&duplicated), None);
        assert!(!within_limits(&duplicated));
        // SLONG (9) width ahead of a small SHORT one.
        let typed = tiff(&[(256, 9, 65535), (257, 3, 1)]);
        assert_eq!(declared_dimensions(&typed), None);
        // Other tags in other types are none of this parser's business.
        let other = tiff(&[(256, 3, 64), (257, 3, 32), (270, 2, 0)]);
        assert_eq!(declared_dimensions(&other), Some((64, 32)));
    }

    /// A directory offset at the very top of the address space must fail
    /// to read, not overflow the arithmetic that finds its entries.
    #[test]
    fn a_tiff_directory_offset_past_everything_is_refused() {
        let mut tiff = b"II*\0\xff\xff\xff\xff".to_vec();
        tiff.extend_from_slice(&[0; 16]);
        assert_eq!(declared_dimensions(&tiff), None);
        assert_eq!(bytes_at::<2>(&tiff, usize::MAX), None);
    }

    #[test]
    fn a_header_that_cannot_be_measured_is_not_decoded() {
        assert!(!within_limits(b""));
        assert!(!within_limits(b"not an image"));
        assert!(!within_limits(&[0xff, 0xd8, 0xff, 0xda]));
        assert!(!within_limits(&png(1, 1)[..12]));
    }

    /// Height 0 in a JPEG frame header means the real height comes later, in
    /// a DNL marker this client never reads; no format has an empty picture.
    #[test]
    fn a_zero_dimension_is_not_a_measurement() {
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend_from_slice(&[0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x00, 0x03, 0x20]);
        assert_eq!(declared_dimensions(&jpeg), Some((800, 0)));
        assert!(!within_limits(&jpeg));
        assert!(!within_limits(&png(0, 100)));
        assert!(!within_limits(&png(100, 0)));
    }
}
