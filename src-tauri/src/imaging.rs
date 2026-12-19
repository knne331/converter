//! Image decoding, resizing, encoding and thumbnails.

use crate::error::AppError;
use crate::ffmpeg::{ffmpeg_path, hidden_command};
use crate::formats::normalize_format;
use crate::types::Settings;
use base64::Engine as _;
use image::codecs::avif::{AvifEncoder, ColorSpace};
use image::codecs::gif::GifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngDecoder, PngEncoder};
use image::imageops::FilterType as ResizeFilter;
use image::metadata::Orientation;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, RgbImage,
    RgbaImage,
};
use moxcms::{ColorProfile, Layout, TransformOptions};
use std::ffi::OsString;
use std::io::{Cursor, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};

const BASE64: base64::engine::general_purpose::GeneralPurpose = base64::engine::general_purpose::STANDARD;
const ICO_ERROR: &str = "Das ICO-Bild konnte nicht gelesen werden. Möglicherweise ist es beschädigt.";
const IMAGE_READ_ERROR: &str = "Das Bild konnte nicht gelesen werden. Möglicherweise ist es beschädigt.";

/// Image inputs that are decoded with FFmpeg first (same list as Mini Converter).
const FFMPEG_IMAGE_INPUTS: &[&str] = &[
    "bmp", "tga", "psd", "qoi", "pcx", "ppm", "pgm", "pbm", "exr", "hdr", "sgi", "dds", "dpx",
    "jp2", "jls", "pfm", "pam", "wbmp", "xbm", "xpm", "xwd", "fits",
];

/// Formats encoded by FFmpeg from raw RGBA pixels: (codec, pixel format with alpha, pixel format without alpha, keep alpha).
fn ffmpeg_encoder(target: &str) -> Option<(&'static str, &'static str, &'static str, bool)> {
    match target {
        "bmp" => Some(("bmp", "bgra", "bgr24", true)),
        "tga" => Some(("targa", "bgra", "bgr24", true)),
        "qoi" => Some(("qoi", "rgba", "rgb24", true)),
        "pcx" => Some(("pcx", "rgb24", "rgb24", false)),
        "ppm" => Some(("ppm", "rgb24", "rgb24", false)),
        "exr" => Some(("exr", "gbrapf32le", "gbrpf32le", true)),
        "sgi" => Some(("sgi", "rgba", "rgb24", true)),
        "dpx" => Some(("dpx", "rgba", "rgb24", true)),
        "jp2" => Some(("jpeg2000", "rgba", "rgb24", true)),
        _ => None,
    }
}

pub struct LoadedImage {
    pub image: DynamicImage,
    pub has_alpha: bool,
    pub icc_profile: Option<Vec<u8>>,
}

/// True for 16-bit integer and 32-bit float images; such images keep 16-bit
/// samples in PNG, TIFF and PDF instead of being reduced to 8 bit.
pub fn is_high_bit_depth(image: &DynamicImage) -> bool {
    matches!(
        image,
        DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_)
            | DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageRgb32F(_)
            | DynamicImage::ImageRgba32F(_)
    )
}

fn native_u16_bytes(samples: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_ne_bytes());
    }
    bytes
}

fn decode_heif(path: &Path, format: &str) -> Result<LoadedImage, AppError> {
    let bytes = std::fs::read(path).map_err(|error| AppError::other(error.to_string()))?;
    let decoded = heifer::decode_srgb_rgba8(&bytes, &heifer::Options::default()).map_err(|error| {
        if format == "heic" {
            AppError::user("Das HEIC-Bild konnte nicht gelesen werden. Möglicherweise ist es beschädigt.")
        } else {
            AppError::other(format!("AVIF decode failed: {error}"))
        }
    })?;
    let has_alpha = decoded.has_alpha;
    let width = decoded.width;
    let height = decoded.height;
    let image = RgbaImage::from_raw(width, height, decoded.data)
        .ok_or_else(|| AppError::other("Invalid HEIF image buffer"))?;
    Ok(LoadedImage {
        image: DynamicImage::ImageRgba8(image),
        has_alpha,
        icc_profile: None,
    })
}

/// Rasterize an SVG at 192 DPI (2x), like the previous image pipeline.
fn decode_svg(path: &Path) -> Result<LoadedImage, AppError> {
    let data = std::fs::read(path).map_err(|error| AppError::other(error.to_string()))?;
    let mut options = resvg::usvg::Options::default();
    options.resources_dir = path.parent().map(Path::to_path_buf);
    let fontdb = resvg::usvg::FontdbResolver::system();
    let resolvers = resvg::usvg::Resolvers {
        font: &fontdb,
        ..resvg::usvg::Resolvers::default()
    };
    let tree = resvg::usvg::Tree::from_data(&data, &options, &resolvers)
        .map_err(|error| AppError::other(format!("SVG decode failed: {error}")))?;
    let size = tree.size().to_int_size();
    let scale = 2.0f32;
    let width = ((size.width() as f32) * scale).round().max(1.0) as u32;
    let height = ((size.height() as f32) * scale).round().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| AppError::other("Invalid SVG dimensions"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let pixels = pixmap.take_demultiplied();
    let image = RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| AppError::other("Invalid SVG image buffer"))?;
    Ok(LoadedImage {
        image: DynamicImage::ImageRgba8(image),
        has_alpha: true,
        icc_profile: None,
    })
}

