# Research: Electron backend inventory

Read all of `src/main/**`, `src/shared/**` and the renderer to list every main-process capability that had to exist in Rust.

## IPC handlers (`src/main/ipc.ts`)

| Channel | Behaviour |
| --- | --- |
| `dialog:select-files` | Open multi-file dialog, filters from `CATEGORY_OPEN_FILTERS` + all files, then `describePaths`. |
| `files:describe` | Non-empty strings, max 400, resolve paths, scan folders, dedupe case-insensitively. |
| `files:thumbnail` | 96×96 cover PNG data URL cached by path/mtime/size for image formats except PDF. |
| `convert:one` | Validate id, normalize formats, clamp settings, run converter in temp job dir, emit `convert:progress`, validate outputs stay in temp root. |
| `save:one` | Save dialog with sanitized name and format filter, copy from temp root. |
| `save:many` | Folder dialog, unique names `name (1).ext`, count failures. |
| `shell:show-item` | Explorer `/select` for existing file. |
| `shell:open-path` | Open existing directory in Explorer. |

## Conversion rules

- Settings: quality 1–100 (90), maxWidth 64–12000 rounded or null, pdfScale 1–4 (2), bitrate 64–320 (192), indent 4 or 2.
- Images: sharp pipeline (`rotate`, optional width without enlargement); JPEG flatten white, PNG level 9 no palette, WebP quality, AVIF quality, TIFF LZW; HEIC converted to PNG first (heic-convert); BMP via FFmpeg when sharp cannot read it; PDF as target via pdf-lib (A4, 28 pt margin, alpha PNG or JPEG); PDF source via pdf-to-img (scale, `-01` page suffix, "N Seiten").
- Audio: FFmpeg with `-progress pipe:1`, codec table (`libmp3lame` + id3v2 v3, `pcm_s16le`, `libvorbis`, `flac -compression_level 5`, `aac +faststart`), duration parsed from stderr, error classifier.
- Data: pure TS (js-yaml, fast-xml-parser, PapaParse, custom writers) → ported via rust-anything `data-rs`.

## Lifecycle

Temp root `%TEMP%\Converter` is reset at startup, cleaned at exit; running audio FFmpeg children are killed on quit; app is single-instance; window 1240×900, min 780×640, background `#F3F5F0`, menu hidden.
