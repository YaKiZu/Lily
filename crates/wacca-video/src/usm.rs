//! CRI Sofdec2 `.usm` demuxer (06-visuals §1 "Chunk layout").
//!
//! A USM file is a sequence of big-endian chunks:
//! `sig[4] size u32 | u8 0, u8 payload_off, u16 pad | u8 chno, u16, u8 type | u32 frame_time, u32 frame_rate | 8 bytes`
//! with the payload at `[8 + payload_off, 8 + size - pad)`. Concatenating the `@SFV` data payloads gives the
//! MPEG-1 elementary stream; every data chunk holds exactly one picture (verified on the game's files).

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use crate::Error;

/// Bytes before `payload_off` is counted (signature + size).
const PREFIX: usize = 8;
/// Fixed part of the chunk header: prefix + the 0x18-byte header that `payload_off` usually points past.
const HEADER: usize = PREFIX + 0x18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// `CRID`: file directory (@UTF table).
    Crid,
    /// `@SFV`: video.
    Video,
    /// `@SFA`: audio (the game's movies have none).
    Audio,
    /// Anything else (`@SBT` subtitles, `@CUE`, `@ALP` alpha, ...): skipped.
    Other([u8; 4]),
}

impl Stream {
    fn from_sig(sig: [u8; 4]) -> Self {
        match &sig {
            b"CRID" => Self::Crid,
            b"@SFV" => Self::Video,
            b"@SFA" => Self::Audio,
            _ => Self::Other(sig),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    Data,
    /// @UTF header table.
    Header,
    /// `#HEADER END` / `#METADATA END` / `#CONTENTS END` markers.
    End,
    /// Seek / metadata table.
    Seek,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkHeader {
    pub stream: Stream,
    pub channel: u8,
    pub data_type: DataType,
    /// Presentation time in units of `frame_rate`-dependent ticks (≈ 1/3000 s, informational only).
    pub frame_time: u32,
    /// Frames per 100 s (6000 = 60.00 fps).
    pub frame_rate: u32,
    /// Bytes from the start of the chunk to the payload.
    pub payload_start: usize,
    pub payload_len: usize,
    /// Bytes from the start of this chunk to the next one.
    pub total_len: usize,
}

/// Parse the fixed header at the start of `b` (needs at least 0x20 bytes).
pub fn parse_header(b: &[u8]) -> Result<ChunkHeader, Error> {
    let h: &[u8; HEADER] = b
        .get(..HEADER)
        .and_then(|h| h.try_into().ok())
        .ok_or(Error::Usm("truncated chunk header"))?;
    let be32 = |o: usize| u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let size = be32(4) as usize;
    let payload_off = usize::from(h[9]);
    let pad = usize::from(u16::from_be_bytes([h[10], h[11]]));
    let payload_len = size
        .checked_sub(payload_off + pad)
        .ok_or(Error::Usm("chunk payload offset/padding exceed its size"))?;
    if PREFIX + payload_off < HEADER {
        return Err(Error::Usm("chunk payload overlaps its header"));
    }
    let data_type = match h[15] & 3 {
        0 => DataType::Data,
        1 => DataType::Header,
        2 => DataType::End,
        _ => DataType::Seek,
    };
    Ok(ChunkHeader {
        stream: Stream::from_sig([h[0], h[1], h[2], h[3]]),
        channel: h[12],
        data_type,
        frame_time: be32(16),
        frame_rate: be32(20),
        payload_start: PREFIX + payload_off,
        payload_len,
        total_len: PREFIX + size,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub header: ChunkHeader,
    pub payload: Vec<u8>,
}

/// Reads chunks one by one from a byte stream (the file is streamed, never loaded whole).
#[derive(Debug)]
pub struct ChunkReader<R> {
    inner: R,
}

impl<R: Read> ChunkReader<R> {
    pub fn new(inner: R) -> Self {
        Self { inner }
    }

    /// The next chunk, `None` at a clean end of stream.
    pub fn next_chunk(&mut self) -> Result<Option<Chunk>, Error> {
        let mut head = [0u8; HEADER];
        match self.inner.read_exact(&mut head[..1]) {
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            r => r?,
        }
        self.inner.read_exact(&mut head[1..])?;
        let header = parse_header(&head)?;
        let mut rest = vec![0; header.total_len.saturating_sub(HEADER)];
        self.inner.read_exact(&mut rest)?;
        let start = header.payload_start - HEADER;
        let payload = rest
            .get(start..start + header.payload_len)
            .ok_or(Error::Usm("chunk payload past its end"))?
            .to_vec();
        Ok(Some(Chunk { header, payload }))
    }

    /// The next `@SFV` data payload (one picture), skipping every other chunk.
    pub fn next_picture(&mut self) -> Result<Option<Chunk>, Error> {
        while let Some(c) = self.next_chunk()? {
            if c.header.stream == Stream::Video && c.header.data_type == DataType::Data {
                return Ok(Some(c));
            }
        }
        Ok(None)
    }
}

/// MPEG-1 sequence header fields (ISO 11172-2 §2.4.2.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SequenceHeader {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

/// Finds and parses the first sequence header (`00 00 01 B3`) in `es`.
pub fn sequence_header(es: &[u8]) -> Option<SequenceHeader> {
    let at = es.windows(4).position(|w| w == [0, 0, 1, 0xB3])?;
    let b = es.get(at + 4..at + 8)?;
    let width = (u32::from(b[0]) << 4) | (u32::from(b[1]) >> 4);
    let height = ((u32::from(b[1]) & 0xF) << 8) | u32::from(b[2]);
    let fps = match b[3] & 0xF {
        1 => 24000.0 / 1001.0,
        2 => 24.0,
        3 => 25.0,
        4 => 30000.0 / 1001.0,
        5 => 30.0,
        6 => 50.0,
        7 => 60000.0 / 1001.0,
        8 => 60.0,
        _ => return None,
    };
    Some(SequenceHeader { width, height, fps })
}

/// Entry from a USM `@SFV` `VIDEO_SEEKINFO` table (`DataType::Seek`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeekEntry {
    pub byte_offset: u64,
    pub frame_index: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StreamProbe {
    pub has_video: bool,
    pub sequence: Option<SequenceHeader>,
    pub seek_table: Vec<SeekEntry>,
}

/// Parses a big-endian CRI `@UTF` `VIDEO_SEEKINFO` payload (`ofs_byte`, `ofs_frmid`), returning
/// sorted `(byte_offset, frame_index)` GOP entry points. Returns empty when invalid or absent.
pub fn parse_seek_info(payload: &[u8]) -> Vec<SeekEntry> {
    if !payload.starts_with(b"@UTF") || payload.len() < 8 + 24 {
        return Vec::new();
    }
    let table_size = u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    let Some(u) = payload.get(8..8 + table_size) else {
        return Vec::new();
    };
    if u.len() < 24 {
        return Vec::new();
    }
    let u16_at = |b: &[u8], o: usize| u16::from_be_bytes([b[o], b[o + 1]]);
    let u32_at = |b: &[u8], o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);

    let rows_off = usize::from(u16_at(u, 2));
    let str_off = u32_at(u, 4) as usize;
    let data_off = u32_at(u, 8) as usize;
    let ncols = usize::from(u16_at(u, 16));
    let row_w = usize::from(u16_at(u, 18));
    let nrows = u32_at(u, 20) as usize;
    if rows_off > u.len() || str_off > data_off || data_off > u.len() || nrows == 0 || row_w == 0 {
        return Vec::new();
    }
    let strings = &u[str_off..data_off];
    let col_name = |off: usize| -> Option<&str> {
        let tail = strings.get(off..)?;
        let nul = tail.iter().position(|&b| b == 0)?;
        std::str::from_utf8(&tail[..nul]).ok()
    };

    #[derive(Clone, Copy)]
    enum Store {
        Const(u64),
        Row(usize, u8),
        Zero,
    }
    let val_len = |typ: u8| -> Option<usize> {
        match typ {
            0 | 1 => Some(1),
            2 | 3 => Some(2),
            4 | 5 | 8 | 0xA => Some(4),
            6 | 7 | 9 | 0xB => Some(8),
            0xC => Some(16),
            _ => None,
        }
    };
    let read_uint = |b: &[u8], o: usize, typ: u8| -> Option<u64> {
        match typ {
            0 | 1 => b.get(o).map(|&v| u64::from(v)),
            2 | 3 => b
                .get(o..o + 2)
                .map(|s| u64::from(u16::from_be_bytes([s[0], s[1]]))),
            4 | 5 => b
                .get(o..o + 4)
                .map(|s| u64::from(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))),
            6 | 7 => b
                .get(o..o + 8)
                .map(|s| u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])),
            _ => None,
        }
    };

    let mut p = 24usize;
    let mut row_cursor = 0usize;
    let mut ofs_byte = None;
    let mut ofs_frmid = None;
    for _ in 0..ncols {
        let Some(&flags) = u.get(p) else {
            return Vec::new();
        };
        let Some(nm_off) = u.get(p + 1..p + 5) else {
            return Vec::new();
        };
        let name =
            col_name(u32::from_be_bytes([nm_off[0], nm_off[1], nm_off[2], nm_off[3]]) as usize);
        p += 5;
        let storage = flags & 0xF0;
        let typ = flags & 0x0F;
        let Some(len) = val_len(typ) else {
            return Vec::new();
        };
        let store = match storage {
            0x30 | 0x70 => {
                let c = read_uint(u, p, typ).unwrap_or(0);
                p += len;
                Store::Const(c)
            }
            0x50 => {
                let off = row_cursor;
                row_cursor += len;
                Store::Row(off, typ)
            }
            _ => Store::Zero,
        };
        if name == Some("ofs_byte") {
            ofs_byte = Some(store);
        } else if name == Some("ofs_frmid") {
            ofs_frmid = Some(store);
        }
    }
    let (Some(byte_col), Some(frame_col)) = (ofs_byte, ofs_frmid) else {
        return Vec::new();
    };
    let Some(rows_end) = rows_off.checked_add(nrows.saturating_mul(row_w)) else {
        return Vec::new();
    };
    if rows_end > u.len() {
        return Vec::new();
    }
    let read_cell = |row_off: usize, col: Store| -> Option<u64> {
        match col {
            Store::Const(v) => Some(v),
            Store::Row(off, typ) => read_uint(u, row_off + off, typ),
            Store::Zero => Some(0),
        }
    };
    let mut entries = Vec::with_capacity(nrows);
    for r in 0..nrows {
        let row_off = rows_off + r * row_w;
        if let (Some(byte_offset), Some(frame_index)) =
            (read_cell(row_off, byte_col), read_cell(row_off, frame_col))
        {
            entries.push(SeekEntry {
                byte_offset,
                frame_index,
            });
        }
    }
    entries.sort_by_key(|e| (e.frame_index, e.byte_offset));
    entries
}

/// Reads the header chunks of a `.usm` stream to extract any preceding `VIDEO_SEEKINFO` table and
/// the first `@SFV` data packet's [`SequenceHeader`].
pub fn probe_stream(r: &mut impl Read) -> Result<StreamProbe, Error> {
    let mut reader = ChunkReader::new(r);
    let mut seek_table = Vec::new();
    while let Some(c) = reader.next_chunk()? {
        if c.header.stream != Stream::Video {
            continue;
        }
        match c.header.data_type {
            DataType::Seek if seek_table.is_empty() => {
                seek_table = parse_seek_info(&c.payload);
            }
            DataType::Data => {
                return Ok(StreamProbe {
                    has_video: true,
                    sequence: sequence_header(&c.payload),
                    seek_table,
                });
            }
            _ => {}
        }
    }
    Ok(StreamProbe {
        has_video: false,
        sequence: None,
        seek_table,
    })
}

/// Largest seek-table entry with `frame_index <= target_frame`.
pub fn seek_entry_for_frame(table: &[SeekEntry], target_frame: u64) -> Option<SeekEntry> {
    let idx = table.partition_point(|e| e.frame_index <= target_frame);
    idx.checked_sub(1).and_then(|i| table.get(i).copied())
}

/// Verifies that `byte_offset` points to a video data chunk beginning with a sequence header,
/// ensuring FFmpeg can start decoding cleanly from there without reading earlier packets.
pub fn valid_gop_chunk(r: &mut (impl Read + Seek), byte_offset: u64) -> bool {
    if r.seek(SeekFrom::Start(byte_offset)).is_err() {
        return false;
    }
    matches!(
        ChunkReader::new(r).next_chunk(),
        Ok(Some(c))
            if c.header.stream == Stream::Video
                && c.header.data_type == DataType::Data
                && sequence_header(&c.payload).is_some()
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A chunk with the game's layout: payload_off 0x18, `pad` zero bytes of padding.
    pub(crate) fn chunk(
        sig: &[u8; 4],
        data_type: u8,
        frame_time: u32,
        payload: &[u8],
        pad: usize,
    ) -> Vec<u8> {
        let size = 0x18 + payload.len() + pad;
        let mut c = Vec::new();
        c.extend_from_slice(sig);
        c.extend_from_slice(&(size as u32).to_be_bytes());
        c.extend_from_slice(&[0, 0x18]);
        c.extend_from_slice(&(pad as u16).to_be_bytes());
        c.extend_from_slice(&[0, 0, 0, data_type]);
        c.extend_from_slice(&frame_time.to_be_bytes());
        c.extend_from_slice(&6000u32.to_be_bytes());
        c.extend_from_slice(&[0; 8]);
        c.extend_from_slice(payload);
        c.extend(std::iter::repeat_n(0, pad));
        c
    }

    /// Sequence header for 1080x1080, aspect 1, 60 fps (frame_rate_code 8).
    pub(crate) const SEQ_1080: [u8; 8] = [0, 0, 1, 0xB3, 0x43, 0x84, 0x38, 0x18];

    #[test]
    fn parses_header_fields() {
        let c = chunk(b"@SFV", 0, 49, b"abc", 5);
        let h = parse_header(&c).unwrap();
        assert_eq!(h.stream, Stream::Video);
        assert_eq!(h.data_type, DataType::Data);
        assert_eq!((h.frame_time, h.frame_rate), (49, 6000));
        assert_eq!(
            (h.payload_start, h.payload_len, h.total_len),
            (0x20, 3, c.len())
        );
        assert_eq!(
            parse_header(&chunk(b"@SBT", 1, 0, b"", 0)).unwrap().stream,
            Stream::Other(*b"@SBT")
        );
    }

    #[test]
    fn rejects_bad_headers() {
        assert!(parse_header(&[0; 10]).is_err());
        let mut c = chunk(b"@SFV", 0, 0, b"abc", 0);
        c[11] = 200; // padding larger than the chunk
        assert!(parse_header(&c).is_err());
        let mut c = chunk(b"@SFV", 0, 0, b"abc", 0);
        c[9] = 4; // payload inside the header
        assert!(parse_header(&c).is_err());
    }

    #[test]
    fn reads_only_video_pictures() {
        let mut file = chunk(b"CRID", 1, 0, b"@UTF dir", 4);
        file.extend(chunk(b"@SFV", 1, 0, b"@UTF hdr", 0));
        file.extend(chunk(b"@SFA", 0, 0, b"audio", 0));
        file.extend(chunk(b"@SFV", 0, 0, b"pic0", 3));
        file.extend(chunk(b"@SBT", 0, 0, b"sub", 0));
        file.extend(chunk(b"@SFV", 2, 0, b"#CONTENTS END", 0));
        file.extend(chunk(b"@SFV", 0, 49, b"pic1", 0));
        let mut r = ChunkReader::new(file.as_slice());
        let p0 = r.next_picture().unwrap().unwrap();
        assert_eq!(p0.payload, b"pic0");
        let p1 = r.next_picture().unwrap().unwrap();
        assert_eq!(
            (p1.payload.as_slice(), p1.header.frame_time),
            (&b"pic1"[..], 49)
        );
        assert!(r.next_picture().unwrap().is_none());
    }

    #[test]
    fn truncated_chunk_is_an_error() {
        let c = chunk(b"@SFV", 0, 0, b"picture", 0);
        let mut r = ChunkReader::new(&c[..c.len() - 2]);
        assert!(r.next_chunk().is_err());
        assert!(ChunkReader::new(&[][..]).next_chunk().unwrap().is_none());
    }

    #[test]
    fn parses_sequence_header() {
        let mut es = vec![0xFF, 0x00];
        es.extend_from_slice(&SEQ_1080);
        let s = sequence_header(&es).unwrap();
        assert_eq!((s.width, s.height, s.fps), (1080, 1080, 60.0));
        assert!(sequence_header(&SEQ_1080[..6]).is_none());
        assert!(sequence_header(b"no header").is_none());
    }

    /// Minimal big-endian CRI `@UTF` `VIDEO_SEEKINFO` table for unit tests.
    pub(crate) fn seek_info_payload(rows: &[(u64, u32)]) -> Vec<u8> {
        let mut body = Vec::new();
        let strings = b"VIDEO_SEEKINFO\0ofs_byte\0ofs_frmid\0";
        let off_tbl = 0u32;
        let off_byte = "VIDEO_SEEKINFO\0".len() as u32;
        let off_frmid = off_byte + "ofs_byte\0".len() as u32;
        let cols_bytes = 2 * 5;
        let rows_off = (24 + cols_bytes) as u16;
        let row_w = 12u16;
        let str_off = u32::from(rows_off) + rows.len() as u32 * u32::from(row_w);
        let data_off = str_off + strings.len() as u32;

        body.extend_from_slice(&0u16.to_be_bytes());
        body.extend_from_slice(&rows_off.to_be_bytes());
        body.extend_from_slice(&str_off.to_be_bytes());
        body.extend_from_slice(&data_off.to_be_bytes());
        body.extend_from_slice(&off_tbl.to_be_bytes());
        body.extend_from_slice(&2u16.to_be_bytes());
        body.extend_from_slice(&row_w.to_be_bytes());
        body.extend_from_slice(&(rows.len() as u32).to_be_bytes());

        // Column 0: per-row u64 ofs_byte (0x56), Column 1: per-row u32 ofs_frmid (0x54).
        body.push(0x56);
        body.extend_from_slice(&off_byte.to_be_bytes());
        body.push(0x54);
        body.extend_from_slice(&off_frmid.to_be_bytes());

        for &(byte_off, frm_id) in rows {
            body.extend_from_slice(&byte_off.to_be_bytes());
            body.extend_from_slice(&frm_id.to_be_bytes());
        }
        body.extend_from_slice(strings);

        let mut out = Vec::with_capacity(8 + body.len());
        out.extend_from_slice(b"@UTF");
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn parses_seek_info_and_locates_preceding_gop() {
        let mut file = chunk(b"CRID", 1, 0, b"@UTF", 0);
        let dummy_seek = chunk(b"@SFV", 3, 0, &seek_info_payload(&[(0, 0), (0, 13)]), 0);
        let gop0 = chunk(b"@SFV", 0, 0, &SEQ_1080, 0);
        let p_mid = chunk(b"@SFV", 0, 50, b"inter", 0);
        let gop1 = chunk(b"@SFV", 0, 650, &SEQ_1080, 0);
        let gop0_offset = (file.len() + dummy_seek.len()) as u64;
        let gop1_offset = (file.len() + dummy_seek.len() + gop0.len() + p_mid.len()) as u64;
        let exact_seek = chunk(
            b"@SFV",
            3,
            0,
            &seek_info_payload(&[(gop0_offset, 0), (gop1_offset, 13)]),
            0,
        );
        assert_eq!(exact_seek.len(), dummy_seek.len());
        file.extend(exact_seek);
        file.extend(&gop0);
        file.extend(&p_mid);
        file.extend(&gop1);

        let probe = probe_stream(&mut std::io::Cursor::new(&file)).unwrap();
        assert!(probe.has_video);
        assert_eq!(probe.sequence.unwrap().width, 1080);
        assert_eq!(probe.seek_table.len(), 2);
        assert_eq!(
            seek_entry_for_frame(&probe.seek_table, 0)
                .unwrap()
                .frame_index,
            0
        );
        assert_eq!(
            seek_entry_for_frame(&probe.seek_table, 12)
                .unwrap()
                .frame_index,
            0
        );
        let e13 = seek_entry_for_frame(&probe.seek_table, 20).unwrap();
        assert_eq!(e13.frame_index, 13);
        assert!(valid_gop_chunk(
            &mut std::io::Cursor::new(&file),
            e13.byte_offset
        ));
        assert!(!valid_gop_chunk(&mut std::io::Cursor::new(&file), 0));
        assert!(parse_seek_info(b"not-utf").is_empty());
    }
}