fn decode_png_bytes(bytes: &[u8]) -> Result<LoadedImage, AppError> {
    let mut decoder = PngDecoder::new(Cursor::new(bytes))
        .map_err(|_| AppError::user(IMAGE_READ_ERROR))?;
    let icc_profile = decoder.icc_profile().ok().flatten();
    let has_alpha = decoder.color_type().has_alpha();
    let image = DynamicImage::from_decoder(decoder).map_err(|_| AppError::user(IMAGE_READ_ERROR))?;
    Ok(LoadedImage {
        image,
        has_alpha,
        icc_profile,
    })
}

/// Decode the first frame of an image with FFmpeg into a PNG buffer and load it.
fn decode_ffmpeg_image(path: &Path) -> Result<LoadedImage, AppError> {
    let ffmpeg = ffmpeg_path().map_err(|_| AppError::user(IMAGE_READ_ERROR))?;
    let output = hidden_command(&ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-i",
        ])
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| AppError::user(IMAGE_READ_ERROR))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(AppError::user(IMAGE_READ_ERROR));
    }
    decode_png_bytes(&output.stdout)
}

fn u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn i32_le(bytes: &[u8], offset: usize) -> Option<i32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Decode the largest image inside an ICO file (PNG entries or BMP/DIB entries).
fn decode_ico(path: &Path) -> Result<LoadedImage, AppError> {
    let buffer = std::fs::read(path).map_err(|_| AppError::user(ICO_ERROR))?;
    if buffer.len() < 6 || u16_le(&buffer, 0) != Some(0) || u16_le(&buffer, 2) != Some(1) {
        return Err(AppError::user(ICO_ERROR));
    }
    let count = u16_le(&buffer, 4).unwrap_or(0) as usize;
    if count < 1 {
        return Err(AppError::user(ICO_ERROR));
    }
    let mut entries: Vec<(u32, u32, usize, usize)> = Vec::new();
    for index in 0..count {
        let base = 6 + index * 16;
        if base + 16 > buffer.len() {
            break;
        }
        let width = if buffer[base] == 0 { 256 } else { u32::from(buffer[base]) };
        let height = if buffer[base + 1] == 0 { 256 } else { u32::from(buffer[base + 1]) };
        let size = u32_le(&buffer, base + 8).unwrap_or(0) as usize;
        let offset = u32_le(&buffer, base + 12).unwrap_or(0) as usize;
        if size > 0 && offset.checked_add(size).is_some_and(|end| end <= buffer.len()) {
            entries.push((width, height, size, offset));
        }
    }
    if entries.is_empty() {
        return Err(AppError::user(ICO_ERROR));
    }
    entries.sort_by(|a, b| (b.0 * b.1).cmp(&(a.0 * a.1)));

    for (_, _, size, offset) in entries {
        let data = &buffer[offset..offset + size];
        if data.len() >= 8 && data[0..4] == [0x89, 0x50, 0x4e, 0x47] {
            if let Ok(loaded) = decode_png_bytes(data) {
                return Ok(loaded);
            }
            continue;
        }
        if data.len() >= 40 {
            let header_size = u32_le(data, 0).unwrap_or(0) as usize;
            let width = i32_le(data, 4).unwrap_or(0);
            let raw_height = i32_le(data, 8).unwrap_or(0);
            let bit_count = u16_le(data, 14).unwrap_or(0);
            let compression = u32_le(data, 16).unwrap_or(0);
            let colors_used = u32_le(data, 32).unwrap_or(0);
            let height = raw_height.abs() / 2;
            if width <= 0 || height <= 0 || bit_count == 0 {
                continue;
            }
            let mut dib = data.to_vec();
            let fixed_height = if raw_height < 0 { -height } else { height };
            dib[8..12].copy_from_slice(&fixed_height.to_le_bytes());
            let palette_size = if bit_count <= 8 {
                let colors = if colors_used == 0 { 1u32 << bit_count } else { colors_used };
                (colors as usize).saturating_mul(4)
            } else {
                0
            };
            let mask_size = if compression == 3 && header_size == 40 { 12 } else { 0 };
            let pixel_offset = 14usize
                .saturating_add(header_size)
                .saturating_add(palette_size)
                .saturating_add(mask_size);
            let mut bmp = vec![0u8; 14 + dib.len()];
            bmp[0..2].copy_from_slice(b"BM");
            let bmp_len = bmp.len() as u32;
            bmp[2..6].copy_from_slice(&bmp_len.to_le_bytes());
            let pixel_offset_u32 = pixel_offset as u32;
            bmp[10..14].copy_from_slice(&pixel_offset_u32.to_le_bytes());
            bmp[14..].copy_from_slice(&dib);
            if let Ok(image) = image::load_from_memory_with_format(&bmp, ImageFormat::Bmp) {
                let has_alpha = image.color().has_alpha();
                return Ok(LoadedImage {
                    image,
                    has_alpha,
                    icc_profile: None,
                });
            }
        }
    }
    Err(AppError::user(ICO_ERROR))
}

fn decode_raster(path: &Path) -> Result<LoadedImage, AppError> {
    let decoded = (|| -> Result<LoadedImage, image::ImageError> {
        let reader = ImageReader::open(path)?.with_guessed_format()?;
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
        let icc_profile = decoder.icc_profile().ok().flatten();
        let mut image = DynamicImage::from_decoder(decoder)?;
        image.apply_orientation(orientation);
        let has_alpha = image.color().has_alpha();
        Ok(LoadedImage {
            image,
            has_alpha,
            icc_profile,
        })
    })();

    decoded.map_err(|error| AppError::other(error.to_string()))
}

