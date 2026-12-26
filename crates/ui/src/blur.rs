//! The soft picture behind a page. GPUI has no blur filter, so it is made once.
use std::sync::Arc;

use anyhow::{Context, Result};
use gpui_kit::{RenderImage, SvgRenderer};
use image::{Frame, RgbaImage, imageops};

/// Few pixels are enough for something this soft, and quick to blur.
const WIDTH: u32 = 160;
const HEIGHT: u32 = 90;
/// 80 pixels at the size of a window.
const SOFTNESS: f32 = 9.;

pub fn blurred(bytes: &[u8], svg: &SvgRenderer) -> Result<Arc<RenderImage>> {
    let picture = match image::load_from_memory(bytes) {
        Ok(picture) => picture.into_rgba8(),
        // A generated cover. Drawn pictures are BGRA already.
        Err(_) => {
            let drawn = svg.render_single_frame(bytes, 0.5)?;
            let size = drawn.size(0);
            let pixels = drawn.as_bytes(0).context("nothing was drawn")?.to_vec();
            let mut picture = RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels).context("an odd size")?;
            swap_red_and_blue(&mut picture);
            picture
        }
    };
    // The middle part with the shape of the space it fills
    let (width, height) = picture.dimensions();
    let part = height.min(width * HEIGHT / WIDTH).max(1);
    let middle = imageops::crop_imm(&picture, 0, (height - part) / 2, width, part).to_image();
    let small = imageops::resize(&middle, WIDTH, HEIGHT, imageops::FilterType::Triangle);
    let soft = imageops::blur(&small, SOFTNESS);
    let mut large = imageops::resize(&soft, WIDTH * 4, HEIGHT * 4, imageops::FilterType::CatmullRom);
    swap_red_and_blue(&mut large);
    Ok(Arc::new(RenderImage::new(vec![Frame::new(large)])))
}
fn swap_red_and_blue(picture: &mut RgbaImage) {
    picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
}
