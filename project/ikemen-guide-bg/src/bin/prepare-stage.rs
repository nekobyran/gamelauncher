//! Convert a contiguous, full-frame SFF v2 background for mobile Wine.
//! Layout and raw RGBA decoding follow Ikemen GO v1.0.0 src/image.go.
use image::{imageops, ImageFormat};
use std::{
    env,
    error::Error,
    fs,
    io::{BufWriter, Write},
};

fn word(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

fn put(b: &mut [u8], at: usize, value: usize) {
    b[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let data = fs::read(args.next().ok_or("input SFF required")?)?;
    let output = args.next().ok_or("output SFF required")?;
    let (table, count, local) = (word(&data, 36), word(&data, 40), word(&data, 52));
    if !data.starts_with(b"ElecbyteSpr")
        || data[15] != 2
        || table + count * 28 != local
        || word(&data, 48) != 0
        || word(&data, 64) != 0
    {
        return Err("expected an independent true-color animation bank".into());
    }
    let mut headers = data[..local].to_vec();
    let mut size = 0;
    for entry in headers[table..].chunks_exact_mut(28) {
        if entry[14..16] != [12, 32] || word(entry, 24) != 0 {
            return Err("expected local 32-bit PNG frames".into());
        }
        for at in [4, 6, 8, 10] {
            let n = i16::from_le_bytes(entry[at..at + 2].try_into()?);
            if n % 2 != 0 {
                return Err("non-integral scaled frame geometry".into());
            }
            entry[at..at + 2].copy_from_slice(&(n / 2).to_le_bytes());
        }
        let dimensions = word(entry, 4);
        let length = (dimensions & 65535) * (dimensions >> 16) * 4;
        entry[14] = 0;
        put(entry, 16, size);
        put(entry, 20, length);
        size += length;
    }
    put(&mut headers, 56, size);
    put(&mut headers, 60, local + size);
    let mut out = BufWriter::new(fs::File::create_new(output)?);
    out.write_all(&headers)?;
    for entry in data[table..local].chunks_exact(28) {
        let start = local + word(entry, 16);
        let png = &data[start + 4..start + word(entry, 20)];
        let frame = image::load_from_memory_with_format(png, ImageFormat::Png)?.into_rgba8();
        let (w, h) = frame.dimensions();
        if word(entry, 4) != (w | (h << 16)) as usize {
            return Err("SFF geometry mismatch".into());
        }
        let result = imageops::resize(&frame, w / 2, h / 2, imageops::FilterType::Triangle);
        out.write_all(result.as_raw())?;
    }
    out.flush()?;
    println!("{count} frames, {size} raw bytes");
    Ok(())
}