/// Decode any supported input image. HEIC/AVIF use heifer, SVG uses resvg,
/// ICO is decoded directly and exotic formats are decoded with FFmpeg.
pub fn decode_input_image(path: &Path, format: &str) -> Result<LoadedImage, AppError> {
    let input = normalize_format(format);
    match input.as_str() {
        "heic" | "avif" => decode_heif(path, &input),
        "svg" => decode_svg(path),
        "ico" => decode_ico(path),
        other if FFMPEG_IMAGE_INPUTS.contains(&other) => decode_ffmpeg_image(path),
        _ => decode_raster(path),
    }
}

/// True when a JPEG can be embedded into a PDF without re-encoding:
/// no rotation, no resizing and an sRGB or grayscale color space.
pub fn jpeg_is_direct(path: &Path) -> bool {
    let Ok(reader) = ImageReader::open(path).and_then(|reader| reader.with_guessed_format()) else {
        return false;
    };
    let Ok(mut decoder) = reader.into_decoder() else {
        return false;
    };
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    matches!(decoder.color_type(), image::ColorType::L8 | image::ColorType::Rgb8)
        && orientation == Orientation::NoTransforms
}

/// Downscale to `max_width` while keeping the aspect ratio; never enlarges.
pub fn fit_width(image: &DynamicImage, max_width: Option<u32>) -> Option<DynamicImage> {
    let target = max_width?;
    if target == 0 || image.width() <= target {
        return None;
    }
    let height = ((image.height() as f64) * (target as f64) / (image.width() as f64))
        .round()
        .max(1.0) as u32;
    Some(image.resize_exact(target, height, ResizeFilter::Lanczos3))
}

/// Flatten transparency onto a white background for JPEG output.
pub fn flatten_white(image: &DynamicImage) -> RgbImage {
    let rgba = image.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (target, source) in out.pixels_mut().zip(rgba.pixels()) {
        let alpha = u32::from(source[3]);
        let inverse = 255 - alpha;
        let mix = |channel: u8| -> u8 {
            ((u32::from(channel) * alpha + 255 * inverse + 127) / 255) as u8
        };
        *target = image::Rgb([mix(source[0]), mix(source[1]), mix(source[2])]);
    }
    out
}

fn inject_icc_profile(jpeg: &mut Vec<u8>, icc: &[u8]) {
    if icc.is_empty() || jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return;
    }
    const MAX_CHUNK: usize = 65_519;
    let total = icc.len().div_ceil(MAX_CHUNK);
    if total > 255 {
        return;
    }
    let mut segments = Vec::with_capacity(icc.len() + total * 18);
    for (index, chunk) in icc.chunks(MAX_CHUNK).enumerate() {
        let length = (16 + chunk.len()) as u16;
        segments.extend_from_slice(&[0xFF, 0xE2]);
        segments.extend_from_slice(&length.to_be_bytes());
        segments.extend_from_slice(b"ICC_PROFILE\0");
        segments.push((index + 1) as u8);
        segments.push(total as u8);
        segments.extend_from_slice(chunk);
    }
    // Insert after the JFIF APP0 segment when present, otherwise right after SOI.
    let mut pos = 2usize;
    if jpeg.len() >= 6 && jpeg[2] == 0xFF && jpeg[3] == 0xE0 {
        let app0_len = u16::from_be_bytes([jpeg[4], jpeg[5]]) as usize;
        if 2 + 2 + app0_len <= jpeg.len() {
            pos = 2 + 2 + app0_len;
        }
    }
    jpeg.splice(pos..pos, segments);
}

/// Encode JPEG with FFmpeg's MJPEG encoder in 4:4:4 chroma subsampling (high quality)
/// and embed the ICC profile. Falls back to the `image` crate encoder on failure.
pub fn encode_jpeg(image: &DynamicImage, quality: u8, icc_profile: Option<&[u8]>) -> Result<Vec<u8>, AppError> {
    let rgb = flatten_white(image);
    let quality = quality.clamp(1, 100);
    if let Ok(ffmpeg) = ffmpeg_path() {
        let qscale = (((100 - quality) as f64) * 0.29).round() as i32 + 1;
        let qscale = qscale.clamp(1, 31).to_string();
        let size = format!("{}x{}", rgb.width(), rgb.height());
        let child = hidden_command(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgb24",
                "-video_size",
                &size,
                "-i",
                "pipe:0",
                "-frames:v",
                "1",
                "-c:v",
                "mjpeg",
                "-pix_fmt",
                "yuvj444p",
                "-q:v",
                &qscale,
                "-f",
                "image2pipe",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        if let Ok(mut child) = child {
            let raw = rgb.into_raw();
            let writer = std::thread::spawn(move || {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&raw);
                }
                child.wait_with_output()
            });
            if let Ok(Ok(output)) = writer.join() {
                if output.status.success() && output.stdout.len() > 4 {
                    let mut encoded = output.stdout;
                    if let Some(icc) = icc_profile.filter(|icc| !icc.is_empty()) {
                        inject_icc_profile(&mut encoded, icc);
                    }
                    return Ok(encoded);
                }
            }
            // Fall through to the image crate encoder when FFmpeg cannot encode.
            return encode_jpeg_fallback(image, quality, icc_profile);
        }
    }
    encode_jpeg_fallback(image, quality, icc_profile)
}

