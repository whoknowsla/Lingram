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

/// The largest picture this client decodes in process. 50 megapixels is
/// above any real photograph and about 200 MB decoded.
pub const MAX_PIXELS: u64 = 50_000_000;

/// How much of a file [`declared_dimensions`] may need: JPEG puts its frame
/// header after any number of metadata segments, and TIFF puts its directory
/// wherever it likes.
pub const HEADER_PROBE_BYTES: usize = 1 << 20;

/// Whether a picture with this header may be decoded. `false` for a picture
/// too large to decode safely and for one whose header this client cannot
/// read — a format it cannot measure is a format it cannot bound.
pub fn within_limits(header: &[u8]) -> bool {
    declared_dimensions(header)
        .is_some_and(|(width, height)| u64::from(width) * u64::from(height) <= MAX_PIXELS)
}

/// The width and height a PNG, JPEG, GIF, WebP, BMP or TIFF header declares.
pub fn declared_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    if header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (header.get(12..16)? == b"IHDR").then_some((be32(header, 16)?, be32(header, 20)?));
    }
    if header.starts_with(b"GIF87a") || header.starts_with(b"GIF89a") {
        return Some((u32::from(le16(header, 6)?), u32::from(le16(header, 8)?)));
    }
    if header.starts_with(b"BM") {
        let width = i32::from_le_bytes(header.get(18..22)?.try_into().ok()?);
        let height = i32::from_le_bytes(header.get(22..26)?.try_into().ok()?);
        return Some((width.unsigned_abs(), height.unsigned_abs()));
    }
    if header.starts_with(b"RIFF") && header.get(8..12)? == b"WEBP" {
        return webp_dimensions(header);
    }
    if header.starts_with(b"\xff\xd8") {
        return jpeg_dimensions(header);
    }
    if header.starts_with(b"II*\0") || header.starts_with(b"MM\0*") {
        return tiff_dimensions(header);
    }
    None
}

fn webp_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    match header.get(12..16)? {
        b"VP8 " => Some((
            u32::from(le16(header, 26)? & 0x3fff),
            u32::from(le16(header, 28)? & 0x3fff),
        )),
        b"VP8L" => {
            let bits = u32::from_le_bytes(header.get(21..25)?.try_into().ok()?);
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        b"VP8X" => Some((le24(header, 24)? + 1, le24(header, 27)? + 1)),
        _ => None,
    }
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

fn tiff_dimensions(header: &[u8]) -> Option<(u32, u32)> {
    let little = header.starts_with(b"II");
    let u16_at = |at: usize| {
        let bytes: [u8; 2] = header.get(at..at + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let u32_at = |at: usize| {
        let bytes: [u8; 4] = header.get(at..at + 4)?.try_into().ok()?;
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
        let entry = directory + 2 + index * 12;
        let value = match u16_at(entry + 2)? {
            3 => u32::from(u16_at(entry + 8)?),
            4 => u32_at(entry + 8)?,
            _ => continue,
        };
        match u16_at(entry)? {
            256 => width = Some(value),
            257 => height = Some(value),
            _ => {}
        }
    }
    Some((width?, height?))
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn le24(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at + 3)?;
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

    #[test]
    fn gif_bmp_webp_and_tiff_headers_are_measured() {
        assert_eq!(
            declared_dimensions(b"GIF89a\x10\x00\x20\x00"),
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
        let mut tiff = b"II*\0\x08\0\0\0\x02\0".to_vec();
        tiff.extend_from_slice(&[0x00, 0x01, 0x03, 0x00, 1, 0, 0, 0, 0x40, 0x00, 0, 0]);
        tiff.extend_from_slice(&[0x01, 0x01, 0x04, 0x00, 1, 0, 0, 0, 0x20, 0x00, 0, 0]);
        assert_eq!(declared_dimensions(&tiff), Some((64, 32)));
    }

    #[test]
    fn a_header_that_cannot_be_measured_is_not_decoded() {
        assert!(!within_limits(b""));
        assert!(!within_limits(b"not an image"));
        assert!(!within_limits(&[0xff, 0xd8, 0xff, 0xda]));
        assert!(!within_limits(&png(1, 1)[..12]));
    }
}
