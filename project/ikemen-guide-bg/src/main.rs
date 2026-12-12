//! Bake the two selection panels once from the motif's background.
//! SFF v2 layout follows Ikemen GO v1.0.0 src/image.go.
use image::{imageops, ImageFormat};
use std::{env, error::Error, fs, io::Cursor};

fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn put(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

fn main() -> Result<(), Box<dyn Error>> {
    let file = env::args_os().nth(1).ok_or("SFF path required")?;
    let mut data = fs::read(&file)?;
    let (table, count, local) = (word(&data, 36), word(&data, 40), word(&data, 52));
    let end = table + count * 28;
    if end != local || word(&data, 60) != data.len() || word(&data, 64) != 0 {
        return Err("Expected contiguous SFF v2 sprite headers and local data".into());
    }
    let art = data[table..end].chunks_exact(28)
        .find(|entry| word(entry, 0) == 900 && entry[14] == 11)
        .ok_or("Missing 900,0 RGB background")?;
    let offset = local + word(art, 16);
    let png = &data[offset + 4..offset + word(art, 20)];
    let source = image::load_from_memory_with_format(png, ImageFormat::Png)?.into_rgb8();
    let strip = imageops::crop_imm(&source, 0, 401, 1280, 319).to_image();
    let blurred = imageops::blur(&strip, 11.0);
    let mut headers = Vec::new();
    for (number, x) in [(0, 16), (1, 648)] {
        let panel = imageops::crop_imm(&blurred, x, 36, 616, 275).to_image();
        let mut payload = Cursor::new(Vec::new());
        panel.write_to(&mut payload, ImageFormat::Png)?;
        let mut header = [0; 28];
        put(&mut header, 0, 905 | (number << 16));
        put(&mut header, 4, 616 | (275 << 16));
        header[14] = 11;
        header[15] = 24;
        put(&mut header, 16, data.len() - local);
        put(&mut header, 20, payload.get_ref().len() + 4);
        headers.extend_from_slice(&header);
        data.extend_from_slice(&(616u32 * 275 * 3).to_le_bytes());
        data.extend_from_slice(payload.get_ref());
    }
    let length = data.len();
    put(&mut data, 40, count + 2);
    put(&mut data, 52, local + headers.len());
    put(&mut data, 56, length - local);
    put(&mut data, 60, length + headers.len());
    data.splice(end..end, headers);
    fs::write(file, data)?;
    Ok(())
}