fn encode_jpeg_fallback(image: &DynamicImage, quality: u8, icc_profile: Option<&[u8]>) -> Result<Vec<u8>, AppError> {
    let rgb = flatten_white(image);
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
    if let Some(icc) = icc_profile.filter(|icc| !icc.is_empty()) {
        encoder
            .set_icc_profile(icc.to_vec())
            .map_err(|error| AppError::other(error.to_string()))?;
    }
    encoder
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|error| AppError::other(error.to_string()))?;
    Ok(out)
}

pub fn encode_png(image: &DynamicImage, has_alpha: bool, icc_profile: Option<&[u8]>) -> Result<Vec<u8>, AppError> {
    let mut out = Vec::new();
    let mut encoder = PngEncoder::new_with_quality(&mut out, CompressionType::Best, PngFilter::Adaptive);
    if let Some(icc) = icc_profile.filter(|icc| !icc.is_empty()) {
        encoder
            .set_icc_profile(icc.to_vec())
            .map_err(|error| AppError::other(error.to_string()))?;
    }
    if is_high_bit_depth(image) {
        if has_alpha {
            let rgba = image.to_rgba16();
            let bytes = native_u16_bytes(rgba.as_raw());
            encoder
                .write_image(
                    &bytes,
                    rgba.width(),
                    rgba.height(),
                    ExtendedColorType::Rgba16,
                )
                .map_err(|error| AppError::other(error.to_string()))?;
        } else {
            let rgb = image.to_rgb16();
            let bytes = native_u16_bytes(rgb.as_raw());
            encoder
                .write_image(&bytes, rgb.width(), rgb.height(), ExtendedColorType::Rgb16)
                .map_err(|error| AppError::other(error.to_string()))?;
        }
    } else if has_alpha {
        let rgba = image.to_rgba8();
        encoder
            .write_image(
                rgba.as_raw(),
                rgba.width(),
                rgba.height(),
                ExtendedColorType::Rgba8,
            )
            .map_err(|error| AppError::other(error.to_string()))?;
    } else {
        let rgb = image.to_rgb8();
        encoder
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .map_err(|error| AppError::other(error.to_string()))?;
    }
    Ok(out)
}

/// Lossless LZW TIFF with ICC profile and 8- or 16-bit samples.
fn encode_tiff(image: &DynamicImage, has_alpha: bool, icc_profile: Option<&[u8]>) -> Result<Vec<u8>, AppError> {
    use tiff::encoder::colortype::{RGB16, RGB8, RGBA16, RGBA8};
    use tiff::encoder::{Compression, TiffEncoder};
    use tiff::tags::Tag;

    let wide = is_high_bit_depth(image);
    let icc = icc_profile.filter(|icc| !icc.is_empty());
    let width = image.width();
    let height = image.height();
    let mut cursor = Cursor::new(Vec::new());
    let result = (|| -> Result<(), AppError> {
        let mut encoder = TiffEncoder::new(&mut cursor)
            .map_err(|error| AppError::other(error.to_string()))?
            .with_compression(Compression::Lzw);
        macro_rules! write_tiff {
            ($ty:ty, $data:expr) => {{
                let mut img = encoder
                    .new_image::<$ty>(width, height)
                    .map_err(|error| AppError::other(error.to_string()))?;
                if let Some(icc) = icc {
                    img.encoder()
                        .write_tag(Tag::IccProfile, icc)
                        .map_err(|error| AppError::other(error.to_string()))?;
                }
                img.write_data($data.as_raw())
                    .map_err(|error| AppError::other(error.to_string()))?;
            }};
        }
        match (wide, has_alpha) {
            (true, true) => write_tiff!(RGBA16, image.to_rgba16()),
            (true, false) => write_tiff!(RGB16, image.to_rgb16()),
            (false, true) => write_tiff!(RGBA8, image.to_rgba8()),
            (false, false) => write_tiff!(RGB8, image.to_rgb8()),
        }
        Ok(())
    })();
    result?;
    Ok(cursor.into_inner())
}

