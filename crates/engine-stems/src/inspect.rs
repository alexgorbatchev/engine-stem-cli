//! Read-only container summary. Unlike conversion, it reads only the boxes it
//! reports, so containers that conversion rejects can still be inspected.

use anyhow::{Context, Result, ensure};
use serde::Serialize;

/// Field names are the published `info --json` contract.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Metadata {
    pub file_size: usize,
    pub mdat_offset: usize,
    pub mdat_size: usize,
    pub moov_offset: usize,
    pub moov_size: usize,
    pub sample_count: usize,
    pub chunk_count: usize,
    pub is_encrypted: bool,
    /// Always the Engine DJ stems layout; not read from the container.
    pub channel_count: usize,
    /// Always the Engine DJ stems rate; not read from the container.
    pub sample_rate: usize,
}

#[derive(Clone, Copy)]
struct Found {
    offset: usize,
    size: usize,
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
}

fn u64_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(8)?)?;
    usize::try_from(u64::from_be_bytes(bytes.try_into().ok()?)).ok()
}

fn find(data: &[u8], kind: &[u8; 4], start: usize, end: usize) -> Option<Found> {
    let mut offset = start;
    let end = end.min(data.len());
    while offset.checked_add(8)? <= end {
        let size = match u32_at(data, offset)? {
            0 => end - offset,
            1 => u64_at(data, offset + 8)?,
            size => size,
        };
        if &data[offset + 4..offset + 8] == kind {
            return Some(Found { offset, size });
        }
        if size < 8 {
            return None;
        }
        offset = offset.checked_add(size)?;
    }
    None
}

fn child(data: &[u8], parent: Found, kind: &[u8; 4]) -> Option<Found> {
    find(
        data,
        kind,
        parent.offset + 8,
        parent.offset.saturating_add(parent.size),
    )
}

fn required(data: &[u8], parent: Found, kind: &[u8; 4]) -> Result<Found> {
    child(data, parent, kind)
        .with_context(|| format!("no {} box found", String::from_utf8_lossy(kind)))
}

struct SampleTable<'data> {
    sample_count: usize,
    /// Zero when every sample has its own entry.
    constant_size: usize,
    sizes: &'data [u8],
    chunk_count: usize,
    wide: bool,
    chunks: &'data [u8],
    mapping: &'data [u8],
}

/// Returns the entry count and entries of a full box's table.
fn table<'data>(
    data: &'data [u8],
    found: Found,
    header: usize,
    entry: usize,
    name: &str,
) -> Result<(usize, &'data [u8])> {
    let count = u32_at(data, found.offset + header - 4)
        .with_context(|| format!("invalid {name} box offset/size"))?;
    let start = found.offset + header;
    let entries = count
        .checked_mul(entry)
        .and_then(|length| start.checked_add(length))
        .and_then(|end| data.get(start..end))
        .with_context(|| format!("truncated {name} box entries"))?;
    Ok((count, entries))
}

impl<'data> SampleTable<'data> {
    fn parse(data: &'data [u8], moov: Found) -> Result<Self> {
        let mut parent = moov;
        for kind in [b"trak", b"mdia", b"minf", b"stbl"] {
            parent = required(data, parent, kind)?;
        }
        let stsz = required(data, parent, b"stsz")?;
        let constant_size =
            u32_at(data, stsz.offset + 12).context("invalid stsz box offset/size")?;
        let entry = if constant_size == 0 { 4 } else { 0 };
        let (sample_count, sizes) = table(data, stsz, 20, entry, "stsz")?;
        let (offsets, wide) = match child(data, parent, b"co64") {
            Some(found) => (found, true),
            None => (required(data, parent, b"stco")?, false),
        };
        let (chunk_count, chunks) = table(data, offsets, 16, if wide { 8 } else { 4 }, "stco")?;
        let stsc = required(data, parent, b"stsc")?;
        let (_, mapping) = table(data, stsc, 16, 12, "stsc")?;
        Ok(Self {
            sample_count,
            constant_size,
            sizes,
            chunk_count,
            wide,
            chunks,
            mapping,
        })
    }

    fn size(&self, sample: usize) -> Option<usize> {
        if sample >= self.sample_count {
            None
        } else if self.constant_size == 0 {
            u32_at(self.sizes, sample * 4)
        } else {
            Some(self.constant_size)
        }
    }

    fn samples_in_chunk(&self, chunk: usize) -> usize {
        self.mapping
            .as_chunks::<12>()
            .0
            .iter()
            .take_while(|entry| u32_at(*entry, 0).is_some_and(|first| first <= chunk + 1))
            .last()
            .and_then(|entry| u32_at(entry, 4))
            .unwrap_or(1)
    }

    /// File offset of the second sample, which carries the first audible frame.
    fn second_sample_offset(&self) -> Option<usize> {
        let mut preceding = 0;
        for chunk in 0..self.chunk_count {
            let offset = if self.wide {
                u64_at(self.chunks, chunk * 8)?
            } else {
                u32_at(self.chunks, chunk * 4)?
            };
            let count = self.samples_in_chunk(chunk);
            if preceding + count > 1 {
                return if preceding == 1 {
                    Some(offset)
                } else {
                    offset.checked_add(self.size(0)?)
                };
            }
            preceding += count;
        }
        None
    }

    /// Probes the second sample: a plain AAC stems frame starts with a CPE(0)
    /// element (`0x20` or `0x21`); otherwise the payload is treated as encrypted.
    /// This mirrors the Go heuristic, including its first-byte-only test.
    fn is_encrypted(&self, data: &[u8]) -> bool {
        let Some((offset, size)) = self.second_sample_offset().zip(self.size(1)) else {
            return false;
        };
        let Some(sample) = offset
            .checked_add(size)
            .and_then(|end| data.get(offset..end))
        else {
            return false;
        };
        size >= 16 && !matches!(sample[0], 0x20 | 0x21)
    }
}

/// Summarizes an MP4 container and its first track.
pub fn inspect(data: &[u8]) -> Result<Metadata> {
    let whole = |kind| find(data, kind, 0, data.len());
    let mdat = whole(b"mdat").context("no mdat box found")?;
    let moov = whole(b"moov").context("no moov box found")?;
    let table = SampleTable::parse(data, moov).context("parsing sample table")?;
    ensure!(
        table.constant_size == 0 || table.sample_count <= data.len(),
        "parsing sample table: invalid constant sample count"
    );
    Ok(Metadata {
        file_size: data.len(),
        mdat_offset: mdat.offset,
        mdat_size: mdat.size,
        moov_offset: moov.offset,
        moov_size: moov.size,
        sample_count: table.sample_count,
        chunk_count: table.chunk_count,
        is_encrypted: table.is_encrypted(data),
        channel_count: 8,
        sample_rate: 44_100,
    })
}
