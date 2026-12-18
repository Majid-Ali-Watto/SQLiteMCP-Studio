//! The app icon, embedded in the binary, for the window and the tray.

/// RGBA pixels of a square icon.
pub struct Rgba {
    pub size: u32,
    pub pixels: Vec<u8>,
}

const ICON_32: &[u8] = include_bytes!("../../assets/icons/32x32.png");
const ICON_64: &[u8] = include_bytes!("../../assets/icons/64x64.png");
const ICON_128: &[u8] = include_bytes!("../../assets/icons/128x128.png");

/// The icon in the sizes desktops usually ask for, smallest first.
pub fn sizes() -> Vec<Rgba> {
    [ICON_32, ICON_64, ICON_128]
        .into_iter()
        .filter_map(|bytes| decode(bytes).ok())
        .collect()
}

fn decode(bytes: &[u8]) -> Result<Rgba, png::DecodingError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    let pixels = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[g, a]| [g, g, g, a])
            .collect(),
        _ => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
    };
    Ok(Rgba {
        size: info.width,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_icons_decode() {
        let icons = super::sizes();
        assert_eq!(icons.len(), 3);
        for i in icons {
            assert_eq!(i.pixels.len() as u32, i.size * i.size * 4);
        }
    }
}
