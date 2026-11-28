//! [`VideoPlayer`]: demuxes a `.usm` into an `ffmpeg` child process on background threads and presents the
//! decoded frame due at a given movie time.
//!
//! Threads per decoder: a writer (USM pictures → ffmpeg stdin), a reader (stdout → bounded frame queue) and a
//! stderr logger. The bounded queue gives back-pressure: when the game stops pulling (pause), ffmpeg blocks.
//! Dropping the player kills the child and joins the threads.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread::JoinHandle;

use crate::Error;
use crate::ffmpeg::decode_args;
use crate::schedule::{Step, frame_index, seek_secs, step};
use crate::usm::{
    ChunkReader, SeekEntry, SequenceHeader, probe_stream, seek_entry_for_frame, valid_gop_chunk,
};

/// Decoded frames buffered between ffmpeg and the game.
const QUEUE_FRAMES: usize = 4;
/// Ceiling for CPU-side BGA decode dimensions (`width × height`): 720² stays sharper than the
/// arcade cabinet's 675² play view while saving >55% decode/upload bandwidth on 3K displays.
pub const MAX_DECODE_SIZE: u32 = 720;

/// One decoded picture, `yuv420p` (Y plane, then U and V at half resolution).
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub index: u64,
    pub width: u32,
    pub height: u32,
    pub yuv: Vec<u8>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame #{} {}x{}", self.index, self.width, self.height)
    }
}

/// Byte size of a `yuv420p` frame (`width`, `height` even).
pub fn yuv420_len(width: u32, height: u32) -> usize {
    let y = width as usize * height as usize;
    y + y / 2
}

impl Frame {
    /// Y, U, V planes; `None` if the buffer does not match the size.
    pub fn planes(&self) -> Option<[&[u8]; 3]> {
        let y = self.width as usize * self.height as usize;
        if self.yuv.len() != yuv420_len(self.width, self.height) {
            return None;
        }
        let (luma, chroma) = self.yuv.split_at(y);
        let (u, v) = chroma.split_at(y / 4);
        Some([luma, u, v])
    }
}

#[derive(Debug)]
pub struct VideoPlayer {
    path: PathBuf,
    ffmpeg: PathBuf,
    info: SequenceHeader,
    /// Optional GOP entry points (`VIDEO_SEEKINFO`) for fast preview/rewind seeks.
    seek_table: Vec<SeekEntry>,
    /// Output frame size (scaled or native).
    out: [u32; 2],
    scale: Option<u32>,
    decoder: Option<Decoder>,
    shown: Option<Frame>,
    /// Decoded but not yet due.
    pending: Option<Frame>,
    /// Starting ffmpeg failed; stay blank instead of retrying every frame.
    failed: bool,
}

impl VideoPlayer {
    /// Reads the stream header of `path`; decoding starts at the first [`frame_at`](Self::frame_at).
    /// `size`: scale frames down to `size` × `size` (rounded to even, never up).
    pub fn open(path: &Path, ffmpeg: &Path, size: Option<u32>) -> Result<Self, Error> {
        Self::open_at(path, ffmpeg, size, 0.0)
    }

    /// Reads the stream header of `path` and, when `start_secs > 0.0`, immediately spawns `ffmpeg`
    /// starting at `start_secs` (jumping directly to the preceding GOP via `VIDEO_SEEKINFO` when
    /// available). When `start_secs <= 0.0`, decoding starts lazily at the first
    /// [`frame_at`](Self::frame_at) or [`prepare_start`](Self::prepare_start).
    pub fn open_at(
        path: &Path,
        ffmpeg: &Path,
        size: Option<u32>,
        start_secs: f64,
    ) -> Result<Self, Error> {
        let file = File::open(path).map_err(|e| Error::File {
            path: path.to_path_buf(),
            source: e,
        })?;
        let probe = probe_stream(&mut BufReader::new(file))?;
        if !probe.has_video {
            return Err(Error::NoVideo(path.to_path_buf()));
        }
        let info = probe
            .sequence
            .ok_or_else(|| Error::NoSequenceHeader(path.to_path_buf()))?;
        let scale = size
            .map(|s| (s.min(MAX_DECODE_SIZE) & !1).max(2))
            .filter(|&s| s < info.width || s < info.height);
        let out = scale.map_or([info.width & !1, info.height & !1], |s| [s, s]);
        log::info!(
            "movie {}: {}x{} @ {:.2} fps, output {}x{}",
            path.display(),
            info.width,
            info.height,
            info.fps,
            out[0],
            out[1]
        );
        let mut player = Self {
            path: path.to_path_buf(),
            ffmpeg: ffmpeg.to_path_buf(),
            info,
            seek_table: probe.seek_table,
            out,
            scale,
            decoder: None,
            shown: None,
            pending: None,
            failed: false,
        };
        if start_secs.is_finite() && start_secs > 0.0 {
            let k = frame_index(start_secs, info.fps).unwrap_or(0);
            if k > 0 {
                player.restart(k);
            }
        }
        Ok(player)
    }

