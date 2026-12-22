use std::collections::HashSet;
use std::time::Instant;

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::Result;
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{
    FileExtent, FileKind, Recoverability, ScanStage,
};
use recoverx_core::modules::signature_scanner::{
    CarvingMode, CarvedFile, SignatureScanOptions, SignatureScanner,
};

use crate::util::{build_file, elapsed_ms, read_up_to, report_progress, u16le, u32le};

const SCAN_CHUNK: usize = 4 * 1024 * 1024;
const OVERLAP: usize = 64;
const DEFAULT_MAX_FILE: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MagicKind {
    Jpeg,
    Png,
    Gif,
    Pdf,
    Zip,
    Sqlite,
    Mp4,
}

impl MagicKind {
    fn extension(self) -> &'static str {
        match self {
            MagicKind::Jpeg => "jpg",
            MagicKind::Png => "png",
            MagicKind::Gif => "gif",
            MagicKind::Pdf => "pdf",
            MagicKind::Zip => "zip",
            MagicKind::Sqlite => "sqlite",
            MagicKind::Mp4 => "mp4",
        }
    }

    fn file_kind(self) -> FileKind {
        match self {
            MagicKind::Jpeg | MagicKind::Png | MagicKind::Gif => FileKind::Image,
            MagicKind::Pdf => FileKind::Document,
            MagicKind::Zip => FileKind::Archive,
            MagicKind::Sqlite => FileKind::Other,
            MagicKind::Mp4 => FileKind::Video,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MagicCarver;

#[derive(Debug, Clone)]
pub struct CarveOutcome {
    pub files: Vec<CarvedFile>,
    pub bytes_scanned: u64,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

impl SignatureScanner for MagicCarver {
    fn carve(
        &self,
        reader: &mut dyn BlockReader,
        options: &SignatureScanOptions,
        control: &dyn ScanControl,
    ) -> Result<Vec<CarvedFile>> {
        carve_signatures(reader, options, control)
    }
}

pub fn carve_signatures(
    reader: &mut dyn BlockReader,
    options: &SignatureScanOptions,
    control: &dyn ScanControl,
) -> Result<Vec<CarvedFile>> {
    Ok(carve_detailed(reader, options, control)?.files)
}

/// Signature carving that also returns measured byte/cancel statistics so the
/// engine never has to guess how much of the source was actually scanned.
pub fn carve_detailed(
    reader: &mut dyn BlockReader,
    options: &SignatureScanOptions,
    control: &dyn ScanControl,
) -> Result<CarveOutcome> {
    let started = Instant::now();
    let base = options.scan.start_offset_bytes.unwrap_or(0);
    let available = reader.size_bytes().saturating_sub(base);
    let region_size = options
        .scan
        .length_bytes
        .unwrap_or(available)
        .min(available);
    let region_end = base.saturating_add(region_size);
    let max_file = options
        .max_file_size_bytes
        .unwrap_or(DEFAULT_MAX_FILE)
        .max(4096);
    let mut files: Vec<CarvedFile> = Vec::new();
    let mut seen_starts: HashSet<u64> = HashSet::new();
    let mut next_id = 0u64;
    let mut bytes_processed = 0u64;
    let mut cancelled = false;
    let mut position = base;

    report_progress(control, started, ScanStage::CarvingSignatures, 0, region_size, 0);
    while position < region_end {
        if control.is_cancelled() {
            cancelled = true;
            break;
        }
        let read_len = (region_end - position).min((SCAN_CHUNK + OVERLAP) as u64) as usize;
        let buffer = read_up_to(reader, position, read_len)?;
        if buffer.is_empty() {
            break;
        }
        let candidates = find_signatures(&buffer, position);
        for (candidate_start, kind) in candidates {
            if control.is_cancelled() {
                cancelled = true;
                break;
            }
            if candidate_start < base || candidate_start >= region_end {
                continue;
            }
            if !seen_starts.insert(candidate_start) {
                continue;
            }
            let limit = region_end.min(candidate_start.saturating_add(max_file));
            if let Some(outcome) = resolve_candidate(reader, kind, candidate_start, limit, options.mode, control)? {
                let extension = carved_extension(reader, kind, candidate_start)?;
                let name = format!("carved_{:08x}.{extension}", candidate_start);
                let size = outcome.end.saturating_sub(candidate_start);
                if size == 0 {
                    continue;
                }
                let id = format!("f{:06}", next_id);
                next_id += 1;
                let extents = vec![FileExtent {
                    offset_bytes: candidate_start,
                    length_bytes: size,
                    sparse: false,
                }];
                let file = build_file(
                    id,
                    name.clone(),
                    Some(format!("/carved/{name}")),
                    size,
                    kind.file_kind(),
                    if outcome.complete { Recoverability::Good } else { Recoverability::Partial },
                    true,
                    extents,
                    None,
                );
                files.push(CarvedFile {
                    file,
                    signature: extension.to_string(),
                    end_offset: Some(candidate_start + size),
                });
            }
        }
        let advance = (buffer.len() as u64).min(SCAN_CHUNK as u64).min(region_end.saturating_sub(position));
        if advance == 0 {
            break;
        }
        position = position.saturating_add(advance);
        bytes_processed = bytes_processed.saturating_add(advance);
        report_progress(
            control,
            started,
            ScanStage::CarvingSignatures,
            bytes_processed,
            region_size,
            files.len() as u64,
        );
        if buffer.len() < read_len {
            break;
        }
    }
    report_progress(
        control,
        started,
        if cancelled { ScanStage::Cancelled } else { ScanStage::Completed },
        bytes_processed,
        region_size,
        files.len() as u64,
    );
    Ok(CarveOutcome {
        files,
        bytes_scanned: bytes_processed,
        cancelled,
        elapsed_ms: elapsed_ms(started),
    })
}

struct CandidateOutcome {
    end: u64,
    complete: bool,
}

/// MP4 and QuickTime MOV share the ISO BMFF `ftyp` layout; distinguish them
/// by the major brand so carved files get the right extension and MIME type.
fn carved_extension(
    reader: &mut dyn BlockReader,
    kind: MagicKind,
    start: u64,
) -> Result<&'static str> {
    if kind == MagicKind::Mp4 {
        let head = read_up_to(reader, start, 12)?;
        if head.len() >= 12 && &head[8..12] == b"qt  " {
            return Ok("mov");
        }
    }
    Ok(kind.extension())
}

fn resolve_candidate(
    reader: &mut dyn BlockReader,
    kind: MagicKind,
    start: u64,
    limit: u64,
    mode: CarvingMode,
    control: &dyn ScanControl,
) -> Result<Option<CandidateOutcome>> {
    if control.is_cancelled() {
        return Ok(None);
    }
    let min_header = match kind {
        MagicKind::Jpeg => 3,
        MagicKind::Png => 8,
        MagicKind::Gif => 6,
        MagicKind::Pdf => 5,
        MagicKind::Zip => 4,
        MagicKind::Sqlite => 16,
        MagicKind::Mp4 => 12,
    };
    let max_limit = limit.max(start + min_header);
    let validated = validate_structure(reader, kind, start, max_limit, control)?;
    match mode {
        CarvingMode::Conservative => {
            let next = find_next_signature(reader, start + min_header + 8, max_limit, control)?;
            let end = next.unwrap_or(max_limit);
            Ok(Some(CandidateOutcome {
                end,
                complete: next.is_some(),
            }))
        }
        CarvingMode::Validated => match validated {
            Some(false) => Ok(None),
            Some(true) => {
                let end = find_validated_end(reader, kind, start, max_limit, control)?;
                match end {
                    Some(end) => Ok(Some(CandidateOutcome { end, complete: true })),
                    None => {
                        let next = find_next_signature(reader, start + min_header + 8, max_limit, control)?;
                        Ok(Some(CandidateOutcome {
                            end: next.unwrap_or(max_limit),
                            complete: false,
                        }))
                    }
                }
            }
            None => {
                let next = find_next_signature(reader, start + min_header + 8, max_limit, control)?;
                Ok(Some(CandidateOutcome {
                    end: next.unwrap_or(max_limit),
                    complete: false,
                }))
            }
        },
    }
}

/// Returns Some(true) for a valid header, Some(false) for clearly invalid
/// headers, None for valid-but-truncated / unknown-end candidates.
fn validate_structure(
    reader: &mut dyn BlockReader,
    kind: MagicKind,
    start: u64,
    limit: u64,
    _control: &dyn ScanControl,
) -> Result<Option<bool>> {
    let available = limit.saturating_sub(start);
    if available < 8 {
        return Ok(None);
    }
    match kind {
        MagicKind::Jpeg => {
            let head = read_up_to(reader, start, 4)?;
            if head.len() < 4 || head[0] != 0xFF || head[1] != 0xD8 || head[2] != 0xFF {
                return Ok(Some(false));
            }
            let marker = head[3];
            if marker == 0x00 || marker == 0xFF {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
        MagicKind::Png => {
            let head = read_up_to(reader, start, 33)?;
            if head.len() < 33 || &head[0..8] != b"\x89PNG\r\n\x1a\n" {
                return Ok(Some(false));
            }
            let length = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
            if &head[12..16] != b"IHDR" || length != 13 {
                return Ok(Some(false));
            }
            let width = u32::from_be_bytes([head[16], head[17], head[18], head[19]]);
            let height = u32::from_be_bytes([head[20], head[21], head[22], head[23]]);
            if width == 0 || height == 0 {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
        MagicKind::Gif => {
            let head = read_up_to(reader, start, 13)?;
            if head.len() < 13 || (&head[0..6] != b"GIF87a" && &head[0..6] != b"GIF89a") {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
        MagicKind::Pdf => {
            let head = read_up_to(reader, start, 1024)?;
            if !head.starts_with(b"%PDF-") {
                return Ok(Some(false));
            }
            if head.len() < 8 || !head[5].is_ascii_digit() || head[6] != b'.' {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
        MagicKind::Zip => {
            let head = read_up_to(reader, start, 30)?;
            if head.len() < 30 || &head[0..4] != b"PK\x03\x04" {
                return Ok(Some(false));
            }
            let version = u16le(&head, 4).unwrap_or(0);
            let name_len = u16le(&head, 26).unwrap_or(0);
            if version > 100 || name_len == 0 || name_len > 4096 {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
        MagicKind::Sqlite => {
            let head = read_up_to(reader, start, 100)?;
            if head.len() < 100 || !head.starts_with(b"SQLite format 3\0") {
                return Ok(Some(false));
            }
            let page_size_raw = u16::from_be_bytes([head[16], head[17]]);
            let page_size = if page_size_raw == 1 { 65536 } else { page_size_raw as u32 };
            if page_size < 512 || page_size > 65536 || !page_size.is_power_of_two() {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
        MagicKind::Mp4 => {
            let head = read_up_to(reader, start, 16)?;
            if head.len() < 16 || &head[4..8] != b"ftyp" {
                return Ok(Some(false));
            }
            let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
            if size < 16 && size != 1 && size != 0 {
                return Ok(Some(false));
            }
            Ok(Some(true))
        }
    }
}

/// ISO-BMFF box types are four printable ASCII bytes (QuickTime metadata
/// types may use the © byte `0xA9`) and are never all spaces/nulls.
fn is_plausible_box_type(box_type: &[u8]) -> bool {
    box_type.len() == 4
        && box_type
            .iter()
            .all(|byte| (0x20..=0x7e).contains(byte) || *byte == 0xa9)
        && box_type.iter().any(|byte| *byte != b' ')
}

fn find_validated_end(
    reader: &mut dyn BlockReader,
    kind: MagicKind,
    start: u64,
    limit: u64,
    control: &dyn ScanControl,
) -> Result<Option<u64>> {
    match kind {
        MagicKind::Jpeg => {
            let pos = find_sequence(reader, start + 3, limit, &[0xFF, 0xD9], control)?;
            Ok(pos.map(|position| position + 2))
        }
        MagicKind::Png => {
            let mut position = start + 8;
            let mut guard = 0usize;
            while position + 12 <= limit && guard < 1_000_000 {
                if control.is_cancelled() {
                    return Ok(None);
                }
                guard += 1;
                let header = read_up_to(reader, position, 8)?;
                if header.len() < 8 {
                    return Ok(None);
                }
                let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as u64;
                let chunk_type = &header[4..8];
                if length > 256 * 1024 * 1024 {
                    return Ok(None);
                }
                let next = position.saturating_add(12).saturating_add(length);
                if next > limit {
                    return Ok(None);
                }
                if chunk_type == b"IEND" {
                    return Ok(Some(next));
                }
                position = next;
            }
            Ok(None)
        }
        MagicKind::Gif => {
            let pos = find_byte(reader, start + 13, limit, 0x3B, control)?;
            Ok(pos.map(|position| position + 1))
        }
        MagicKind::Pdf => {
            let pos = find_sequence(reader, start + 5, limit, b"%%EOF", control)?;
            Ok(pos.map(|position| position + 5))
        }
        MagicKind::Zip => {
            let mut pos = start + 30;
            let mut guard = 0usize;
            while pos + 22 <= limit && guard < 1_000_000 {
                if control.is_cancelled() {
                    return Ok(None);
                }
                guard += 1;
                let Some(found) = find_sequence(reader, pos, limit, b"PK\x05\x06", control)? else {
                    return Ok(None);
                };
                let eocd = read_up_to(reader, found, 22)?;
                if eocd.len() < 22 {
                    return Ok(None);
                }
                let comment_len = u16le(&eocd, 20).unwrap_or(0) as u64;
                let end = found.saturating_add(22).saturating_add(comment_len);
                if end > limit {
                    return Ok(None);
                }
                let cd_size = u32le(&eocd, 12).unwrap_or(0) as u64;
                let cd_offset = u32le(&eocd, 16).unwrap_or(0) as u64;
                if cd_offset.saturating_add(cd_size) <= found.saturating_sub(start) {
                    return Ok(Some(end));
                }
                pos = found + 4;
            }
            Ok(None)
        }
        MagicKind::Sqlite => {
            let head = read_up_to(reader, start, 100)?;
            if head.len() < 100 {
                return Ok(None);
            }
            let page_size_raw = u16::from_be_bytes([head[16], head[17]]);
            let page_size = if page_size_raw == 1 { 65536u64 } else { page_size_raw as u64 };
            let page_count = u32::from_be_bytes([head[28], head[29], head[30], head[31]]) as u64;
            if page_count == 0 {
                return Ok(None);
            }
            let end = start.saturating_add(page_size.saturating_mul(page_count));
            if end <= limit {
                Ok(Some(end))
            } else {
                Ok(None)
            }
        }
        MagicKind::Mp4 => {
            let mut position = start;
            let mut guard = 0usize;
            let mut saw_ftyp = false;
            while position + 8 <= limit && guard < 100_000 {
                if control.is_cancelled() {
                    return Ok(None);
                }
                guard += 1;
                let header = read_up_to(reader, position, 16)?;
                if header.len() < 8 {
                    return Ok(None);
                }
                let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as u64;
                let box_type = &header[4..8];
                if !is_plausible_box_type(box_type) {
                    // Zero padding or unrelated data after the last box marks the
                    // real end of the carved file instead of extending to the cap.
                    return Ok(if saw_ftyp && position > start {
                        Some(position)
                    } else {
                        None
                    });
                }
                if !saw_ftyp {
                    if box_type != b"ftyp" {
                        return Ok(None);
                    }
                    saw_ftyp = true;
                }
                let (box_size, header_size) = if size32 == 1 {
                    if header.len() < 16 {
                        return Ok(None);
                    }
                    let large = u64::from_be_bytes([
                        header[8], header[9], header[10], header[11], header[12], header[13],
                        header[14], header[15],
                    ]);
                    (large, 16u64)
                } else if size32 == 0 {
                    return Ok(Some(limit));
                } else {
                    (size32, 8u64)
                };
                if box_size < header_size {
                    return Ok(None);
                }
                let next = position.saturating_add(box_size);
                if next > limit {
                    return Ok(None);
                }
                position = next;
                if box_type == b"mdat" || box_type == b"moov" {
                    // Keep parsing top-level boxes so trailing metadata is kept.
                }
            }
            if saw_ftyp && position <= limit {
                Ok(Some(position))
            } else {
                Ok(None)
            }
        }
    }
}

fn find_byte(
    reader: &mut dyn BlockReader,
    start: u64,
    end: u64,
    byte: u8,
    control: &dyn ScanControl,
) -> Result<Option<u64>> {
    let mut position = start;
    while position < end {
        if control.is_cancelled() {
            return Ok(None);
        }
        let len = (end - position).min(1024 * 1024) as usize;
        let chunk = read_up_to(reader, position, len)?;
        if chunk.is_empty() {
            break;
        }
        if let Some(index) = chunk.iter().position(|candidate| *candidate == byte) {
            return Ok(Some(position + index as u64));
        }
        position = position.saturating_add(chunk.len() as u64);
        if chunk.len() < len {
            break;
        }
    }
    Ok(None)
}

fn find_sequence(
    reader: &mut dyn BlockReader,
    start: u64,
    end: u64,
    needle: &[u8],
    control: &dyn ScanControl,
) -> Result<Option<u64>> {
    if needle.is_empty() || start >= end {
        return Ok(None);
    }
    let overlap = needle.len().saturating_sub(1);
    let mut position = start;
    let mut carry: Vec<u8> = Vec::new();
    while position < end {
        if control.is_cancelled() {
            return Ok(None);
        }
        let len = (end - position).min(1024 * 1024) as usize;
        let chunk = read_up_to(reader, position, len)?;
        if chunk.is_empty() {
            break;
        }
        let mut window = Vec::with_capacity(carry.len() + chunk.len());
        window.extend_from_slice(&carry);
        window.extend_from_slice(&chunk);
        if let Some(index) = window.windows(needle.len()).position(|part| part == needle) {
            let absolute = position.saturating_sub(carry.len() as u64) + index as u64;
            if absolute >= start {
                return Ok(Some(absolute));
            }
        }
        let keep = overlap.min(window.len());
        carry = window[window.len() - keep..].to_vec();
        position = position.saturating_add(chunk.len() as u64);
        if chunk.len() < len {
            break;
        }
    }
    Ok(None)
}

fn find_signatures(buffer: &[u8], absolute_start: u64) -> Vec<(u64, MagicKind)> {
    let mut results = Vec::new();
    let length = buffer.len();
    let mut index = 0usize;
    while index < length {
        let byte = buffer[index];
        match byte {
            0xFF => {
                if index + 3 <= length && buffer[index + 1] == 0xD8 && buffer[index + 2] == 0xFF {
                    results.push((absolute_start + index as u64, MagicKind::Jpeg));
                }
            }
            0x89 => {
                if index + 8 <= length && &buffer[index..index + 8] == b"\x89PNG\r\n\x1a\n" {
                    results.push((absolute_start + index as u64, MagicKind::Png));
                }
            }
            b'G' => {
                if index + 6 <= length
                    && (&buffer[index..index + 6] == b"GIF87a" || &buffer[index..index + 6] == b"GIF89a")
                {
                    results.push((absolute_start + index as u64, MagicKind::Gif));
                }
            }
            b'%' => {
                if index + 5 <= length && &buffer[index..index + 5] == b"%PDF-" {
                    results.push((absolute_start + index as u64, MagicKind::Pdf));
                }
            }
            0x50 => {
                if index + 4 <= length && &buffer[index..index + 4] == b"PK\x03\x04" {
                    results.push((absolute_start + index as u64, MagicKind::Zip));
                }
            }
            b'S' => {
                if index + 16 <= length && &buffer[index..index + 16] == b"SQLite format 3\0" {
                    results.push((absolute_start + index as u64, MagicKind::Sqlite));
                }
            }
            b'f' => {
                if index >= 4
                    && index + 4 <= length
                    && &buffer[index..index + 4] == b"ftyp"
                {
                    let start_index = index - 4;
                    let size = u32::from_be_bytes([
                        buffer[start_index],
                        buffer[start_index + 1],
                        buffer[start_index + 2],
                        buffer[start_index + 3],
                    ]);
                    if size == 0 || size == 1 || size >= 16 {
                        results.push((absolute_start + start_index as u64, MagicKind::Mp4));
                    }
                }
            }
            _ => {}
        }
        index += 1;
    }
    results
}

fn find_next_signature(
    reader: &mut dyn BlockReader,
    start: u64,
    limit: u64,
    control: &dyn ScanControl,
) -> Result<Option<u64>> {
    let mut position = start;
    while position < limit {
        if control.is_cancelled() {
            return Ok(None);
        }
        let read_len = (limit - position).min((1024 * 1024 + OVERLAP) as u64) as usize;
        let buffer = read_up_to(reader, position, read_len)?;
        if buffer.is_empty() {
            break;
        }
        let candidates = find_signatures(&buffer, position);
        if let Some((candidate_start, _)) = candidates.into_iter().find(|(offset, _)| *offset >= start && *offset < limit) {
            return Ok(Some(candidate_start));
        }
        let advance = (buffer.len() as u64).saturating_sub(OVERLAP as u64).max(1);
        position = position.saturating_add(advance);
        if buffer.len() < read_len {
            break;
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::tests::MemoryReader;
    use recoverx_core::cancel::BasicScanControl;
    use recoverx_core::modules::quick_scanner::ScanOptions;

    #[test]
    fn carves_validated_png_from_raw_bytes() {
        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0]);
        png.extend_from_slice(&[0, 0, 0, 0]);
        png.extend_from_slice(&0u32.to_be_bytes());
        png.extend_from_slice(b"IEND");
        png.extend_from_slice(&[0, 0, 0, 0]);
        let mut disk = vec![0xAAu8; 4096];
        disk.extend_from_slice(&png);
        disk.extend_from_slice(&[0xBBu8; 256]);
        let mut reader = MemoryReader { data: disk };
        let options = SignatureScanOptions {
            scan: ScanOptions {
                device_id: "test:carve".into(),
                partition_id: None,
                start_offset_bytes: None,
                length_bytes: None,
                include_directories: false,
            },
            mode: CarvingMode::Validated,
            max_file_size_bytes: Some(1024 * 1024),
        };
        let control = BasicScanControl::new();
        let carved = MagicCarver.carve(&mut reader, &options, &control).unwrap();
        assert_eq!(carved.len(), 1);
        assert_eq!(carved[0].file.name, "carved_00001000.png");
        assert_eq!(carved[0].file.size_bytes as usize, png.len());
        assert_eq!(carved[0].signature, "png");
    }

    #[test]
    fn carves_mp4_and_quicktime_mov_variants() {
        let mut mp4 = Vec::new();
        mp4.extend_from_slice(&20u32.to_be_bytes());
        mp4.extend_from_slice(b"ftyp");
        mp4.extend_from_slice(b"isom");
        mp4.extend_from_slice(&0u32.to_be_bytes());
        mp4.extend_from_slice(b"isom");

        let mut mov = Vec::new();
        mov.extend_from_slice(&20u32.to_be_bytes());
        mov.extend_from_slice(b"ftyp");
        mov.extend_from_slice(b"qt  ");
        mov.extend_from_slice(&0u32.to_be_bytes());
        mov.extend_from_slice(b"qt  ");

        let mut disk = vec![0u8; 512];
        disk.extend_from_slice(&mp4);
        disk.extend_from_slice(&[0x11u8; 128]);
        disk.extend_from_slice(&mov);
        disk.extend_from_slice(&[0x22u8; 128]);

        let mut reader = MemoryReader { data: disk };
        let options = SignatureScanOptions {
            scan: ScanOptions {
                device_id: "test:video".into(),
                partition_id: None,
                start_offset_bytes: None,
                length_bytes: None,
                include_directories: false,
            },
            mode: CarvingMode::Validated,
            max_file_size_bytes: None,
        };
        let control = BasicScanControl::new();
        let carved = MagicCarver.carve(&mut reader, &options, &control).unwrap();
        let names: Vec<&str> = carved.iter().map(|entry| entry.file.name.as_str()).collect();
        assert!(names.contains(&"carved_00000200.mp4"), "names: {names:?}");
        assert!(names.contains(&"carved_00000294.mov"), "names: {names:?}");
        let mov_entry = carved
            .iter()
            .find(|entry| entry.file.name.ends_with(".mov"))
            .unwrap();
        assert_eq!(mov_entry.signature, "mov");
        assert_eq!(mov_entry.file.kind, FileKind::Video);
        assert!(mov_entry.file.size_bytes >= mov.len() as u64);
    }

    #[test]
    fn mp4_carving_stops_at_trailing_zero_padding() {
        let mut mov = Vec::new();
        mov.extend_from_slice(&20u32.to_be_bytes());
        mov.extend_from_slice(b"ftyp");
        mov.extend_from_slice(b"qt  ");
        mov.extend_from_slice(&0u32.to_be_bytes());
        mov.extend_from_slice(b"qt  ");
        let payload = b"MOVPAYLOAD";
        mov.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        mov.extend_from_slice(b"mdat");
        mov.extend_from_slice(payload);

        let mut disk = vec![0u8; 512];
        disk.extend_from_slice(&mov);
        disk.extend_from_slice(&[0u8; 2048]);

        let mut reader = MemoryReader { data: disk };
        let options = SignatureScanOptions {
            scan: ScanOptions {
                device_id: "test:mov-padding".into(),
                partition_id: None,
                start_offset_bytes: None,
                length_bytes: None,
                include_directories: false,
            },
            mode: CarvingMode::Validated,
            max_file_size_bytes: None,
        };
        let control = BasicScanControl::new();
        let carved = MagicCarver.carve(&mut reader, &options, &control).unwrap();
        assert_eq!(carved.len(), 1);
        assert_eq!(carved[0].file.name, "carved_00000200.mov");
        assert_eq!(carved[0].file.size_bytes, mov.len() as u64);
        assert_eq!(carved[0].signature, "mov");
    }

    #[test]
    fn rejects_false_positive_png_header() {
        let mut disk = vec![0u8; 1024];
        disk[100..108].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut reader = MemoryReader { data: disk };
        let options = SignatureScanOptions {
            scan: ScanOptions {
                device_id: "test:carve".into(),
                partition_id: None,
                start_offset_bytes: None,
                length_bytes: None,
                include_directories: false,
            },
            mode: CarvingMode::Validated,
            max_file_size_bytes: None,
        };
        let control = BasicScanControl::new();
        let carved = MagicCarver.carve(&mut reader, &options, &control).unwrap();
        assert!(carved.is_empty());
    }
}
