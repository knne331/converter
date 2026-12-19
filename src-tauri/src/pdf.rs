//! Image → PDF writer and PDF → image renderer (pure Rust via hayro).

use crate::error::AppError;
use crate::imaging::{encode_image_to_file, encode_jpeg, encode_png, fit_width, is_high_bit_depth, rgba_planes};
use crate::types::{OutputFile, Settings};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use image::DynamicImage;
use std::io::Write;
use std::path::Path;

/// PDF pages can be at most 200 inches (14400 points) per side.
const PDF_MAX_PAGE_SIDE: f64 = 14_400.0;
/// Image PDFs use the same 288 dpi as the default PDF render scale, so a round trip keeps every pixel.
const PDF_POINTS_PER_PIXEL: f64 = 72.0 / 288.0;

const PASSWORD_MESSAGE: &str =
    "Das PDF ist passwortgeschützt. Entferne den Schutz und versuche es erneut.";
const PDF_BROKEN_MESSAGE: &str =
    "Das PDF konnte nicht in Bilder umgewandelt werden. Möglicherweise ist es beschädigt.";
const PDF_PAGES_SYNTAX: &str = "Ungültige Seitenauswahl. Beispiel: 1-3,5";

/// Parse a 1-based page selection such as "1-3,5". An empty value selects all pages.
fn parse_page_selection(raw: &str, total: usize) -> Result<Vec<usize>, AppError> {
    let cleaned = raw.trim().replace(['–', '—'], "-");
    if cleaned.is_empty() {
        return Ok((1..=total).collect());
    }
    let mut selected = std::collections::BTreeSet::new();
    for part in cleaned.split([',', ';']) {
        let part = part.trim();
        if part.is_empty() {
            return Err(AppError::user(PDF_PAGES_SYNTAX));
        }
        let parse_page = |text: &str| -> Result<usize, AppError> {
            let page = text
                .trim()
                .parse::<usize>()
                .map_err(|_| AppError::user(PDF_PAGES_SYNTAX))?;
            if page == 0 {
                return Err(AppError::user(PDF_PAGES_SYNTAX));
            }
            if page > total {
                return Err(AppError::user(format!(
                    "Die Seitenauswahl enthält Seite {page}, aber das PDF hat {total} {}.",
                    if total == 1 { "Seite" } else { "Seiten" }
                )));
            }
            Ok(page)
        };
        if let Some((start, end)) = part.split_once('-') {
            if end.contains('-') {
                return Err(AppError::user(PDF_PAGES_SYNTAX));
            }
            let start = parse_page(start)?;
            let end = parse_page(end)?;
            if start > end {
                return Err(AppError::user(PDF_PAGES_SYNTAX));
            }
            selected.extend(start..=end);
        } else {
            selected.insert(parse_page(part)?);
        }
    }
    if selected.is_empty() {
        return Err(AppError::user(PDF_PAGES_SYNTAX));
    }
    Ok(selected.into_iter().collect())
}

fn deflate(data: &[u8]) -> Result<Vec<u8>, AppError> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder
        .write_all(data)
        .map_err(|error| AppError::other(error.to_string()))?;
    encoder
        .finish()
        .map_err(|error| AppError::other(error.to_string()))
}

fn pdf_text_string(text: &str) -> String {
    let is_ascii_printable = text.chars().all(|c| (0x20..=0x7e).contains(&(c as u32)));
    if is_ascii_printable {
        let mut out = String::from("(");
        for c in text.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '(' => out.push_str("\\("),
                ')' => out.push_str("\\)"),
                _ => out.push(c),
            }
        }
        out.push(')');
        out
    } else {
        let mut out = String::from("<FEFF");
        for unit in text.encode_utf16() {
            out.push_str(&format!("{unit:04X}"));
        }
        out.push('>');
        out
    }
}

