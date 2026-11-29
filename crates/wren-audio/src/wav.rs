//! WAV files: writing Wren's own recordings and reading any common PCM or float WAV.

use std::io::{self, Read, Seek, SeekFrom};

/// 16-bit mono PCM WAV bytes for `samples` (full scale 1.0) at `rate`. This is the format of
/// kept recordings (`wren_store::Store::add`).
pub fn encode_pcm16(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// How samples are stored in a WAV file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    /// Unsigned 8-bit.
    U8,
    I16,
    /// 24-bit packed in three bytes.
    I24,
    I32,
    F32,
    F64,
}

impl SampleFormat {
    pub fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn decode(self, b: &[u8]) -> f32 {
        match self {
            Self::U8 => (f32::from(b[0]) - 128.0) / 128.0,
            Self::I16 => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
            Self::I24 => {
                let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
                v as f32 / 8_388_608.0
            }
            Self::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
            Self::F32 => {
                let v = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if v.is_finite() {
                    v.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }
            Self::F64 => {
                let v = f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                if v.is_finite() {
                    v.clamp(-1.0, 1.0) as f32
                } else {
                    0.0
                }
            }
        }
    }
}

/// The parsed header of a WAV file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub format: SampleFormat,
    /// Byte offset of the first sample.
    pub data_offset: u64,
    /// Bytes of sample data (clamped to what the file holds).
    pub data_len: u64,
}

impl WavInfo {
    pub fn frames(&self) -> u64 {
        self.data_len / self.block_align() as u64
    }

    pub fn block_align(&self) -> usize {
        self.format.bytes() * usize::from(self.channels)
    }
}

/// Why a WAV header was not accepted.
#[derive(Debug, PartialEq, Eq)]
pub enum WavError {
    /// Not a RIFF/WAVE file at all.
    NotWav,
    /// A WAV file whose codec is not PCM or float (for example MP3 inside WAV). Another
    /// decoder may still read it.
    Compressed(u16),
    /// A WAV file that is damaged or describes impossible audio.
    Invalid(&'static str),
}

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// Sub-format GUIDs end in this; the first two bytes are the format tag.
const KSDATAFORMAT_TAIL: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
];

