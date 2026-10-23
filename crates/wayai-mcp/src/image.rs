//! PNG encoding and decoding of screenshots: MCP image content and golden files.

use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use wayai_core::{Resolution, Screenshot};

/// The screenshot as a base64 PNG. Alpha is dropped: the output is always opaque.
pub fn png_base64(shot: &Screenshot) -> Result<String, png::EncodingError> {
    Ok(STANDARD.encode(encode_png(shot)?))
}

/// The screenshot as PNG bytes, RGB without alpha.
pub fn encode_png(shot: &Screenshot) -> Result<Vec<u8>, png::EncodingError> {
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
    Ok(bytes)
}

/// Decodes an 8-bit RGB or RGBA PNG.
pub fn decode_png(bytes: &[u8]) -> Result<Screenshot, String> {
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|err| err.to_string())?;
    let size = reader.output_buffer_size().ok_or("the PNG is too large")?;
    let mut pixels = vec![0; size];
    let info = reader
        .next_frame(&mut pixels)
        .map_err(|err| err.to_string())?;
    pixels.truncate(info.buffer_size());
    let rgba = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => pixels,
        (png::ColorType::Rgb, png::BitDepth::Eight) => pixels
            .chunks_exact(3)
            .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
            .collect(),
        (color, depth) => return Err(format!("unsupported PNG format {color:?} {depth:?}")),
    };
    let resolution = Resolution::new(info.width, info.height).map_err(|err| err.to_string())?;
    Screenshot::new(resolution, rgba).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trips() {
        let size = Resolution::new(2, 1).unwrap();
        let shot = Screenshot::new(size, vec![1, 2, 3, 255, 200, 100, 50, 255]).unwrap();

        let decoded = decode_png(&encode_png(&shot).unwrap()).unwrap();

        assert_eq!(decoded, shot);
    }
}
