//! The waveform Telegram attaches to a voice note.
//!
//! It is purely visual — this client's own user never sees it — but it is
//! what *every other* client draws under the message, so omitting it would
//! make every voice message sent from here look broken to the person
//! receiving it.
//!
//! The format is Telegram's: one amplitude per sample in the range 0..=31,
//! packed five bits at a time, least significant bit first, across a byte
//! string. TDLib's JSON interface carries `bytes` fields base64-encoded, so
//! the standard-alphabet encoder and decoder for those fields live here too,
//! both over the `base64` crate.

/// How many amplitudes Telegram clients draw. Recording produces one level
/// reading every few milliseconds; they are resampled onto this grid.
pub const WAVEFORM_SAMPLES: usize = 100;

/// Highest value five bits can hold.
const PEAK: f64 = 31.0;

/// Resamples level readings (0.0..=1.0, loudest = 1.0) onto the fixed grid
/// and packs them five bits at a time.
pub fn pack(levels: &[f64]) -> Vec<u8> {
    if levels.is_empty() {
        return Vec::new();
    }
    let samples: Vec<u8> = (0..WAVEFORM_SAMPLES)
        .map(|i| {
            // Each output sample is the loudest reading in its slice, so a
            // short peak survives instead of being averaged into silence.
            let start = i * levels.len() / WAVEFORM_SAMPLES;
            let end = ((i + 1) * levels.len() / WAVEFORM_SAMPLES).max(start + 1);
            let loudest = levels[start..end.min(levels.len())]
                .iter()
                .copied()
                .fold(0.0_f64, f64::max);
            (loudest.clamp(0.0, 1.0) * PEAK).round() as u8
        })
        .collect();
    pack_five_bit(&samples)
}

fn pack_five_bit(samples: &[u8]) -> Vec<u8> {
    let bits = samples.len() * 5;
    let mut out = vec![0u8; bits.div_ceil(8)];
    for (index, sample) in samples.iter().enumerate() {
        let value = u32::from(*sample & 0x1f);
        let bit = index * 5;
        // A sample can straddle a byte boundary; write it as a little-endian
        // window over up to two bytes.
        out[bit / 8] |= ((value << (bit % 8)) & 0xff) as u8;
        if bit % 8 > 3 {
            out[bit / 8 + 1] |= (value >> (8 - bit % 8)) as u8;
        }
    }
    out
}

/// Standard base64 with padding — what TDLib expects for a `bytes` field.
pub fn base64(data: &[u8]) -> String {
    use ::base64::Engine as _;
    ::base64::engine::general_purpose::STANDARD.encode(data)
}

/// Decodes standard padded or unpadded base64 as used by TDLib `bytes`
/// fields (for example `minithumbnail.data`), ignoring ASCII whitespace.
/// Invalid input is rejected rather than partially displayed — a stray
/// character, padding anywhere but the end, or a last character whose unused
/// low bits are not zero (`Zh==` is not `Zg==`).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    use ::base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    use ::base64::Engine as _;
    const STANDARD_ANY_PADDING: GeneralPurpose = GeneralPurpose::new(
        &::base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    STANDARD_ANY_PADDING.decode(cleaned).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_puts_five_bits_per_sample_little_endian_first() {
        // 0b11111, then 0b00001: bits 0..5 then 5..10.
        let packed = pack_five_bit(&[31, 1]);
        assert_eq!(packed, vec![0b0011_1111, 0b0000_0000]);
        // A sample that straddles the byte boundary lands in both bytes.
        let packed = pack_five_bit(&[0, 31]);
        assert_eq!(packed, vec![0b1110_0000, 0b0000_0011]);
    }

    #[test]
    fn levels_are_resampled_onto_the_fixed_grid() {
        let packed = pack(&[1.0; 7]);
        assert_eq!(packed.len(), (WAVEFORM_SAMPLES * 5).div_ceil(8));
        // Nothing recorded means nothing to draw, not a flat maximum.
        assert!(pack(&[]).is_empty());
    }

    #[test]
    fn loudness_is_clamped_into_five_bits() {
        let quiet = pack(&[0.0; 10]);
        assert!(quiet.iter().all(|b| *b == 0));
        let loud = pack(&[9.0; 10]);
        assert!(loud.iter().any(|b| *b != 0));
    }

    #[test]
    fn base64_matches_the_standard_alphabet_and_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xef]), "/+8=");
    }

    #[test]
    fn base64_decoder_accepts_tdlib_bytes_and_rejects_garbage() {
        assert_eq!(decode_base64("Zm9v"), Some(b"foo".to_vec()));
        assert_eq!(decode_base64("/+8="), Some(vec![0xff, 0xef]));
        assert_eq!(decode_base64("Zg"), Some(b"f".to_vec()));
        assert_eq!(decode_base64("not!base64"), None);
        assert_eq!(decode_base64("A==="), None);
        assert_eq!(decode_base64("Z="), None);
        assert_eq!(decode_base64("Zg==Zg=="), None);
        assert_eq!(decode_base64("Zm9v\nYmFy "), Some(b"foobar".to_vec()));
        assert_eq!(decode_base64(""), Some(Vec::new()));
    }

    /// The last character of a short group carries bits no byte uses; they
    /// must be zero, or two different strings would decode to one value.
    #[test]
    fn base64_decoder_rejects_nonzero_trailing_bits() {
        assert_eq!(decode_base64("Zg=="), Some(b"f".to_vec()));
        assert_eq!(decode_base64("Zh=="), None);
        assert_eq!(decode_base64("Zh"), None);
        assert_eq!(decode_base64("Zm8="), Some(b"fo".to_vec()));
        assert_eq!(decode_base64("Zm9="), None);
        assert_eq!(decode_base64("Zm9"), None);
    }
}