/// Reads and checks the header. Leaves the reader positioned anywhere.
pub fn read_header<R: Read + Seek>(r: &mut R) -> Result<WavInfo, io::Result<WavError>> {
    let file_len = r.seek(SeekFrom::End(0)).map_err(Err)?;
    r.seek(SeekFrom::Start(0)).map_err(Err)?;
    let mut head = [0u8; 12];
    if read_exact_or_short(r, &mut head).map_err(Err)? < 12
        || &head[0..4] != b"RIFF"
        || &head[8..12] != b"WAVE"
    {
        return Err(Ok(WavError::NotWav));
    }
    // The RIFF size is not trusted: streaming writers leave it at 0 or 0xFFFFFFFF and some
    // editors get it wrong. Chunks are walked to the end of the file instead.
    let riff_end = file_len;

    let mut format: Option<(u16, u16, u32, u16, u16)> = None; // tag, channels, rate, align, bits
    let mut pos = 12u64;
    while pos + 8 <= riff_end {
        r.seek(SeekFrom::Start(pos)).map_err(Err)?;
        let mut chunk = [0u8; 8];
        if read_exact_or_short(r, &mut chunk).map_err(Err)? < 8 {
            break;
        }
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        let body = pos + 8;
        match &chunk[0..4] {
            b"fmt " => {
                if size < 16 || body + size > file_len {
                    return Err(Ok(WavError::Invalid("format chunk is truncated")));
                }
                let mut f = vec![0u8; size.min(40) as usize];
                r.read_exact(&mut f).map_err(Err)?;
                let u16_at = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
                let mut tag = u16_at(0);
                if tag == WAVE_FORMAT_EXTENSIBLE {
                    if f.len() < 40 || f[26..40] != KSDATAFORMAT_TAIL {
                        return Err(Ok(WavError::Compressed(tag)));
                    }
                    tag = u16_at(24);
                }
                let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                format = Some((tag, u16_at(2), rate, u16_at(12), u16_at(14)));
            }
            b"data" => {
                let Some((tag, channels, rate, align, bits)) = format else {
                    return Err(Ok(WavError::Invalid("audio comes before its format")));
                };
                let sample = match (tag, bits) {
                    (WAVE_FORMAT_PCM, 8) => SampleFormat::U8,
                    (WAVE_FORMAT_PCM, 16) => SampleFormat::I16,
                    (WAVE_FORMAT_PCM, 24) => SampleFormat::I24,
                    (WAVE_FORMAT_PCM, 32) => SampleFormat::I32,
                    (WAVE_FORMAT_IEEE_FLOAT, 32) => SampleFormat::F32,
                    (WAVE_FORMAT_IEEE_FLOAT, 64) => SampleFormat::F64,
                    (WAVE_FORMAT_PCM | WAVE_FORMAT_IEEE_FLOAT, _) => {
                        return Err(Ok(WavError::Invalid("unsupported bits per sample")))
                    }
                    (other, _) => return Err(Ok(WavError::Compressed(other))),
                };
                if channels == 0 || channels > 32 {
                    return Err(Ok(WavError::Invalid("impossible channel count")));
                }
                if !(1_000..=768_000).contains(&rate) {
                    return Err(Ok(WavError::Invalid("impossible sample rate")));
                }
                if usize::from(align) != sample.bytes() * usize::from(channels) {
                    return Err(Ok(WavError::Invalid(
                        "block size does not match the format",
                    )));
                }
                let data_len = size.min(file_len.saturating_sub(body));
                let info = WavInfo {
                    sample_rate: rate,
                    channels,
                    format: sample,
                    data_offset: body,
                    data_len: data_len - data_len % u64::from(align),
                };
                if info.data_len == 0 {
                    return Err(Ok(WavError::Invalid("the file has no audio")));
                }
                return Ok(info);
            }
            _ => {}
        }
        pos = body + size + (size & 1);
    }
    Err(Ok(WavError::Invalid(if format.is_some() {
        "the file has no audio"
    } else {
        "the file has no format chunk"
    })))
}

fn read_exact_or_short<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match r.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Streams interleaved f32 frames out of a WAV body.
#[derive(Debug)]
pub struct WavReader<R> {
    inner: R,
    info: WavInfo,
    remaining: u64,
    raw: Vec<u8>,
}

impl<R: Read + Seek> WavReader<R> {
    pub fn new(mut inner: R, info: WavInfo) -> io::Result<Self> {
        inner.seek(SeekFrom::Start(info.data_offset))?;
        Ok(Self {
            remaining: info.data_len,
            inner,
            info,
            raw: Vec::new(),
        })
    }

    pub fn info(&self) -> &WavInfo {
        &self.info
    }