fn format_number(value: f64) -> String {
    let text = format!("{value:.6}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn stream_object(dict_entries: &str, data: &[u8]) -> Vec<u8> {
    let mut object = Vec::with_capacity(data.len() + 128);
    object.extend_from_slice(
        format!("<< {dict_entries} /Length {} >>\nstream\n", data.len()).as_bytes(),
    );
    object.extend_from_slice(data);
    object.extend_from_slice(b"\nendstream");
    object
}

fn image_object(
    width: u32,
    height: u32,
    bits: u8,
    jpeg: Option<&[u8]>,
    rgb_flate: Option<&[u8]>,
    has_smask: bool,
    color_space: &str,
) -> Vec<u8> {
    let mut entries = format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {color_space} /BitsPerComponent {bits}"
    );
    match (jpeg, rgb_flate) {
        (Some(data), _) => {
            entries.push_str(" /Filter /DCTDecode");
            stream_object(&entries, data)
        }
        (None, Some(data)) => {
            entries.push_str(" /Filter /FlateDecode");
            if has_smask {
                entries.push_str(" /SMask 7 0 R");
            }
            stream_object(&entries, data)
        }
        (None, None) => {
            entries.push_str(" /Filter /FlateDecode");
            if has_smask {
                entries.push_str(" /SMask 7 0 R");
            }
            stream_object(&entries, &[])
        }
    }
}

fn assemble_pdf(mut objects: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.drain(..).enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(&object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref_offset = out.len();
    let size = offsets.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {size} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

/// Build a single-page PDF from an image at 288 dpi, so a 4x PDF render restores
/// the original pixel dimensions. Raw JPEG data is embedded unchanged when possible,
/// JPEG inputs that need rotation/resize are re-encoded at the chosen quality, and
/// PNG/other non-alpha images are stored losslessly with Flate.
pub fn write_image_pdf(
    image: &DynamicImage,
    has_alpha: bool,
    icc_profile: Option<&[u8]>,
    input_is_jpeg: bool,
    raw_jpeg: Option<&[u8]>,
    settings: &Settings,
    title: &str,
    destination: &Path,
) -> Result<(), AppError> {
    let resized = fit_width(image, settings.max_width);
    let source = resized.as_ref().unwrap_or(image);
    let image_width = source.width();
    let image_height = source.height();
    let quality = settings.quality.clamp(1, 100);

    let page_scale = PDF_POINTS_PER_PIXEL
        .min(PDF_MAX_PAGE_SIDE / f64::from(image_width))
        .min(PDF_MAX_PAGE_SIDE / f64::from(image_height));
    let page_width = (f64::from(image_width) * page_scale).max(3.0);
    let page_height = (f64::from(image_height) * page_scale).max(3.0);

    let content = format!(
        "q\n{} 0 0 {} 0 0 cm\n/Im0 Do\nQ\n",
        format_number(page_width),
        format_number(page_height)
    );

    let mut objects: Vec<Vec<u8>> = Vec::with_capacity(7);
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec());
    objects.push(
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>",
            format_number(page_width),
            format_number(page_height)
        )
        .into_bytes(),
    );

    // Raw JPEG data is embedded unchanged, so colour space and ICC profile must
    // match its samples: grayscale JPEGs use DeviceGray, colour JPEGs DeviceRGB or ICCBased.
    let icc = icc_profile.filter(|profile| !profile.is_empty());
    let raw_gray = !has_alpha
        && raw_jpeg.is_some()
        && matches!(source, DynamicImage::ImageLuma8(_));
    let components: u8 = if raw_gray { 1 } else { 3 };
    let icc_object_number = if has_alpha { 8 } else { 7 };
    let color_space = if icc.is_some() {
        format!("[/ICCBased {icc_object_number} 0 R]")
    } else if raw_gray {
        "/DeviceGray".to_string()
    } else {
        "/DeviceRGB".to_string()
    };

    let wide = is_high_bit_depth(source);
    let wide_alpha = || -> Result<(u32, u32, Vec<u8>, Vec<u8>), AppError> {
        let rgba = source.to_rgba16();
        let width = rgba.width();
        let height = rgba.height();
        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 6);
        let mut alpha = Vec::with_capacity((width as usize) * (height as usize) * 2);
        for pixel in rgba.pixels() {
            for channel in 0..3 {
                rgb.extend_from_slice(&pixel[channel].to_be_bytes());
            }
            alpha.extend_from_slice(&pixel[3].to_be_bytes());
        }
        Ok((width, height, rgb, alpha))
    };
    let (image_obj, alpha_obj) = if has_alpha {
        let (width, height, rgb, alpha, bits) = if wide {
            let (width, height, rgb, alpha) = wide_alpha()?;
            (width, height, rgb, alpha, 16)
        } else {
            let (width, height, rgb, alpha) = rgba_planes(source);
            (width, height, rgb, alpha, 8)
        };
        let rgb_compressed = deflate(&rgb)?;
        let alpha_compressed = deflate(&alpha)?;
        let image_obj = image_object(
            width,
            height,
            bits,
            None,
            Some(&rgb_compressed),
            true,
            &color_space,
        );
        let alpha_entries = format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent {bits} /Filter /FlateDecode"
        );
        let alpha_obj = stream_object(&alpha_entries, &alpha_compressed);
        (image_obj, Some(alpha_obj))
    } else if let Some(raw) = raw_jpeg {
        (
            image_object(
                image_width,
                image_height,
                8,
                Some(raw),
                None,
                false,
                &color_space,
            ),
            None,
        )
    } else if input_is_jpeg {
        let jpeg = encode_jpeg(source, quality, icc)?;
        (
            image_object(
                image_width,
                image_height,
                8,
                Some(&jpeg),
                None,
                false,
                &color_space,
            ),
            None,
        )
    } else if wide {
        let rgb = source.to_rgb16();
        let mut raw = Vec::with_capacity((image_width as usize) * (image_height as usize) * 6);
        for pixel in rgb.pixels() {
            for channel in 0..3 {
                raw.extend_from_slice(&pixel[channel].to_be_bytes());
            }
        }
        let compressed = deflate(&raw)?;
        (
            image_object(
                image_width,
                image_height,
                16,
                None,
                Some(&compressed),
                false,
                &color_space,
            ),
            None,
        )
    } else {
        let rgb = source.to_rgb8();
        let compressed = deflate(rgb.as_raw())?;
        (
            image_object(
                image_width,
                image_height,
                8,
                None,
                Some(&compressed),
                false,
                &color_space,
            ),
            None,
        )
    };
    objects.push(image_obj);
    objects.push(stream_object("", content.as_bytes()));
    objects.push(
        format!(
            "<< /Title {} /Creator (Converter) /Producer (Converter) >>",
            pdf_text_string(title)
        )
        .into_bytes(),
    );
    if let Some(alpha) = alpha_obj {
        objects.push(alpha);
    }
    if let Some(icc) = icc {
        let compressed = deflate(icc)?;
        let alternate = if components == 1 {
            "/DeviceGray"
        } else {
            "/DeviceRGB"
        };
        let entries = format!("/N {components} /Alternate {alternate} /Filter /FlateDecode");
        objects.push(stream_object(&entries, &compressed));
    }

    let bytes = assemble_pdf(objects);
    std::fs::write(destination, bytes).map_err(|error| AppError::other(error.to_string()))
}