    pub fn info(&self) -> SequenceHeader {
        self.info
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn scale(&self) -> Option<u32> {
        self.scale
    }

    /// Whether the decoder has reached stream EOF and no decoded frames remain queued.
    pub fn is_ended(&self) -> bool {
        self.pending.is_none() && self.decoder.as_ref().is_some_and(|d| d.ended)
    }

    /// Whether a seeked decoder (`first > 0`) is still waiting to output its first frame.
    pub fn is_seeking(&self) -> bool {
        self.decoder
            .as_ref()
            .is_some_and(|d| d.first > 0 && !d.ended && d.next == d.first)
    }

    /// Whether the player failed to start or run `ffmpeg`.
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    /// Prepares the player to stream from frame 0 for gameplay: reuses an active decoder spawned at
    /// frame 0 and still near the beginning of the stream, otherwise restarts `ffmpeg` from frame 0
    /// so frames buffer ahead during lead-in silence.
    pub fn prepare_start(&mut self) {
        if self.failed {
            return;
        }
        let pending_index = self.pending.as_ref().map(|f| f.index);
        let dec_state = self.decoder.as_ref().map(|d| (d.first, d.next, d.ended));
        if !can_reuse_at_start(self.shown.is_some(), pending_index, dec_state) {
            if let Some(old) = self.shown.take() {
                self.recycle(old);
            }
            self.restart(0);
        }
    }

    fn recycle(&self, f: Frame) {
        if let Some(dec) = &self.decoder {
            let _ = dec.recycle_tx.try_send(f.yuv);
        }
    }

    /// The frame to show at movie time `t` seconds (`None` before the movie starts or if decoding failed).
    pub fn frame_at(&mut self, t: f64) -> Option<&Frame> {
        let target = frame_index(t, self.info.fps)?;
        if self.failed {
            return None;
        }
        let next = self
            .pending
            .as_ref()
            .map(|f| f.index)
            .or(self.decoder.as_ref().map(|d| d.next));
        let ended = self.decoder.as_ref().is_some_and(|d| d.ended);
        if step(next, ended, target) == Step::Restart {
            self.restart(target);
        }
        loop {
            let f = match self.pending.take() {
                Some(f) => f,
                None => {
                    let dec = self.decoder.as_mut()?;
                    match dec.rx.try_recv() {
                        Ok(f) => {
                            dec.next = f.index + 1;
                            f
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            if !dec.ended {
                                log::info!("movie ended after frame {}", dec.next);
                            }
                            dec.ended = true;
                            break;
                        }
                    }
                }
            };
            if f.index <= target {
                if let Some(old) = self.shown.replace(f) {
                    self.recycle(old);
                }
            } else {
                self.pending = Some(f);
                break;
            }
        }
        self.shown.as_ref()
    }

    fn restart(&mut self, k: u64) {
        if let Some(old) = self.pending.take() {
            self.recycle(old);
        }
        self.decoder = None;
        let mut file = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) => {
                log::warn!("movie {}: {e}; playing without it", self.path.display());
                self.failed = true;
                return;
            }
        };
        let (start_offset, first, ffmpeg_seek) =
            plan_seek(&self.seek_table, k, self.info.fps, |off| {
                valid_gop_chunk(&mut file, off)
            });
        log::debug!(
            "movie: decoding for target frame {k} from gop frame {first} (offset {start_offset}, -ss {ffmpeg_seek:.3} s)"
        );
        match Decoder::spawn(
            &self.ffmpeg,
            self.out,
            file,
            start_offset,
            first,
            &decode_args(ffmpeg_seek, self.scale),
        ) {
            Ok(d) => self.decoder = Some(d),
            Err(e) => {
                log::warn!("movie {}: {e}; playing without it", self.path.display());
                self.failed = true;
            }
        }
    }
}