    /// Appends up to `max_frames` interleaved frames to `out`. Returns frames read; 0 at end.
    pub fn read_frames(&mut self, max_frames: usize, out: &mut Vec<f32>) -> io::Result<usize> {
        let align = self.info.block_align();
        let want = (max_frames as u64 * align as u64).min(self.remaining) as usize;
        if want == 0 {
            return Ok(0);
        }
        self.raw.resize(want, 0);
        let got = read_exact_or_short(&mut self.inner, &mut self.raw)?;
        let got = got - got % align;
        self.remaining = if got < want {
            0
        } else {
            self.remaining - got as u64
        };
        let width = self.info.format.bytes();
        out.extend(
            self.raw[..got]
                .chunks_exact(width)
                .map(|b| self.info.format.decode(b)),
        );
        Ok(got / align)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn wav(tag: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let align = channels * bits / 8;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(4 + 12 + 8 + 16 + 8 + data.len() as u32).to_le_bytes());
        v.extend_from_slice(b"WAVE");
        // An unknown chunk first, with odd size and padding, as some editors write.
        v.extend_from_slice(b"LIST");
        v.extend_from_slice(&3u32.to_le_bytes());
        v.extend_from_slice(&[1, 2, 3, 0]);
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&tag.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
        v.extend_from_slice(&align.to_le_bytes());
        v.extend_from_slice(&bits.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    fn read_all(bytes: Vec<u8>) -> (WavInfo, Vec<f32>) {
        let mut c = Cursor::new(bytes);
        let info = read_header(&mut c).unwrap_or_else(|e| panic!("{e:?}"));
        let mut r = WavReader::new(c, info.clone()).expect("seek");
        let mut out = Vec::new();
        while r.read_frames(3, &mut out).expect("read") > 0 {}
        (info, out)
    }

    #[test]
    fn round_trips_wrens_own_recordings() {
        let samples = [0.0, 0.5, -0.5, 1.0, -1.0, 2.0];
        let (info, out) = read_all(encode_pcm16(&samples, 16_000));
        assert_eq!(info.sample_rate, 16_000);
        assert_eq!(info.channels, 1);
        assert_eq!(info.frames(), 6);
        let expected = [0.0, 0.5, -0.5, 1.0, -1.0, 1.0];
        for (a, b) in out.iter().zip(expected) {
            assert!((a - b).abs() < 1e-3, "{a} vs {b}");
        }
    }

    #[test]
    fn reads_every_sample_format() {
        let (_, u8s) = read_all(wav(1, 1, 8_000, 8, &[128, 255, 0]));
        assert_eq!(u8s, vec![0.0, 127.0 / 128.0, -1.0]);
        let (_, i24) = read_all(wav(1, 1, 8_000, 24, &[0, 0, 0x40, 0, 0, 0xC0]));
        assert_eq!(i24, vec![0.5, -0.5]);
        let (_, i32s) = read_all(wav(1, 1, 8_000, 32, &(i32::MIN).to_le_bytes()));
        assert_eq!(i32s, vec![-1.0]);
        let mut f = Vec::new();
        for v in [0.25f32, f32::NAN, 3.0] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        let (_, f32s) = read_all(wav(3, 1, 8_000, 32, &f));
        assert_eq!(f32s, vec![0.25, 0.0, 1.0]);
        let (_, f64s) = read_all(wav(3, 1, 8_000, 64, &(-0.75f64).to_le_bytes()));
        assert_eq!(f64s, vec![-0.75]);
        let (info, stereo) = read_all(wav(1, 2, 44_100, 16, &[0, 0x40, 0, 0xC0]));
        assert_eq!(info.channels, 2);
        assert_eq!(stereo, vec![0.5, -0.5]);
    }

    #[test]
    fn truncated_data_is_clamped_to_whole_frames() {
        let mut bytes = wav(1, 2, 16_000, 16, &[0; 16]);
        bytes.truncate(bytes.len() - 5); // 11 bytes left: two whole stereo frames
        let (info, out) = read_all(bytes);
        assert_eq!(info.data_len, 8);
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn rejects_what_it_cannot_read() {
        let header = |b: Vec<u8>| {
            read_header(&mut Cursor::new(b))
                .map(|_| ())
                .map_err(|e| e.ok())
        };
        assert_eq!(
            header(b"ID3\x03 not a wav".to_vec()),
            Err(Some(WavError::NotWav))
        );
        assert_eq!(header(Vec::new()), Err(Some(WavError::NotWav)));
        assert_eq!(
            header(wav(0x55, 2, 44_100, 0, &[1, 2, 3, 4])),
            Err(Some(WavError::Compressed(0x55)))
        );
        assert!(matches!(
            header(wav(1, 0, 16_000, 16, &[0, 0])),
            Err(Some(WavError::Invalid(_)))
        ));
        assert!(matches!(
            header(wav(1, 1, 16_000, 12, &[0, 0])),
            Err(Some(WavError::Invalid(_)))
        ));
        assert!(matches!(
            header(wav(1, 1, 16_000, 16, &[])),
            Err(Some(WavError::Invalid(_)))
        ));
        let mut no_fmt = b"RIFF\x0c\0\0\0WAVEdata\0\0\0\0".to_vec();
        no_fmt.truncate(20);
        assert!(matches!(header(no_fmt), Err(Some(WavError::Invalid(_)))));
    }
}
