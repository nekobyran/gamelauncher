//! Separate transparent 2x2 atlases. Negative IDs face left in the sheet.
use std::{env, error::Error, fs, path::PathBuf};
use image::imageops;

fn main() -> Result<(), Box<dyn Error>> {
    let input = PathBuf::from(env::args_os().nth(1).ok_or("atlas directory required")?);
    let output = input.join("tiles");
    fs::create_dir_all(&output)?;
    let manifest = fs::read_to_string(input.join("layout.txt"))?;
    for (i, line) in manifest.lines().enumerate() {
        let atlas = image::open(input.join(format!("{:02}.png", i + 1)))?.into_rgba8();
        let w = atlas.width() / 2;
        let h = atlas.height() / 2;
        for (index, field) in line.split_whitespace().enumerate() {
            let id = field.parse::<i32>()?;
            let x = index as u32 % 2 * w;
            let y = index as u32 / 2 * h;
            let mut tile = imageops::crop_imm(&atlas, x, y, w, h).to_image();
            if id < 0 {
                imageops::flip_horizontal_in_place(&mut tile);
            }
            tile.save(output.join(format!("{:03}.png", id.abs())))?;
        }
    }
    Ok(())
}