/// Picks `(byte_offset, decoder_first_frame, ffmpeg_seek_secs)` for target frame `k`:
/// uses the last valid closed GOP entry before `k` when `VIDEO_SEEKINFO` is available so FFmpeg
/// only decodes the short intra-GOP tail without `-ss`, falling back to full-stream `-ss` otherwise.
fn plan_seek(
    table: &[SeekEntry],
    k: u64,
    fps: f64,
    gop_valid: impl FnOnce(u64) -> bool,
) -> (u64, u64, f64) {
    if k == 0 {
        return (0, 0, 0.0);
    }
    if let Some(entry) = seek_entry_for_frame(table, k)
        && gop_valid(entry.byte_offset)
    {
        return (entry.byte_offset, entry.frame_index, 0.0);
    }
    (0, k, seek_secs(k, fps))
}

fn can_reuse_at_start(
    has_shown: bool,
    pending_index: Option<u64>,
    decoder_state: Option<(u64, u64, bool)>,
) -> bool {
    !has_shown
        && pending_index.is_none_or(|idx| idx <= 1)
        && decoder_state.is_some_and(|(first, next, ended)| first == 0 && !ended && next <= 30)
}

/// One running ffmpeg process.
#[derive(Debug)]
struct Decoder {
    child: Child,
    rx: Receiver<Frame>,
    recycle_tx: SyncSender<Vec<u8>>,
    /// Frame index this decoder was spawned to start from.
    first: u64,
    /// Index of the next frame expected from the queue.
    next: u64,
    ended: bool,
    threads: Vec<JoinHandle<()>>,
}

impl Decoder {
    fn spawn(
        ffmpeg: &Path,
        out: [u32; 2],
        file: File,
        start_offset: u64,
        first: u64,
        args: &[String],
    ) -> Result<Self, Error> {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|source| Error::Spawn {
            path: ffmpeg.to_path_buf(),
            source,
        })?;
        let (tx, rx) = sync_channel(QUEUE_FRAMES);
        let (recycle_tx, recycle_rx) = sync_channel(QUEUE_FRAMES + 2);
        let mut threads = Vec::new();
        if let Some(stdin) = child.stdin.take() {
            threads.push(std::thread::spawn(move || feed(file, start_offset, stdin)));
        }
        if let Some(stdout) = child.stdout.take() {
            let [w, h] = out;
            threads.push(std::thread::spawn(move || {
                read_frames(stdout, tx, Some(recycle_rx), first, w, h)
            }));
        }
        if let Some(stderr) = child.stderr.take() {
            threads.push(std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    log::warn!("ffmpeg: {line}");
                }
            }));
        }
        Ok(Self {
            child,
            rx,
            recycle_tx,
            first,
            next: first,
            ended: false,
            threads,
        })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        if let Err(e) = self.child.kill() {
            log::debug!("killing ffmpeg: {e}");
        }
        if let Err(e) = self.child.wait() {
            log::warn!("waiting for ffmpeg: {e}");
        }
        // Unblock a reader waiting on a full queue.
        drop(std::mem::replace(&mut self.rx, sync_channel(0).1));
        for t in self.threads.drain(..) {
            if t.join().is_err() {
                log::warn!("movie thread panicked");
            }
        }
    }
}

/// Writer thread: USM video pictures from `start_offset` into ffmpeg; closing stdin flushes the end.
fn feed(mut reader: impl Read + Seek, start_offset: u64, mut stdin: impl Write) {
    if let Err(e) = reader.seek(SeekFrom::Start(start_offset)) {
        log::warn!("movie seek to {start_offset}: {e}");
        return;
    }
    let mut usm = ChunkReader::new(BufReader::with_capacity(1 << 20, reader));
    loop {
        match usm.next_picture() {
            Ok(Some(c)) => {
                if stdin.write_all(&c.payload).is_err() {
                    return; // ffmpeg exited or was killed
                }
            }
            Ok(None) => return,
            Err(e) => {
                log::warn!("movie demux: {e}");
                return;
            }
        }
    }
}