/// Insert an ICC profile into a WebP RIFF container (VP8X flag + ICCP chunk).
fn with_webp_icc(data: &[u8], icc: &[u8]) -> Option<Vec<u8>> {
    if icc.is_empty() || data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WEBP" {
        return None;
    }
    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    let mut pos = 12usize;
    while pos + 8 <= data.len() {
        let fourcc: [u8; 4] = data[pos..pos + 4].try_into().ok()?;
        let size = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().ok()?) as usize;
        let start = pos + 8;
        let end = start.checked_add(size)?;
        if end > data.len() {
            return None;
        }
        if &fourcc != b"ICCP" {
            chunks.push((fourcc, data[start..end].to_vec()));
        }
        pos = end + (size & 1);
    }
    if chunks.is_empty() {
        return None;
    }
    let (mut width, mut height, mut alpha) = (0u32, 0u32, false);
    let existing_vp8x = chunks.iter().position(|(fourcc, _)| fourcc == b"VP8X");
    if let Some(index) = existing_vp8x {
        let payload = &chunks[index].1;
        if payload.len() < 10 {
            return None;
        }
        alpha = payload[0] & 0x10 != 0;
        width = 1 + u32::from_le_bytes([payload[4], payload[5], payload[6], 0]);
        height = 1 + u32::from_le_bytes([payload[7], payload[8], payload[9], 0]);
    } else {
        for (fourcc, payload) in &chunks {
            if fourcc == b"VP8L" && payload.len() >= 5 {
                let bits = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
                width = 1 + (bits & 0x3FFF);
                height = 1 + ((bits >> 14) & 0x3FFF);
                alpha = (bits >> 28) & 1 == 1;
                break;
            }
            if fourcc == b"VP8 " && payload.len() >= 10 && payload[3..6] == [0x9d, 0x01, 0x2a] {
                width = u32::from(u16::from_le_bytes([payload[6], payload[7]]) & 0x3FFF);
                height = u32::from(u16::from_le_bytes([payload[8], payload[9]]) & 0x3FFF);
                break;
            }
        }
    }
    if width == 0 || height == 0 {
        return None;
    }
    let mut flags = 0x20u8;
    if alpha {
        flags |= 0x10;
    }
    let mut vp8x_payload = vec![flags, 0, 0, 0];
    vp8x_payload.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    vp8x_payload.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    let mut ordered: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(chunks.len() + 2);
    ordered.push((*b"VP8X", vp8x_payload));
    if let Some(index) = existing_vp8x {
        let (_, old_payload) = chunks[index].clone();
        let mut merged = ordered.remove(0).1;
        merged[0] |= old_payload[0] & 0x3F & !0x20;
        ordered.push((*b"VP8X", merged));
    }
    ordered.push((*b"ICCP", icc.to_vec()));
    for (fourcc, payload) in chunks {
        if fourcc != *b"VP8X" {
            ordered.push((fourcc, payload));
        }
    }
    let mut out = Vec::with_capacity(data.len() + icc.len() + 32);
    out.extend_from_slice(b"RIFF");
    let riff_size = 4usize
        + ordered
            .iter()
            .map(|(_, payload)| 8 + payload.len() + (payload.len() & 1))
            .sum::<usize>();
    if riff_size > u32::MAX as usize {
        return None;
    }
    out.extend_from_slice(&(riff_size as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    for (fourcc, payload) in ordered {
        out.extend_from_slice(&fourcc);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
        if payload.len() & 1 == 1 {
            out.push(0);
        }
    }
    Some(out)
}

fn encode_gif(image: &DynamicImage) -> Result<Vec<u8>, AppError> {
    let rgba = image.to_rgba8();
    let mut out = Vec::new();
    GifEncoder::new(&mut out)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|error| AppError::other(error.to_string()))?;
    Ok(out)
}

/// ICO with one PNG-compressed 8-bit RGBA entry, sized to at most 256×256 px.
fn encode_ico(image: &DynamicImage) -> Result<Vec<u8>, AppError> {
    let resized = if image.width() > 256 || image.height() > 256 {
        Some(image.resize(256, 256, ResizeFilter::Lanczos3))
    } else {
        None
    };
    let source = resized.as_ref().unwrap_or(image);
    let rgba = source.to_rgba8();
    let width = rgba.width().min(256);
    let height = rgba.height().min(256);
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Best, PngFilter::Adaptive)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|error| AppError::other(error.to_string()))?;

    let mut out = Vec::with_capacity(22 + png.len());
    out.extend(0u16.to_le_bytes()); // reserved
    out.extend(1u16.to_le_bytes()); // type: icon
    out.extend(1u16.to_le_bytes()); // one image
    out.push(if width == 256 { 0 } else { width as u8 });
    out.push(if height == 256 { 0 } else { height as u8 });
    out.push(0); // palette colors
    out.push(0); // reserved
    out.extend(1u16.to_le_bytes()); // planes
    out.extend(32u16.to_le_bytes()); // bits per pixel
    out.extend((png.len() as u32).to_le_bytes());
    out.extend(22u32.to_le_bytes()); // PNG data offset
    out.extend(png);
    Ok(out)
}

/// AVIF and ICO do not embed ICC profiles here, so pixels described by an ICC
/// profile are converted to sRGB before encoding. That keeps colours looking the
/// same in viewers that assume sRGB. Returns None when there is no usable profile.
fn srgb_from_icc(image: &DynamicImage, has_alpha: bool, icc_profile: Option<&[u8]>) -> Option<DynamicImage> {
    let icc = icc_profile.filter(|icc| !icc.is_empty())?;
    let source = ColorProfile::new_from_slice(icc).ok()?;
    let target = ColorProfile::new_srgb();
    let layout = if has_alpha { Layout::Rgba } else { Layout::Rgb };
    let transform = source
        .create_transform_8bit(layout, &target, layout, TransformOptions::default())
        .ok()?;
    if has_alpha {
        let rgba = image.to_rgba8();
        let mut converted = vec![0u8; rgba.len()];
        transform.transform(rgba.as_raw(), &mut converted).ok()?;
        RgbaImage::from_raw(rgba.width(), rgba.height(), converted).map(DynamicImage::ImageRgba8)
    } else {
        let rgb = image.to_rgb8();
        let mut converted = vec![0u8; rgb.len()];
        transform.transform(rgb.as_raw(), &mut converted).ok()?;
        RgbImage::from_raw(rgb.width(), rgb.height(), converted).map(DynamicImage::ImageRgb8)
    }
}