/// True when the raw PDF bytes contain an `/Encrypt` name token.
fn mentions_encryption(bytes: &[u8]) -> bool {
    const NEEDLE: &[u8] = b"/Encrypt";
    bytes
        .windows(NEEDLE.len())
        .enumerate()
        .any(|(index, window)| {
            window == NEEDLE
                && bytes.get(index + NEEDLE.len()).is_none_or(|byte| {
                    byte.is_ascii_whitespace() || matches!(byte, b'<' | b'[' | b'(' | b'/' | b'%')
                })
        })
}

/// Map a hayro load error to the German user message. Some encrypted PDFs fail
/// as `Invalid` inside hayro (for example pdf.js `encrypted-attachment.pdf`), so
/// an unreadable file with an `/Encrypt` entry is reported as password-protected.
fn classify_pdf_load_error(error: LoadPdfError, encrypted_hint: bool) -> AppError {
    match error {
        LoadPdfError::Decryption(_) => AppError::user(PASSWORD_MESSAGE),
        LoadPdfError::Invalid if encrypted_hint => AppError::user(PASSWORD_MESSAGE),
        LoadPdfError::Invalid => AppError::user(PDF_BROKEN_MESSAGE),
    }
}

/// Render every PDF page to an image file in `out_dir`.
pub fn convert_pdf_to_images(
    input_path: &Path,
    target: &str,
    settings: &Settings,
    base_name: &str,
    out_dir: &Path,
    progress: &dyn Fn(u8, Option<&str>),
) -> Result<(Vec<OutputFile>, String), AppError> {
    crate::convert::ensure_not_cancelled()?;
    progress(6, Some("PDF wird geöffnet…"));

    let bytes = std::fs::read(input_path).map_err(|error| AppError::other(error.to_string()))?;
    let encrypted_hint = mentions_encryption(&bytes);
    let pdf = match Pdf::new(bytes) {
        Ok(pdf) => pdf,
        Err(error) => return Err(classify_pdf_load_error(error, encrypted_hint)),
    };

    let total = pdf.pages().len();
    if total == 0 {
        return Err(AppError::user("Das PDF enthält keine Seiten."));
    }
    let selected_pages = parse_page_selection(&settings.pages, total)?;
    let selected_total = selected_pages.len();

    let scale = f32::from(settings.pdf_scale.clamp(1, 4));
    let pad = std::cmp::max(2, total.to_string().len());
    let cache = RenderCache::new();
    let interpreter = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };

    let mut outputs: Vec<OutputFile> = Vec::with_capacity(selected_total);
    for (position, &page_number) in selected_pages.iter().enumerate() {
        crate::convert::ensure_not_cancelled()?;
        let page = &pdf.pages()[page_number - 1];
        let label = if total > 1 {
            Some(format!("Seite {page_number} von {total}"))
        } else {
            None
        };
        let progress_value =
            (8.0 + (position as f64 / selected_total as f64) * 88.0).round().clamp(0.0, 100.0)
                as u8;
        progress(progress_value, label.as_deref());

        let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            render(
                page,
                &cache,
                &interpreter,
                &render_settings,
                &pixmap_settings,
            )
        }))
        .map_err(|_| AppError::user(PDF_BROKEN_MESSAGE))?;

        let width = u32::from(rendered.width());
        let height = u32::from(rendered.height());
        if width == 0 || height == 0 {
            return Err(AppError::user(PDF_BROKEN_MESSAGE));
        }
        let image = image::RgbaImage::from_raw(width, height, rendered.data_as_u8_slice().to_vec())
            .ok_or_else(|| AppError::user(PDF_BROKEN_MESSAGE))?;
        let dynamic = DynamicImage::ImageRgba8(image);

        let suffix = if total > 1 {
            format!("-{page_number:0pad$}")
        } else {
            String::new()
        };
        let output_name = format!("{base_name}{suffix}.{target}");
        let destination = out_dir.join(&output_name);

        if target == "png" && settings.max_width.is_none() {
            let bytes = encode_png(&dynamic, false, None)?;
            std::fs::write(&destination, bytes)
                .map_err(|error| AppError::other(error.to_string()))?;
        } else {
            encode_image_to_file(&dynamic, false, None, target, settings, &destination, out_dir)?;
        }

        let size = std::fs::metadata(&destination)
            .map_err(|error| AppError::other(error.to_string()))?
            .len();
        outputs.push(OutputFile {
            name: output_name,
            path: destination.to_string_lossy().to_string(),
            size,
        });
    }

    progress(100, None);
    let meta = if selected_total == total {
        format!(
            "{total} {}",
            if total == 1 { "Seite" } else { "Seiten" }
        )
    } else {
        format!("{selected_total} von {total} Seiten")
    };
    Ok((outputs, meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_pdf_strings() {
        assert_eq!(pdf_text_string("Bild (1)"), "(Bild \\(1\\))");
        assert!(pdf_text_string("Größe").starts_with("<FEFF"));
    }

    #[test]
    fn formats_numbers_compactly() {
        assert_eq!(format_number(595.28), "595.28");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(12.500000), "12.5");
    }

    #[test]
    fn classifies_encrypted_pdfs_as_password_protected() {
        let encrypted = include_bytes!("../tests/fixtures/encrypted-attachment.pdf");
        let error = match Pdf::new(encrypted.to_vec()) {
            Ok(_) => panic!("encrypted fixture without password must fail"),
            Err(error) => error,
        };
        match classify_pdf_load_error(error, mentions_encryption(encrypted)) {
            AppError::User(message) => assert_eq!(message, PASSWORD_MESSAGE),
            other => panic!("unexpected error classification: {other:?}"),
        }
        match classify_pdf_load_error(
            LoadPdfError::Decryption(hayro::hayro_syntax::DecryptionError::UnsupportedAlgorithm),
            false,
        ) {
            AppError::User(message) => assert_eq!(message, PASSWORD_MESSAGE),
            other => panic!("unexpected error classification: {other:?}"),
        }
        match classify_pdf_load_error(LoadPdfError::Invalid, false) {
            AppError::User(message) => assert_eq!(message, PDF_BROKEN_MESSAGE),
            other => panic!("unexpected error classification: {other:?}"),
        }
        assert!(mentions_encryption(b"trailer << /Encrypt 12 0 R >>"));
        assert!(!mentions_encryption(b"trailer << /Encrypted false >>"));
    }

    #[test]
    fn embeds_icc_profiles_as_icc_based_color_space() {
        let dir = std::env::temp_dir().join(format!(
            "converter-pdf-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let destination = dir.join("icc.pdf");
        let image = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            2,
            2,
            image::Rgb([10, 20, 30]),
        ));
        write_image_pdf(
            &image,
            false,
            Some(b"ICC-TEST-PROFILE"),
            false,
            None,
            &Settings::default(),
            "test",
            &destination,
        )
        .expect("write pdf");
        let bytes = std::fs::read(&destination).expect("read pdf");
        assert!(bytes.windows(10).any(|window| window == b"/ICCBased "));
        assert!(bytes.windows(6).any(|window| window == b"/N 3 /"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn embeds_grayscale_jpeg_unchanged_with_device_gray() {
        let dir = std::env::temp_dir().join(format!(
            "converter-pdf-gray-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let destination = dir.join("gray.pdf");
        let gray = image::GrayImage::from_pixel(4, 4, image::Luma([128]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode(gray.as_raw(), 4, 4, image::ExtendedColorType::L8)
            .expect("encode grayscale jpeg");
        write_image_pdf(
            &DynamicImage::ImageLuma8(gray),
            false,
            None,
            true,
            Some(&jpeg),
            &Settings::default(),
            "grau",
            &destination,
        )
        .expect("write pdf");
        let bytes = std::fs::read(&destination).expect("read pdf");
        assert!(bytes
            .windows(b"/ColorSpace /DeviceGray".len())
            .any(|window| window == b"/ColorSpace /DeviceGray"));
        assert!(bytes.windows(jpeg.len()).any(|window| window == jpeg.as_slice()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_page_selections() {
        assert_eq!(parse_page_selection("", 5).expect("all"), vec![1, 2, 3, 4, 5]);
        assert_eq!(parse_page_selection("  ", 3).expect("all"), vec![1, 2, 3]);
        assert_eq!(
            parse_page_selection("3, 1-2; 1", 5).expect("mixed"),
            vec![1, 2, 3]
        );
        assert_eq!(parse_page_selection(" 2 – 3 ", 5).expect("en dash"), vec![2, 3]);
        for bad in ["0", "x", "3-", "-2", "3-1", "1--2", "1,,2"] {
            let error = parse_page_selection(bad, 5).expect_err(bad);
            match error {
                AppError::User(message) => assert!(message.starts_with("Ungültige Seitenauswahl")),
                other => panic!("unexpected error: {other:?}"),
            }
        }
        match parse_page_selection("1,6", 5).expect_err("missing page") {
            AppError::User(message) => {
                assert!(message.contains("Seite 6"));
                assert!(message.contains("5 Seiten"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    fn three_page_pdf() -> Vec<u8> {
        let content = "q 1 0 0 rg 0 0 36 36 re f Q\n";
        let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 36 36] /Contents 6 0 R >>";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_string(),
            page.to_string(),
            page.to_string(),
            page.to_string(),
            format!("<< /Length {} >>\nstream\n{}endstream", content.len(), content),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = vec![0usize];
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{}\nendobj\n", index + 1, body).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets.iter().skip(1) {
            pdf.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn converts_only_selected_pdf_pages() {
        let dir = std::env::temp_dir().join(format!(
            "converter-pdf-pages-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test dir");
        let input = dir.join("seiten.pdf");
        std::fs::write(&input, three_page_pdf()).expect("write pdf");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).expect("create out dir");

        let selected = Settings {
            pdf_scale: 1,
            pages: "3, 1-1".to_string(),
            ..Settings::default()
        };
        let (outputs, meta) = convert_pdf_to_images(&input, "png", &selected, "seite", &out, &|_, _| {})
            .expect("selected pages");
        let names: Vec<&str> = outputs.iter().map(|output| output.name.as_str()).collect();
        assert_eq!(names, vec!["seite-01.png", "seite-03.png"]);
        assert_eq!(meta, "2 von 3 Seiten");
        assert!(outputs.iter().all(|output| output.size > 0));

        let all = convert_pdf_to_images(
            &input,
            "png",
            &Settings { pdf_scale: 1, ..Settings::default() },
            "seite",
            &out,
            &|_, _| {},
        )
        .expect("all pages");
        assert_eq!(all.0.len(), 3);
        assert_eq!(all.1, "3 Seiten");

        let bad = Settings { pages: "4".to_string(), ..Settings::default() };
        match convert_pdf_to_images(&input, "png", &bad, "seite", &out, &|_, _| {}) {
            Err(AppError::User(message)) => assert!(message.contains("Seite 4")),
            other => panic!("unexpected result: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
