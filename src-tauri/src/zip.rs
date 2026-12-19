//! Minimal ZIP reader and writer for DOCX, ODT, EPUB, PPTX and XLSX files.
//! Reads the central directory and supports stored and deflated entries.
//! Writes small deflated archives (for example generated XLSX files).

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};
use std::collections::HashMap;
use std::io::{Read, Write};

fn u16_le(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "ZIP-Datei ist unvollständig.".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32_le(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "ZIP-Datei ist unvollständig.".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Read every file entry of a ZIP archive into memory.
pub fn read_zip(bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    if bytes.len() < 22 {
        return Err("ZIP-Datei ist zu kurz.".to_string());
    }
    let min = bytes.len().saturating_sub(65_557);
    let mut eocd: Option<usize> = None;
    let mut cursor = bytes.len() - 22;
    loop {
        if bytes.get(cursor..cursor + 4) == Some(&[0x50, 0x4b, 0x05, 0x06]) {
            eocd = Some(cursor);
            break;
        }
        if cursor == min {
            break;
        }
        cursor -= 1;
    }
    let eocd = eocd.ok_or_else(|| "ZIP-Verzeichnis nicht gefunden.".to_string())?;
    let count = u16_le(bytes, eocd + 10)? as usize;
    let cd_offset = u32_le(bytes, eocd + 16)? as usize;

    let mut files = HashMap::new();
    let mut pos = cd_offset;
    for _ in 0..count {
        if bytes.get(pos..pos + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err("ZIP-Verzeichniseintrag ist ungültig.".to_string());
        }
        let method = u16_le(bytes, pos + 10)?;
        let compressed_size = u32_le(bytes, pos + 20)? as usize;
        let name_len = u16_le(bytes, pos + 28)? as usize;
        let extra_len = u16_le(bytes, pos + 30)? as usize;
        let comment_len = u16_le(bytes, pos + 32)? as usize;
        let local_offset = u32_le(bytes, pos + 42)? as usize;
        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let name_bytes = bytes
            .get(name_start..name_end)
            .ok_or_else(|| "ZIP-Dateiname ist unvollständig.".to_string())?;
        let name = String::from_utf8_lossy(name_bytes).to_string();
        pos = name_end
            .checked_add(extra_len)
            .and_then(|value| value.checked_add(comment_len))
            .ok_or_else(|| "ZIP-Verzeichnis ist ungültig.".to_string())?;

        if bytes.get(local_offset..local_offset + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
            return Err("ZIP-Dateikopf ist ungültig.".to_string());
        }
        let local_name_len = u16_le(bytes, local_offset + 26)? as usize;
        let local_extra_len = u16_le(bytes, local_offset + 28)? as usize;
        let data_start = local_offset
            .checked_add(30)
            .and_then(|value| value.checked_add(local_name_len))
            .and_then(|value| value.checked_add(local_extra_len))
            .ok_or_else(|| "ZIP-Dateikopf ist ungültig.".to_string())?;
        let data_end = data_start
            .checked_add(compressed_size)
            .ok_or_else(|| "ZIP-Datei ist unvollständig.".to_string())?;
        let data = bytes
            .get(data_start..data_end)
            .ok_or_else(|| "ZIP-Datei ist unvollständig.".to_string())?;

        let content = match method {
            0 => data.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(data);
                let mut out = Vec::new();
                decoder
                    .read_to_end(&mut out)
                    .map_err(|error| format!("ZIP-Datei konnte nicht entpackt werden: {error}"))?;
                out
            }
            other => return Err(format!("ZIP-Kompression {other} wird nicht unterstützt.")),
        };
        files.insert(name, content);
    }
    Ok(files)
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Write a ZIP archive with deflated entries. Entry order is kept.
pub fn write_zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    if entries.len() > usize::from(u16::MAX) {
        return Err("ZIP-Datei enthält zu viele Einträge.".to_string());
    }
    let mut out: Vec<u8> = Vec::new();
    let mut directory: Vec<u8> = Vec::new();
    for (name, data) in entries {
        let name_bytes = name.as_bytes();
        if name_bytes.len() > usize::from(u16::MAX) {
            return Err("ZIP-Dateiname ist zu lang.".to_string());
        }
        if data.len() > u32::MAX as usize {
            return Err("ZIP-Eintrag ist zu groß.".to_string());
        }
        let mut crc = Crc::new();
        crc.update(data);
        let checksum = crc.sum();
        let mut encoder =
            DeflateEncoder::new(Vec::new(), Compression::new(6));
        encoder
            .write_all(data)
            .map_err(|error| format!("ZIP-Datei konnte nicht geschrieben werden: {error}"))?;
        let compressed = encoder
            .finish()
            .map_err(|error| format!("ZIP-Datei konnte nicht geschrieben werden: {error}"))?;
        let local_offset = out.len() as u32;

        // Local file header (version 20, UTF-8 names, method 8 = deflate).
        push_u32(&mut out, 0x0403_4b50);
        push_u16(&mut out, 20);
        push_u16(&mut out, 0x0800);
        push_u16(&mut out, 8);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0x0021);
        push_u32(&mut out, checksum);
        push_u32(&mut out, compressed.len() as u32);
        push_u32(&mut out, data.len() as u32);
        push_u16(&mut out, name_bytes.len() as u16);
        push_u16(&mut out, 0);
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        // Central directory entry.
        push_u32(&mut directory, 0x0201_4b50);
        push_u16(&mut directory, 20);
        push_u16(&mut directory, 20);
        push_u16(&mut directory, 0x0800);
        push_u16(&mut directory, 8);
        push_u16(&mut directory, 0);
        push_u16(&mut directory, 0x0021);
        push_u32(&mut directory, checksum);
        push_u32(&mut directory, compressed.len() as u32);
        push_u32(&mut directory, data.len() as u32);
        push_u16(&mut directory, name_bytes.len() as u16);
        push_u16(&mut directory, 0);
        push_u16(&mut directory, 0);
        push_u16(&mut directory, 0);
        push_u16(&mut directory, 0);
        push_u32(&mut directory, 0);
        push_u32(&mut directory, local_offset);
        directory.extend_from_slice(name_bytes);
    }

    let directory_offset = out.len() as u32;
    let directory_size = directory.len() as u32;
    out.extend_from_slice(&directory);
    push_u32(&mut out, 0x0605_4b50);
    push_u16(&mut out, 0);
    push_u16(&mut out, 0);
    push_u16(&mut out, entries.len() as u16);
    push_u16(&mut out, entries.len() as u16);
    push_u32(&mut out, directory_size);
    push_u32(&mut out, directory_offset);
    push_u16(&mut out, 0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_deflated_archives() {
        let entries: [(&str, &[u8]); 3] = [
            ("[Content_Types].xml", b"<Types>a & b</Types>"),
            ("xl/worksheets/sheet1.xml", b"<worksheet/>"),
            ("xl/media/blank.bin", &[0u8, 1, 2, 255]),
        ];
        let archive = write_zip(&entries).expect("write zip");
        assert_eq!(&archive[..4], &[0x50, 0x4b, 0x03, 0x04]);
        let files = read_zip(&archive).expect("read zip");
        assert_eq!(files.len(), 3);
        assert_eq!(files["[Content_Types].xml"], entries[0].1);
        assert_eq!(files["xl/worksheets/sheet1.xml"], entries[1].1);
        assert_eq!(files["xl/media/blank.bin"], entries[2].1);
        assert!(write_zip(&[]).is_ok());
    }
}