fn encode_avif(image: &DynamicImage, has_alpha: bool, quality: u8) -> Result<Vec<u8>, AppError> {
    let mut out = Vec::new();
    let quality = quality.clamp(1, 100);
    // RGB colour model keeps 4:4:4 chroma for images with transparency (and as fallback).
    let (bytes, width, height, color_type) = if has_alpha {
        let rgba = image.to_rgba8();
        (rgba.into_raw(), image.width(), image.height(), ExtendedColorType::Rgba8)
    } else {
        let rgb = image.to_rgb8();
        (rgb.into_raw(), image.width(), image.height(), ExtendedColorType::Rgb8)
    };
    AvifEncoder::new_with_speed_quality(&mut out, 4, quality)
        .with_colorspace(ColorSpace::Srgb)
        .write_image(&bytes, width, height, color_type)
        .map_err(|error| AppError::other(error.to_string()))?;
    Ok(out)
}

/// Encode an opaque AVIF with FFmpeg's libaom in 4:4:4 (quality < 100) or
/// losslessly in RGB (quality 100). Alpha AVIF stays with the `image` encoder.
fn encode_avif_opaque_ffmpeg(
    image: &DynamicImage,
    quality: u8,
    destination: &Path,
    temp_dir: &Path,
) -> Result<(), AppError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let ffmpeg = ffmpeg_path()?;
    let rgb = image.to_rgb8();
    let raw_path = temp_dir.join(format!(
        "raw-avif-{}-{}.rgb",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&raw_path, rgb.as_raw()).map_err(|error| AppError::other(error.to_string()))?;
    let size = format!("{}x{}", rgb.width(), rgb.height());
    let quality = quality.clamp(1, 100);
    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pixel_format".into(),
        "rgb24".into(),
        "-video_size".into(),
        size.into(),
        "-i".into(),
        raw_path.clone().into_os_string(),
        "-frames:v".into(),
        "1".into(),
        "-c:v".into(),
        "libaom-av1".into(),
        "-still-picture".into(),
        "1".into(),
        "-cpu-used".into(),
        "6".into(),
        "-row-mt".into(),
        "1".into(),
    ];
    if quality >= 100 {
        args.extend(["-crf", "0", "-pix_fmt", "gbrp"].map(OsString::from));
    } else {
        let crf = ((100 - u16::from(quality)) as f64 * 0.45).round().clamp(0.0, 63.0) as u8;
        args.extend(
            [
                "-crf".to_string(),
                crf.to_string(),
                "-pix_fmt".to_string(),
                "yuv444p".to_string(),
            ]
            .map(OsString::from),
        );
    }
    args.push("-f".into());
    args.push("avif".into());
    args.push(destination.as_os_str().to_os_string());
    let output = hidden_command(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    let _ = std::fs::remove_file(&raw_path);
    match output {
        Ok(result)
            if result.status.success()
                && std::fs::metadata(destination).is_ok_and(|meta| meta.len() > 0) =>
        {
            Ok(())
        }
        _ => {
            let _ = std::fs::remove_file(destination);
            Err(AppError::other("FFmpeg AVIF encode failed"))
        }
    }
}

/// Lossy/lossless WebP and the additional image formats are encoded by the
/// embedded FFmpeg from raw RGBA pixels. At quality 100 WebP is lossless.
fn encode_with_ffmpeg(
    image: &DynamicImage,
    has_alpha: bool,
    icc_profile: Option<&[u8]>,
    target: &str,
    quality: u8,
    destination: &Path,
    temp_dir: &Path,
) -> Result<(), AppError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let extra_encoder = ffmpeg_encoder(target);
    let flatten = extra_encoder.is_some_and(|(_, _, _, keep_alpha)| !keep_alpha);
    let rgba = if flatten {
        DynamicImage::ImageRgb8(flatten_white(image)).to_rgba8()
    } else {
        image.to_rgba8()
    };
    let width = rgba.width();
    let height = rgba.height();
    let raw_path = temp_dir.join(format!(
        "raw-{}-{}.rgba",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&raw_path, rgba.as_raw()).map_err(|error| AppError::other(error.to_string()))?;

    let ffmpeg = match ffmpeg_path() {
        Ok(path) => path,
        Err(error) => {
            let _ = std::fs::remove_file(&raw_path);
            return Err(error);
        }
    };
    let size = format!("{width}x{height}");
    let quality = quality.clamp(1, 100);
    let quality_text = quality.to_string();
    let lossless_webp = target == "webp" && quality >= 100;

    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pixel_format".into(),
        "rgba".into(),
        "-video_size".into(),
        size.into(),
        "-i".into(),
        raw_path.clone().into_os_string(),
        "-frames:v".into(),
        "1".into(),
    ];
    if target == "webp" {
        if lossless_webp {
            // bgra keeps every RGB sample and the alpha channel exactly; WebP lossless is pixel-exact.
            args.extend(
                [
                    "-c:v",
                    "libwebp",
                    "-lossless",
                    "1",
                    "-quality",
                    quality_text.as_str(),
                    "-compression_level",
                    "6",
                    "-pix_fmt",
                    "bgra",
                ]
                .map(OsString::from),
            );
        } else {
            args.extend(
                [
                    "-c:v",
                    "libwebp",
                    "-lossless",
                    "0",
                    "-quality",
                    quality_text.as_str(),
                    "-compression_level",
                    "4",
                    "-pix_fmt",
                    if has_alpha { "yuva420p" } else { "yuv420p" },
                ]
                .map(OsString::from),
            );
        }
    } else if let Some((codec, alpha_pix, plain_pix, keep_alpha)) = extra_encoder {
        let pix_fmt = if keep_alpha && has_alpha { alpha_pix } else { plain_pix };
        args.extend(["-c:v", codec, "-pix_fmt", pix_fmt].map(OsString::from));
    } else {
        let _ = std::fs::remove_file(&raw_path);
        return Err(AppError::user(
            "Dieses Bildformat wird als Ziel nicht unterstützt.",
        ));
    }
    args.push(destination.as_os_str().to_os_string());

    let output = hidden_command(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    let _ = std::fs::remove_file(&raw_path);

    let is_extra = extra_encoder.is_some();
    match output {
        Ok(result) if result.status.success() => {
            if target == "webp" {
                if let Some(icc) = icc_profile.filter(|icc| !icc.is_empty()) {
                    if let Ok(webp) = std::fs::read(destination) {
                        if let Some(with_icc) = with_webp_icc(&webp, icc) {
                            let _ = std::fs::write(destination, with_icc);
                        }
                    }
                }
            }
            Ok(())
        }
        Ok(result) => {
            let _ = std::fs::remove_file(destination);
            if is_extra {
                Err(AppError::user(format!(
                    "Das Bild konnte nicht als {} erstellt werden.",
                    target.to_uppercase()
                )))
            } else {
                Err(AppError::other(format!(
                    "FFmpeg image encode failed: {}",
                    String::from_utf8_lossy(&result.stderr)
                )))
            }
        }
        Err(error) => {
            let _ = std::fs::remove_file(destination);
            if is_extra {
                Err(AppError::user(format!(
                    "Das Bild konnte nicht als {} erstellt werden.",
                    target.to_uppercase()
                )))
            } else {
                Err(AppError::other(format!("FFmpeg start failed: {error}")))
            }
        }
    }
}

