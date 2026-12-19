# Research: Tauri 2 and Rust crates

## Tauri setup

- Versions resolved: `tauri 2.13.1`, `tauri-build 2.8.1`, `tauri-plugin-single-instance 2.5.5`, `@tauri-apps/api 2.13.0`.
- Release build needs only `frontendDist` (`../out/renderer`); assets are embedded by `tauri::generate_context!()` and icons come from `bundle.icon` (`../build/icon.ico`, `../build/icon.png`).
- CSP is configured in `tauri.conf.json` (`connect-src 'self' ipc: http://ipc.localhost`) and the manual `<meta>` CSP in `index.html` was removed so it cannot block Tauri IPC.
- Capabilities: `core:default` for window `main` (events, IPC).
- Drag-and-drop: `getCurrentWebview().onDragDropEvent` listens to `TauriEvent.DRAG_ENTER/OVER/DROP/LEAVE`; paths arrive directly, no `webUtils.getPathForFile` needed.

## Crate checks

- `image 0.25.10` features used: `jpeg`, `png`, `gif`, `webp`, `tiff`, `bmp`, `avif`, `rayon` (default features off). `avif` pulls `ravif` (`rav1e`) for RGBA8 alpha-preserving encoding. `ImageReader::into_decoder()` exposes EXIF `orientation()`; `DynamicImage::apply_orientation` rotates pixels.
- `heifer 1.7.0` `default-features = false, features = ["heic","avif"]`; `decode_srgb_rgba8(bytes, &Options::default())` returns `Image<u8>` with `width`, `height`, `has_alpha`, `data`.
- `resvg 0.51.0` re-exports `usvg` and `tiny_skia`; `usvg::FontdbResolver::system()` for `<text>`; `tiny_skia::Pixmap::take_demultiplied()` gives straight RGBA.
- `hayro 0.10.0`: `Pdf::new(Vec<u8>) -> Result<Pdf, LoadPdfError>`; `hayro::render(page, &cache, &InterpreterSettings::default(), &RenderSettings::default(), &PixmapSettings { x_scale, y_scale, bg_color: WHITE }) -> Pixmap`; `Pixmap::data_as_u8_slice()` is premultiplied RGBA (opaque white background → straight RGBA). Password case: `LoadPdfError::Decryption(DecryptionError::PasswordProtected)`.
- `rfd 0.18.0` without default features: `AsyncFileDialog::{pick_files, save_file, pick_folder}` return `FileHandle` with `.path()`; `add_filter` takes `&[impl ToString]`.
- `flate2` writes zlib streams for PDF RGB/SMask image data; base64 0.22 for thumbnail data URLs.

## FFmpeg experiments

- `libwebp` encoder advertises `bgra yuv420p yuva420p`; lossy encode with `-pix_fmt yuva420p` preserves alpha (verified by decoding and alpha stats 0…255), odd 5×3 images succeed.
- TIFF `-c:v tiff -compression_algo lzw -pix_fmt rgba|rgb24` succeeds on odd sizes and preserves alpha.
- AVIF via `libaom-av1 -still-picture 1` produces a valid AVIF but drops alpha even with `-pix_fmt yuva420p`, so AVIF encoding uses `image`/`ravif` instead.