/// Reader thread: fixed-size raw frames from ffmpeg into the queue, numbered from `first`,
/// reusing recycled `Vec<u8>` buffers when available to avoid per-frame allocations.
fn read_frames(
    mut stdout: impl Read,
    tx: SyncSender<Frame>,
    recycle: Option<Receiver<Vec<u8>>>,
    first: u64,
    width: u32,
    height: u32,
) {
    let want_len = yuv420_len(width, height);
    for index in first.. {
        let mut yuv = recycle
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
            .filter(|buf| buf.len() == want_len)
            .unwrap_or_else(|| vec![0; want_len]);
        if stdout.read_exact(&mut yuv).is_err() {
            return;
        }
        let frame = Frame {
            index,
            width,
            height,
            yuv,
        };
        if tx.send(frame).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_planes() {
        let f = Frame {
            index: 0,
            width: 4,
            height: 2,
            yuv: (0..12).collect(),
        };
        let [y, u, v] = f.planes().unwrap();
        assert_eq!((y.len(), u, v), (8, &[8, 9][..], &[10, 11][..]));
        let bad = Frame {
            yuv: vec![0; 11],
            ..f
        };
        assert!(bad.planes().is_none());
    }

    #[test]
    fn reader_numbers_frames_and_reuses_recycled_buffers() {
        let (tx, rx) = sync_channel(8);
        let (rtx, rrx) = sync_channel(4);
        let mut recycled = vec![99u8; yuv420_len(2, 2)];
        let ptr_before = recycled.as_ptr();
        rtx.send(std::mem::take(&mut recycled)).unwrap();
        let data = vec![7u8; yuv420_len(2, 2) * 2 + 3];
        read_frames(data.as_slice(), tx, Some(rrx), 5, 2, 2);
        let got: Vec<Frame> = rx.iter().collect();
        assert_eq!(got.iter().map(|f| f.index).collect::<Vec<_>>(), [5, 6]);
        assert_eq!(got[0].yuv.as_ptr(), ptr_before);
        assert_eq!(MAX_DECODE_SIZE, 720);
    }

    #[test]
    fn prepare_start_reuses_only_unshown_decoders_started_at_frame_zero() {
        assert!(can_reuse_at_start(false, None, Some((0, 0, false))));
        assert!(can_reuse_at_start(false, Some(1), Some((0, 30, false))));
        assert!(!can_reuse_at_start(false, Some(2), Some((0, 30, false))));
        assert!(!can_reuse_at_start(true, None, Some((0, 0, false))));
        assert!(!can_reuse_at_start(false, None, Some((0, 31, false))));
        assert!(!can_reuse_at_start(false, None, Some((0, 5, true))));
        // A preview stream opened via open_at(..., start_secs > 0) must ALWAYS restart at frame 0,
        // even for tiny offsets whose frame index is <= 30.
        assert!(!can_reuse_at_start(false, None, Some((1, 1, false))));
        assert!(!can_reuse_at_start(false, None, Some((12, 12, false))));
        assert!(!can_reuse_at_start(false, None, Some((960, 960, false))));
        assert!(!can_reuse_at_start(false, None, None));
    }

    #[test]
    fn seek_plan_prefers_valid_gop_and_falls_back_cleanly() {
        let table = [
            SeekEntry {
                byte_offset: 100,
                frame_index: 0,
            },
            SeekEntry {
                byte_offset: 5000,
                frame_index: 130,
            },
            SeekEntry {
                byte_offset: 9000,
                frame_index: 143,
            },
        ];
        // Frame 0 starts directly at offset 0 without seeking.
        assert_eq!(plan_seek(&table, 0, 60.0, |_| unreachable!()), (0, 0, 0.0));
        // Target 135 jumps straight to GOP at frame 130 (offset 5000) with no ffmpeg -ss.
        assert_eq!(
            plan_seek(&table, 135, 60.0, |off| off == 5000),
            (5000, 130, 0.0)
        );
        // Invalid GOP offset or empty table falls back cleanly to full-stream -ss.
        let fallback_seek = seek_secs(135, 60.0);
        assert_eq!(
            plan_seek(&table, 135, 60.0, |_| false),
            (0, 135, fallback_seek)
        );
        assert_eq!(plan_seek(&[], 135, 60.0, |_| true), (0, 135, fallback_seek));
    }

    #[test]
    fn feed_starts_streaming_from_gop_byte_offset() {
        use crate::usm::tests::{SEQ_1080, chunk};
        let p0 = chunk(b"@SFV", 0, 0, &SEQ_1080, 0);
        let p1 = chunk(b"@SFV", 0, 600, b"after-gop", 0);
        let off = p0.len() as u64;
        let mut stream = Vec::new();
        stream.extend_from_slice(&p0);
        stream.extend_from_slice(&p1);
        let mut piped = Vec::new();
        feed(std::io::Cursor::new(&stream), off, &mut piped);
        assert_eq!(piped, b"after-gop");
    }
}