/// Encode an image into `destination`, resizing it first when a max width is set.
pub fn encode_image_to_file(
    image: &DynamicImage,
    has_alpha: bool,
    icc_profile: Option<&[u8]>,
    target: &str,
    settings: &Settings,
    destination: &Path,
    temp_dir: &Path,
) -> Result<(), AppError> {
    let resized = fit_width(image, settings.max_width);
    let source = resized.as_ref().unwrap_or(image);
    let format = normalize_format(target);
    let quality = settings.quality.clamp(1, 100);

    match format.as_str() {
        "jpg" => {
            let bytes = encode_jpeg(source, quality, icc_profile)?;
            std::fs::write(destination, bytes).map_err(|error| AppError::other(error.to_string()))
        }
        "png" => {
            let bytes = encode_png(source, has_alpha, icc_profile)?;
            std::fs::write(destination, bytes).map_err(|error| AppError::other(error.to_string()))
        }
        "avif" => {
            let converted = srgb_from_icc(source, has_alpha, icc_profile);
            let avif_source = converted.as_ref().unwrap_or(source);
            if has_alpha {
                let bytes = encode_avif(avif_source, true, quality)?;
                std::fs::write(destination, bytes)
                    .map_err(|error| AppError::other(error.to_string()))
            } else if encode_avif_opaque_ffmpeg(avif_source, quality, destination, temp_dir).is_ok() {
                Ok(())
            } else {
                let bytes = encode_avif(avif_source, false, quality)?;
                std::fs::write(destination, bytes)
                    .map_err(|error| AppError::other(error.to_string()))
            }
        }
        "tiff" => {
            let bytes = encode_tiff(source, has_alpha, icc_profile)?;
            std::fs::write(destination, bytes).map_err(|error| AppError::other(error.to_string()))
        }
        "gif" => {
            let bytes = encode_gif(source)?;
            std::fs::write(destination, bytes).map_err(|error| AppError::other(error.to_string()))
        }
        "ico" => {
            let converted = srgb_from_icc(source, has_alpha, icc_profile);
            let ico_source = converted.as_ref().unwrap_or(source);
            let bytes = encode_ico(ico_source)?;
            std::fs::write(destination, bytes).map_err(|error| AppError::other(error.to_string()))
        }
        "webp" | "bmp" | "tga" | "qoi" | "pcx" | "ppm" | "exr" | "sgi" | "dpx" | "jp2" => {
            encode_with_ffmpeg(
                source,
                has_alpha,
                icc_profile,
                &format,
                quality,
                destination,
                temp_dir,
            )
        }
        _ => Err(AppError::user(
            "Dieses Bildformat wird als Ziel nicht unterstützt.",
        )),
    }
}

/// Create a 96×96 cover thumbnail as PNG data URL.
pub fn create_thumbnail_data_url(path: &Path, format: &str) -> Option<String> {
    let loaded = decode_input_image(path, format).ok()?;
    let thumb = loaded.image.resize_to_fill(96, 96, ResizeFilter::Lanczos3);
    let rgba = thumb.to_rgba8();
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, PngFilter::Adaptive)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        BASE64.encode(out)
    ))
}

