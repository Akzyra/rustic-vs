//! Embeds the app icon into the Windows executable.

use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

/// same file as the window icon in `src/ui/mod.rs`
const ICON_PNG: &str = "assets/temp.png";
const ICON_ICO: &str = "icon.ico";

/// ICO header: reserved, type 1 (icon), one image
const ICO_HEADER: [u8; 6] = [0, 0, 1, 0, 1, 0];
const ICO_HEADER_SIZE: u32 = 6;
const ICO_ENTRY_SIZE: u32 = 16;
/// a size byte of 0 means 256 pixels
const ICO_MAX_SIZE: u32 = 256;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
/// width and height in the IHDR chunk, big endian
const PNG_WIDTH_OFFSET: usize = 16;
const PNG_HEIGHT_OFFSET: usize = 20;
const PNG_COLOR_PLANES: u16 = 1;
const PNG_BITS_PER_PIXEL: u16 = 32;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ICON_PNG}");
    // the resource compiler only exists for Windows targets
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let png = fs::read(ICON_PNG)?;
    let ico = PathBuf::from(env::var("OUT_DIR")?).join(ICON_ICO);
    fs::write(&ico, png_to_ico(&png)?)?;
    let ico = ico.to_str().ok_or("icon path is not UTF-8")?;
    winresource::WindowsResource::new()
        .set_icon(ico)
        .compile()?;
    Ok(())
}

/// ICO with the PNG as its only image, supported since Windows Vista.
fn png_to_ico(png: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    if !png.starts_with(&PNG_SIGNATURE) {
        return Err(format!("{ICON_PNG} is not a PNG").into());
    }
    let dimension = |offset: usize| -> Result<u8, Box<dyn Error>> {
        let bytes = png
            .get(offset..offset + 4)
            .ok_or("PNG header is too short")?;
        let size = u32::from_be_bytes(bytes.try_into()?);
        match size {
            ICO_MAX_SIZE => Ok(0),
            1..ICO_MAX_SIZE => Ok(u8::try_from(size)?),
            _ => Err(format!("icon is {size} pixels, at most {ICO_MAX_SIZE} fit").into()),
        }
    };
    let width = dimension(PNG_WIDTH_OFFSET)?;
    let height = dimension(PNG_HEIGHT_OFFSET)?;
    let data_size = u32::try_from(png.len())?;
    let data_offset = ICO_HEADER_SIZE + ICO_ENTRY_SIZE;

    let mut ico = ICO_HEADER.to_vec();
    // width, height, palette size, reserved
    ico.extend([width, height, 0, 0]);
    ico.extend(PNG_COLOR_PLANES.to_le_bytes());
    ico.extend(PNG_BITS_PER_PIXEL.to_le_bytes());
    ico.extend(data_size.to_le_bytes());
    ico.extend(data_offset.to_le_bytes());
    ico.extend(png);
    Ok(ico)
}
