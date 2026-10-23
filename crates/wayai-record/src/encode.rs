//! JPEG frames, for the live viewer and for recordings.

use jpeg_encoder::{ColorType, Encoder, EncodingError};
use wayai_core::Screenshot;

/// Good enough to read text on screen, far smaller than PNG.
const QUALITY: u8 = 85;

/// Encodes `shot` as a JPEG.
///
/// # Errors
/// Returns the encoder's error; with a valid screenshot that does not happen in practice.
///
/// # Panics
/// Never: screenshot sides are at most `Resolution::MAX_SIDE`, which fits in `u16`.
pub fn jpeg(shot: &Screenshot) -> Result<Vec<u8>, EncodingError> {
    let resolution = shot.resolution();
    let to_u16 = |value: u32| {
        u16::try_from(value).expect("Resolution::MAX_SIDE fits in u16, so every side does")
    };
    let (width, height) = (to_u16(resolution.width()), to_u16(resolution.height()));
    let mut bytes = Vec::new();
    Encoder::new(&mut bytes, QUALITY).encode(shot.rgba(), width, height, ColorType::Rgba)?;
    Ok(bytes)
}