/// Read RGBA pixels and split them into RGB and alpha planes for PDF embedding.
pub fn rgba_planes(image: &DynamicImage) -> (u32, u32, Vec<u8>, Vec<u8>) {
    let rgba = image.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    let mut alpha = Vec::with_capacity((width as usize) * (height as usize));
    for pixel in rgba.pixels() {
        rgb.extend_from_slice(&pixel.0[..3]);
        alpha.push(pixel.0[3]);
    }
    (width, height, rgb, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    #[test]
    fn resizes_without_enlarging_and_flattens_alpha() {
        let rgba = RgbaImage::from_pixel(8, 4, image::Rgba([0, 0, 0, 0]));
        let image = DynamicImage::ImageRgba8(rgba);
        let smaller = fit_width(&image, Some(4)).expect("resized");
        assert_eq!(smaller.dimensions(), (4, 2));
        assert!(fit_width(&image, Some(8)).is_none());
        assert!(fit_width(&image, Some(20)).is_none());
        assert!(fit_width(&image, None).is_none());

        let flattened = flatten_white(&image);
        assert_eq!(flattened.get_pixel(0, 0).0, [255, 255, 255]);
    }

    #[test]
    fn encodes_gif_and_extra_formats() {
        let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(4, 4, image::Rgb([10, 20, 30])));
        let gif = encode_gif(&image).expect("gif");
        assert!(gif.starts_with(b"GIF8"));
        let png = encode_png(&image, false, None).expect("png");
        assert!(png.starts_with(&[0x89, 0x50, 0x4e, 0x47]));
        let jpeg = encode_jpeg(&image, 100, None).expect("jpeg");
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(is_high_bit_depth(&image) == false);
    }

    #[test]
    fn encodes_ico_and_caps_its_size() {
        let small = DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 128])));
        let ico = encode_ico(&small).expect("ico");
        assert_eq!(u16_le(&ico, 0), Some(0));
        assert_eq!(u16_le(&ico, 2), Some(1));
        assert_eq!(u16_le(&ico, 4), Some(1));
        assert_eq!((ico[6], ico[7]), (4, 4));
        let size = u32_le(&ico, 14).expect("image size") as usize;
        let offset = u32_le(&ico, 18).expect("image offset") as usize;
        assert_eq!(offset, 22);
        assert_eq!(offset + size, ico.len());
        assert_eq!(&ico[offset..offset + 4], &[0x89, 0x50, 0x4e, 0x47]);

        let path = std::env::temp_dir().join(format!("converter-ico-test-{}.ico", std::process::id()));
        std::fs::write(&path, &ico).expect("write ico");
        let loaded = decode_ico(&path).expect("decode ico");
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded.image.dimensions(), (4, 4));
        let pixel = loaded.image.to_rgba8().get_pixel(0, 0).0;
        assert_eq!(pixel, [10, 20, 30, 128]);

        let wide = DynamicImage::ImageRgb8(RgbImage::from_pixel(600, 300, image::Rgb([1, 2, 3])));
        let big = encode_ico(&wide).expect("large ico");
        assert_eq!((big[6], big[7]), (0, 128));
        let big_path = std::env::temp_dir().join(format!("converter-ico-big-test-{}.ico", std::process::id()));
        std::fs::write(&big_path, &big).expect("write big ico");
        let loaded_big = decode_ico(&big_path).expect("decode big ico");
        let _ = std::fs::remove_file(&big_path);
        assert_eq!(loaded_big.image.dimensions(), (256, 128));
    }

    #[test]
    fn keeps_16_bit_depth_in_png_and_tiff() {
        let wide = DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(4, 4, |x, y| {
            image::Rgb([(x * 1000) as u16, (y * 2000) as u16, 40000])
        }));
        assert!(is_high_bit_depth(&wide));
        let png = encode_png(&wide, false, None).expect("16-bit png");
        let decoded = image::load_from_memory(&png).expect("decode png");
        assert!(matches!(decoded, DynamicImage::ImageRgb16(_)));
        assert_eq!(decoded.as_rgb16().expect("rgb16").get_pixel(1, 1).0, [1000, 2000, 40000]);
        let tiff = encode_tiff(&wide, false, Some(b"ICC-TEST")).expect("16-bit tiff");
        assert!(&tiff[0..4] == b"II*\0" || &tiff[0..4] == b"MM\0*");
    }

    #[test]
    fn injects_icc_into_webp_container() {
        let mut vp8l = vec![0x2f, 0x03, 0x00, 0x00, 0x00, 0x00];
        vp8l.extend_from_slice(&[1, 2, 3, 4, 5]);
        let mut webp = Vec::new();
        webp.extend_from_slice(b"RIFF");
        let size = 4 + 8 + vp8l.len() + 1;
        webp.extend_from_slice(&(size as u32).to_le_bytes());
        webp.extend_from_slice(b"WEBP");
        webp.extend_from_slice(b"VP8L");
        webp.extend_from_slice(&(vp8l.len() as u32).to_le_bytes());
        webp.extend_from_slice(&vp8l);
        webp.push(0);
        let icc = b"fake-icc-profile";
        let out = with_webp_icc(&webp, icc).expect("icc injected");
        assert_eq!(&out[0..4], b"RIFF");
        assert_eq!(&out[8..12], b"WEBP");
        assert_eq!(&out[12..16], b"VP8X");
        assert_eq!(out[20] & 0x20, 0x20);
        let iccp_pos = out.windows(4).position(|w| w == b"ICCP").expect("ICCP chunk");
        let iccp_len = u32::from_le_bytes(out[iccp_pos + 4..iccp_pos + 8].try_into().unwrap()) as usize;
        assert_eq!(&out[iccp_pos + 8..iccp_pos + 8 + iccp_len], icc);
        let riff_len = u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff_len + 8, out.len());
    }
}
