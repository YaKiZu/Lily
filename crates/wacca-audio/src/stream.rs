//! Streaming PCM decoders for standard audio files (`.ogg`, `.wav`, `.mp3`) via `symphonia`.
//!
//! Used by custom charts so community `.ogg`/`.wav`/`.mp3` files decode directly without
//! converting to CRI `.hca`/`.awb`.

use std::fmt;
use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder as SymphoniaDecoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::{Decoder, Error};

/// Streaming decoder for standard audio containers/codecs backed by `symphonia`.
pub struct AudioStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymphoniaDecoder>,
    track_id: u32,
    channels: u16,
    sample_rate: u32,
    total_frames: u64,
    pos: u64,
    skip: u64,
    sample_buf: Option<SampleBuffer<f32>>,
}

impl fmt::Debug for AudioStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioStream")
            .field("channels", &self.channels)
            .field("sample_rate", &self.sample_rate)
            .field("total_frames", &self.total_frames)
            .field("pos", &self.pos)
            .finish()
    }
}

fn audio_err(e: impl fmt::Display) -> Error {
    Error::Audio(e.to_string())
}

/// Opens an audio file (`.ogg`, `.wav`, `.mp3`) for streaming playback.
pub fn open_audio_file(path: &Path) -> Result<AudioStream, Error> {
    let file = File::open(path).map_err(Error::file(path))?;
    let ext = path.extension().and_then(|e| e.to_str());
    open_audio_source(Box::new(file), ext)
}

/// Opens an in-memory or file-backed [`MediaSource`] with an optional extension hint.
pub fn open_audio_source(
    source: Box<dyn MediaSource>,
    ext_hint: Option<&str>,
) -> Result<AudioStream, Error> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = ext_hint {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(audio_err)?;
    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| Error::Audio("no playable audio track found".into()))?;
    let track_id = track.id;
    let params = track.codec_params.clone();

    let sample_rate = params
        .sample_rate
        .ok_or_else(|| Error::Audio("missing sample rate".into()))?;
    let channel_count = params
        .channels
        .map(|c| c.count())
        .ok_or_else(|| Error::Audio("missing channel layout".into()))?;
    let channels =
        u16::try_from(channel_count).map_err(|_| Error::Audio("too many audio channels".into()))?;

    let mut total_frames = params.n_frames.unwrap_or(0);
    if params.n_frames.is_none() {
        total_frames = scan_total_frames(format.as_mut(), track_id)?;
        format
            .seek(SeekMode::Accurate, SeekTo::TimeStamp { ts: 0, track_id })
            .map_err(audio_err)?;
    }

    let decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(audio_err)?;

    Ok(AudioStream {
        format,
        decoder,
        track_id,
        channels,
        sample_rate,
        total_frames,
        pos: 0,
        skip: 0,
        sample_buf: None,
    })
}

fn scan_total_frames(format: &mut dyn FormatReader, track_id: u32) -> Result<u64, Error> {
    let mut end = 0u64;
    loop {
        match format.next_packet() {
            Ok(pkt) => {
                if pkt.track_id() == track_id {
                    end = end.max(pkt.ts().saturating_add(pkt.dur()));
                }
            }
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => continue,
            Err(e) => return Err(audio_err(e)),
        }
    }
    Ok(end)
}

impl Decoder for AudioStream {
    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_frames(&self) -> u64 {
        self.total_frames
    }

