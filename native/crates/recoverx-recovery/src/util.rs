use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{
    FileExtent, FileKind, Recoverability, RecoverableFile, ScanProgress, ScanStage,
};

pub fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

pub fn read_up_to(reader: &mut dyn BlockReader, offset: u64, length: usize) -> Result<Vec<u8>> {
    if length == 0 {
        return Ok(Vec::new());
    }
    let mut buffer = vec![0u8; length];
    let mut filled = 0usize;
    while filled < length {
        let remaining = length - filled;
        let read = reader.read_at(offset.saturating_add(filled as u64), &mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read.min(remaining);
    }
    buffer.truncate(filled);
    Ok(buffer)
}

pub fn read_exact_range(reader: &mut dyn BlockReader, offset: u64, length: usize) -> Result<Vec<u8>> {
    let data = read_up_to(reader, offset, length)?;
    if data.len() != length {
        return Err(RecoverxError::io(
            format!("short read at offset {offset}: wanted {length} bytes, got {}", data.len()),
            std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "short read"),
        ));
    }
    Ok(data)
}

pub fn read_exact_into(reader: &mut dyn BlockReader, offset: u64, buffer: &mut [u8]) -> Result<()> {
    let mut filled = 0usize;
    while filled < buffer.len() {
        let read = reader.read_at(offset.saturating_add(filled as u64), &mut buffer[filled..])?;
        if read == 0 {
            return Err(RecoverxError::io(
                format!("short read at offset {offset}"),
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "short read"),
            ));
        }
        filled += read;
    }
    Ok(())
}

pub fn u16le(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

pub fn u32le(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

pub fn u64le(data: &[u8], offset: usize) -> Option<u64> {
    data.get(offset..offset + 8).map(|bytes| {
        u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ])
    })
}

pub fn i64le(data: &[u8], offset: usize) -> Option<i64> {
    data.get(offset..offset + 8).map(|bytes| {
        i64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ])
    })
}

pub fn utf16le_to_string(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

pub fn kind_from_extension(name: &str) -> FileKind {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "svg"
        | "ico" | "psd" | "raw" | "cr2" | "nef" | "arw" => FileKind::Image,
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg"
        | "3gp" => FileKind::Video,
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" | "aiff" => FileKind::Audio,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "cab" => FileKind::Archive,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pdf" | "txt" | "rtf" | "csv"
        | "json" | "xml" | "html" | "htm" | "md" | "log" | "odt" | "ods" | "odp" | "epub"
        | "tex" => FileKind::Document,
        "" => FileKind::Unknown,
        _ => FileKind::Other,
    }
}

pub fn kind_from_magic(bytes: &[u8]) -> Option<(&'static str, FileKind)> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("jpg", FileKind::Image));
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("png", FileKind::Image));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(("gif", FileKind::Image));
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(("pdf", FileKind::Document));
    }
    if bytes.starts_with(&[0x50, 0x4B, 0x03, 0x04]) {
        return Some(("zip", FileKind::Archive));
    }
    if bytes.starts_with(b"SQLite format 3\0") {
        return Some(("sqlite", FileKind::Other));
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return Some(("mp4", FileKind::Video));
    }
    None
}

pub fn classify_unknown_file(reader: &mut dyn BlockReader, extents: &[FileExtent]) -> (&'static str, FileKind) {
    let Some(first) = extents.first() else {
        return ("bin", FileKind::Unknown);
    };
    let probe_len = first.length_bytes.min(32) as usize;
    if let Ok(bytes) = read_up_to(reader, first.offset_bytes, probe_len) {
        if let Some((ext, kind)) = kind_from_magic(&bytes) {
            return (ext, kind);
        }
    }
    ("bin", FileKind::Unknown)
}

pub fn normalize_extents(mut extents: Vec<FileExtent>, size_bytes: u64) -> Vec<FileExtent> {
    extents.retain(|extent| extent.length_bytes > 0);
    let mut merged: Vec<FileExtent> = Vec::new();
    for extent in extents.drain(..) {
        if let Some(last) = merged.last_mut() {
            if last.sparse == extent.sparse
                && !last.sparse
                && last.offset_bytes + last.length_bytes == extent.offset_bytes
            {
                last.length_bytes = last.length_bytes.saturating_add(extent.length_bytes);
                continue;
            }
            if last.sparse == extent.sparse && last.sparse {
                last.length_bytes = last.length_bytes.saturating_add(extent.length_bytes);
                continue;
            }
        }
        merged.push(extent);
    }
    let mut remaining = size_bytes;
    let mut bounded = Vec::new();
    for extent in merged {
        if remaining == 0 {
            break;
        }
        let take = extent.length_bytes.min(remaining);
        if take > 0 {
            bounded.push(FileExtent {
                offset_bytes: extent.offset_bytes,
                length_bytes: take,
                sparse: extent.sparse,
            });
            remaining -= take;
        }
    }
    bounded
}

pub fn extents_total(extents: &[FileExtent]) -> u64 {
    extents.iter().map(|extent| extent.length_bytes).sum()
}

pub fn build_file(
    id: String,
    name: String,
    original_path: Option<String>,
    size_bytes: u64,
    kind: FileKind,
    recoverability: Recoverability,
    deleted: bool,
    extents: Vec<FileExtent>,
    inline_data: Option<Vec<u8>>,
) -> RecoverableFile {
    let source_offset = extents.first().map(|extent| extent.offset_bytes);
    let preview_available = inline_data.is_some() || !extents.is_empty() || size_bytes == 0;
    RecoverableFile {
        id,
        name,
        original_path,
        size_bytes,
        kind,
        recoverability,
        source_offset,
        deleted,
        preview_available,
        extents,
        inline_data,
    }
}

pub fn join_path(parent: &str, name: &str) -> String {
    if parent.is_empty() || parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", parent.trim_end_matches('/'), name)
    }
}

pub fn sanitize_segment(segment: &str) -> String {
    let cleaned: String = segment
        .chars()
        .map(|ch| {
            if ch == '/' || ch == '\\' || ch == '\0' || ch == ':' || ch.is_control() {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "_".to_string()
    } else {
        trimmed
    }
}

pub fn report_progress(
    control: &dyn ScanControl,
    started: Instant,
    stage: ScanStage,
    bytes_processed: u64,
    total_bytes: u64,
    files_found: u64,
) {
    control.report_progress(ScanProgress {
        stage,
        bytes_processed,
        total_bytes,
        files_found,
        elapsed_ms: elapsed_ms(started),
    });
}

pub fn unique_scan_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("scan-{}-{nanos}", std::process::id())
}

pub fn sleep_brief() {
    std::thread::sleep(Duration::from_millis(0));
}
