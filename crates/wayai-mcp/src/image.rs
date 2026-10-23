//! Screenshot encoding for MCP image content.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use wayai_core::Screenshot;

/// The screenshot as a base64 PNG. Alpha is dropped: the output is always opaque.
pub fn png_base64(shot: &Screenshot) -> Result<String, png::EncodingError> {
    let rgb: Vec<u8> = shot
        .rgba()
        .chunks_exact(4)
        .flat_map(|pixel| &pixel[..3])
        .copied()
        .collect();
    let mut bytes = Vec::new();
    let size = shot.resolution();
    let mut encoder = png::Encoder::new(&mut bytes, size.width(), size.height());
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    Ok(STANDARD.encode(bytes))
}