    fn decode(&mut self, out: &mut Vec<f32>) -> Result<bool, Error> {
        let ch = usize::from(self.channels);
        if ch == 0 {
            return Ok(false);
        }
        while self.total_frames == 0 || self.pos < self.total_frames {
            let packet = match self.format.next_packet() {
                Ok(pkt) => pkt,
                Err(SymphoniaError::IoError(ref e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    break;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(audio_err(e)),
            };

            if packet.track_id() != self.track_id {
                continue;
            }

            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(SymphoniaError::DecodeError(msg)) => {
                    log::warn!("audio packet decode skipped: {msg}");
                    continue;
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(audio_err(e)),
            };

            let spec = *decoded.spec();
            let capacity = decoded.capacity() as u64;
            let buf = self
                .sample_buf
                .get_or_insert_with(|| SampleBuffer::new(capacity, spec));
            if buf.capacity() < decoded.capacity() {
                *buf = SampleBuffer::new(capacity, spec);
            }
            buf.copy_interleaved_ref(decoded);

            let samples = buf.samples();
            let decoded_channels = spec.channels.count().max(1);
            let n_frames = (samples.len() / decoded_channels) as u64;
            if n_frames == 0 {
                continue;
            }

            let skip = self.skip.min(n_frames);
            self.skip -= skip;
            let remaining_after_skip = n_frames - skip;
            let take = if self.total_frames > 0 {
                remaining_after_skip.min(self.total_frames.saturating_sub(self.pos))
            } else {
                remaining_after_skip
            };

            let start = skip as usize * decoded_channels;
            let end = (skip + take) as usize * decoded_channels;
            if decoded_channels == ch {
                let slice = samples
                    .get(start..end)
                    .ok_or_else(|| Error::Audio("decoder sample buffer out of bounds".into()))?;
                out.extend_from_slice(slice);
            } else {
                // Rare mid-stream channel change: fold or replicate per frame to match header count.
                for frame in 0..take as usize {
                    let base = start + frame * decoded_channels;
                    for c in 0..ch {
                        let sample = samples
                            .get(base + c.min(decoded_channels - 1))
                            .copied()
                            .unwrap_or(0.0);
                        out.push(sample);
                    }
                }
            }
            self.pos += take;
            if take > 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn seek(&mut self, frame: u64) -> Result<(), Error> {
        let target = if self.total_frames > 0 {
            frame.min(self.total_frames)
        } else {
            frame
        };
        if self.total_frames > 0 && target == self.total_frames {
            self.pos = self.total_frames;
            self.skip = 0;
            return Ok(());
        }
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::TimeStamp {
                    ts: target,
                    track_id: self.track_id,
                },
            )
            .map_err(audio_err)?;
        self.decoder.reset();
        self.skip = seeked.required_ts.saturating_sub(seeked.actual_ts);
        self.pos = target;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn pcm_wav(sample_rate: u32, channels: u16, frames: u32) -> Vec<u8> {
        let bits_per_sample: u16 = 16;
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let data_bytes = frames * u32::from(block_align);
        let riff_size = 36 + data_bytes;

        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&riff_size.to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
        buf.extend_from_slice(&1u16.to_le_bytes()); // PCM format = 1
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&byte_rate.to_le_bytes());
        buf.extend_from_slice(&block_align.to_le_bytes());
        buf.extend_from_slice(&bits_per_sample.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let sample = ((i as i32 * 37) % i16::MAX as i32) as i16;
            for ch in 0..channels {
                let s = if ch == 0 { sample } else { -sample };
                buf.extend_from_slice(&s.to_le_bytes());
            }
        }
        buf
    }

    #[test]
    fn decodes_and_seeks_wav() {
        let wav = pcm_wav(44100, 2, 4410);
        let mut s = open_audio_source(Box::new(Cursor::new(wav)), Some("wav")).unwrap();
        assert_eq!(s.channels(), 2);
        assert_eq!(s.sample_rate(), 44100);
        assert_eq!(s.total_frames(), 4410);

        let mut all = Vec::new();
        while s.decode(&mut all).unwrap() {}
        assert_eq!(all.len(), 4410 * 2);

        s.seek(1000).unwrap();
        let mut tail = Vec::new();
        while s.decode(&mut tail).unwrap() {}
        assert_eq!(tail.len(), 3410 * 2);
        assert_eq!(&tail[..], &all[2000..]);

        s.seek(4410).unwrap();
        let mut empty = Vec::new();
        assert!(!s.decode(&mut empty).unwrap());
    }

    #[test]
    fn opens_wav_from_disk_and_rejects_bad_data() {
        let dir = std::env::temp_dir().join(format!("wacca-audio-stream-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("test.wav");
        std::fs::write(&wav_path, pcm_wav(48000, 1, 480)).unwrap();

        let mut s = open_audio_file(&wav_path).unwrap();
        assert_eq!(s.channels(), 1);
        assert_eq!(s.sample_rate(), 48000);
        assert_eq!(s.total_frames(), 480);
        let mut pcm = Vec::new();
        while s.decode(&mut pcm).unwrap() {}
        assert_eq!(pcm.len(), 480);

        let bad_path = dir.join("bad.ogg");
        std::fs::write(&bad_path, b"not audio data").unwrap();
        assert!(open_audio_file(&bad_path).is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
