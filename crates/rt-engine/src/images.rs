// SPDX-License-Identifier: AGPL-3.0-or-later

//! Copies of attached images that backends can read.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader};

/// Largest image we decode for a thumbnail, to bound memory.
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// The type of an image from its first bytes.
pub fn sniff(bytes: &[u8]) -> &'static str {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => "image/png",
        Ok(ImageFormat::Jpeg) => "image/jpeg",
        Ok(ImageFormat::Gif) => "image/gif",
        Ok(ImageFormat::WebP) => "image/webp",
        _ => "application/octet-stream",
    }
}

/// An attached image as a backend takes it: PNG or JPEG no larger than
/// `px` on its longest side. Backends decode only some formats and resize
/// to a few hundred pixels anyway, so anything else is converted and huge
/// photos are shrunk rather than sent whole.
pub fn for_model(bytes: &[u8], px: u32) -> Result<(&'static str, Vec<u8>), String> {
    let mime = sniff(bytes);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if matches!(mime, "image/png" | "image/jpeg")
        && let Ok((w, h)) = reader.into_dimensions()
        && w <= px
        && h <= px
    {
        return Ok((mime, bytes.to_vec()));
    }
    reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let img = if img.width() > px || img.height() > px {
        img.resize(px, px, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 255);
    if transparent {
        DynamicImage::ImageRgba8(img.to_rgba8())
            .write_to(&mut out, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(("image/png", out.into_inner()))
    } else {
        let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
        enc.encode_image(&rgb).map_err(|e| e.to_string())?;
        Ok(("image/jpeg", out.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32, alpha: u8) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 40, alpha]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn model_copies_are_png_or_jpeg_and_bounded() {
        let small = png(40, 30, 255);
        assert_eq!(for_model(&small, 2048).unwrap(), ("image/png", small));
        let (mime, big) = for_model(&png(3000, 1000, 255), 2048).unwrap();
        assert_eq!(mime, "image/jpeg");
        let back = image::load_from_memory(&big).unwrap();
        assert_eq!((back.width(), back.height()), (2048, 683));
        let mut webp = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([1, 2, 3, 100]),
        ))
        .write_to(&mut webp, ImageFormat::WebP)
        .unwrap();
        assert_eq!(for_model(&webp.into_inner(), 2048).unwrap().0, "image/png");
    }
}
