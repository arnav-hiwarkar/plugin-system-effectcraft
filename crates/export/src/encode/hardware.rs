use super::{Codes, FrameRate, Packet, Result, SampleEntry, VideoEncoder, Yuv420, enc, tag_nclx_limited};
use craft_media::isobmff::AvcConfig;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

const MAX_SAMPLE: usize = 32 << 20;
const MAX_BATCH: usize = 64 << 20;
const MAX_PENDING: u64 = 128;

pub(super) fn new(w: u32, h: u32, rate: FrameRate, bitrate_kbps: u32, codes: Codes) -> Result<Box<dyn VideoEncoder>> {
    if [w, h].iter().any(|&n| n == 0 || n > u16::MAX as u32 || n % 2 != 0) || [rate.num, rate.den].iter().any(|&n| !(1..=i32::MAX as i64).contains(&n)) {
        return Err(enc("invalid VideoToolbox dimensions or frame rate"));
    }
    if w > 8192 || h > 4320 || rate.as_f64() > 240.0 || !(100..=1_000_000).contains(&bitrate_kbps) {
        return Err(enc("VideoToolbox needs at most 8192×4320 and 240 fps, and 100–1000000 kbps"));
    }
    let gop = (rate.as_f64() * 2.0).round().max(1.0) as i32;
    let mut child = Command::new("/opt/homebrew/bin/ffmpeg")
        .env_clear()
        .current_dir("/")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-protocol_whitelist",
            "pipe",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "-video_size",
            &format!("{w}x{h}"),
            "-framerate",
            &format!("{}/{}", rate.num, rate.den),
            "-i",
            "pipe:0",
            "-map",
            "0:v:0",
            "-c:v",
            "h264_videotoolbox",
            "-allow_sw",
            "0",
            "-bf",
            "0",
            "-g",
            &gop.to_string(),
            "-b:v",
            &format!("{}k", bitrate_kbps),
            "-color_range",
            "tv",
            "-color_primaries",
            &codes.primaries.to_string(),
            "-color_trc",
            &codes.transfer.to_string(),
            "-colorspace",
            &codes.matrix.to_string(),
            "-fps_mode",
            "passthrough",
            "-bsf:v",
            "h264_metadata=aud=insert",
            "-flush_packets",
            "1",
            "-f",
            "h264",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| enc(format!("starting VideoToolbox encoder: {e}")))?;
    let output = child.stdout.take();
    let pipe = craft_encode::EncoderPipe::new(child).map_err(enc)?;
    let output = output.ok_or_else(|| enc("missing encoder output"))?;
    let mut vt = Hardware { w, h, codes, pipe, reader: None, queue: Arc::default(), sets: None, sent: 0, received: 0 };
    let queue = Arc::clone(&vt.queue);
    vt.reader = Some(
        thread::Builder::new()
            .name("vt-h264".into())
            .spawn(move || parse(output, |packet| queue.lock().map_err(|_| enc("encoder queue poisoned"))?.push(packet)))
            .map_err(enc)?,
    );
    Ok(Box::new(vt))
}

#[derive(Default)]
struct Batch {
    packets: Vec<Packet>,
    bytes: usize,
}

impl Batch {
    fn push(&mut self, packet: Packet) -> Result<()> {
        if self.packets.len() >= MAX_PENDING as usize || packet.data.len() > MAX_BATCH - self.bytes {
            return Err(enc("VideoToolbox output queue exceeded its limit"));
        }
        self.bytes += packet.data.len();
        self.packets.push(packet);
        Ok(())
    }
}

struct Hardware {
    w: u32,
    h: u32,
    codes: Codes,
    pipe: craft_encode::EncoderPipe,
    reader: Option<JoinHandle<Result<Sets>>>,
    queue: Arc<Mutex<Batch>>,
    sets: Option<Sets>,
    sent: u64,
    received: u64,
}

impl Drop for Hardware {
    fn drop(&mut self) {
        self.pipe.stop();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Hardware {
    fn drain(&mut self, done: bool) -> Result<Vec<Packet>> {
        let batch = std::mem::take(&mut *self.queue.lock().map_err(|_| enc("encoder queue poisoned"))?);
        self.received += batch.packets.len() as u64;
        check_counts(self.sent, self.received, done)?;
        Ok(batch.packets)
    }
}

fn check_counts(sent: u64, received: u64, done: bool) -> Result<()> {
    if received > sent || sent - received > MAX_PENDING || (done && (sent == 0 || sent != received)) {
        return Err(enc(format!("VideoToolbox returned {received} samples for {sent} frames")));
    }
    Ok(())
}

impl VideoEncoder for Hardware {
    fn set_cancel(&mut self, cancel: Arc<std::sync::atomic::AtomicBool>) {
        self.pipe.set_cancel(cancel)
    }
    fn input_description(&self) -> Option<&'static str> {
        Some("FFmpeg helper, planar 4:2:0 input")
    }
    fn sample_entry(&self) -> SampleEntry {
        let config = match &self.sets {
            Some(s) => AvcConfig::new(vec![s.sps.clone()], vec![s.pps.clone()], 4),
            None => AvcConfig::new(Vec::new(), Vec::new(), 4),
        };
        let mut entry = SampleEntry::avc(config, self.w as u16, self.h as u16);
        tag_nclx_limited(&mut entry, self.codes);
        entry
    }
    fn takes_yuv420(&self) -> bool {
        true
    }
    fn encode(&mut self, rgba: &[u8], index: u64) -> Result<Vec<Packet>> {
        let (w, h) = (self.w as usize, self.h as usize);
        if rgba.len() != w * h * 4 {
            return Err(enc("invalid RGBA frame size"));
        }
        self.encode_yuv420(&Yuv420::from_rgba(rgba, w, h), index)
    }
    fn encode_yuv420(&mut self, frame: &Yuv420, index: u64) -> Result<Vec<Packet>> {
        if index != self.sent {
            return Err(enc("nonsequential VideoToolbox input"));
        }
        let n = self.w as usize * self.h as usize;
        let valid = match frame {
            Yuv420::Packed(p) => p.len() == n + n / 2,
            Yuv420::Planes { y, u, v } => y.len() == n && u.len() == n / 4 && v.len() == n / 4,
        };
        if !valid {
            return Err(enc("invalid VideoToolbox YUV frame size"));
        }
        match frame {
            Yuv420::Packed(bytes) => self.pipe.write(&[bytes]),
            Yuv420::Planes { y, u, v } => self.pipe.write(&[y, u, v]),
        }
        .map_err(super::pipe_error)?;
        self.sent += 1;
        self.drain(false)
    }
    fn flush(&mut self) -> Result<Vec<Packet>> {
        let status = self.pipe.finish().map_err(super::pipe_error)?;
        let reader = self.reader.take().ok_or_else(|| enc("encoder already closed"))?;
        let sets = reader.join().map_err(|_| enc("VideoToolbox reader failed"))??;

        if !status.success() {
            return Err(enc(format!("VideoToolbox encoder exited with {status}")));
        }
        let tail = self.drain(true)?;
        self.sets = Some(sets);
        Ok(tail)
    }
}

#[derive(Default)]
struct Sets {
    sps: Vec<u8>,
    pps: Vec<u8>,
}

#[derive(Default)]
struct Stream {
    sets: Sets,
    started: bool,
    first_sent: bool,
    key: Option<bool>,
    data: Vec<u8>,
}

impl Stream {
    fn finish(&mut self, emit: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
        let key = self.key.take().ok_or_else(|| enc("missing H.264 picture"))?;
        if !self.first_sent && !key {
            return Err(enc("first H.264 picture is not IDR"));
        }
        self.first_sent = true;
        emit(Packet { data: std::mem::take(&mut self.data), key, cto: 0 })
    }

    fn nal(&mut self, start: usize, emit: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
        let nal = &self.data[start + 4..];
        if nal.len() < 2 || nal[0] & 0x80 != 0 {
            return Err(enc("invalid H.264 NAL"));
        }
        let kind = nal[0] & 31;
        match kind {
            9 => {
                if !matches!(nal, [9, 0x10] | [9, 0x30]) {
                    return Err(enc("expected I/P access unit"));
                }
                self.data.truncate(start);
                if self.started {
                    self.finish(emit)?
                }
                self.started = true;
                return Ok(());
            }
            _ if !self.started => return Err(enc("missing H.264 delimiter")),
            7 | 8 => {
                if self.key.is_some() || nal.len() > u16::MAX as usize || (kind == 7 && nal.len() < 5) {
                    return Err(enc("invalid H.264 parameter set"));
                }
                let dst = if kind == 7 { &mut self.sets.sps } else { &mut self.sets.pps };
                if dst.is_empty() {
                    dst.extend_from_slice(nal)
                } else if dst.as_slice() != nal {
                    return Err(enc("H.264 parameter set changed"));
                }
                self.data.truncate(start);
                return Ok(());
            }
            1 | 5 => {
                if self.sets.sps.is_empty() || self.sets.pps.is_empty() || self.key.is_some_and(|key| key != (kind == 5)) {
                    return Err(enc("inconsistent H.264 picture"));
                }
                self.key = Some(kind == 5);
            }
            6 | 12 => {}
            _ => return Err(enc("unexpected H.264 NAL type")),
        }

        let len = nal.len();
        if self.data.len() > MAX_SAMPLE {
            return Err(enc("oversized H.264 sample"));
        }
        self.data[start..start + 4].copy_from_slice(&(len as u32).to_be_bytes());
        Ok(())
    }
}

#[derive(Default)]
struct AnnexB {
    stream: Stream,
    start: Option<usize>,
    zeros: usize,
}

impl AnnexB {
    fn append(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let start = self.start.ok_or_else(|| enc("missing H.264 start code"))?;
        let data = &mut self.stream.data;
        let size = data.len() + self.zeros + bytes.len();
        let header = data.get(start + 4).copied().unwrap_or(bytes[0]);
        let limit = match header & 31 {
            9 => start + 4 + 2,
            7 | 8 => start + 4 + u16::MAX as usize,
            _ => MAX_SAMPLE,
        };
        if size > limit {
            return Err(enc("oversized H.264 sample"));
        }
        if self.zeros != 0 {
            data.resize(data.len() + self.zeros, 0);
            self.zeros = 0;
        }
        data.extend_from_slice(bytes);
        Ok(())
    }

    fn prefix(&mut self, emit: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
        if let Some(start) = self.start {
            self.stream.nal(start, emit)?;
        }
        self.zeros = 0;
        self.start = Some(self.stream.data.len());
        self.stream.data.extend_from_slice(&[0; 4]);
        Ok(())
    }

    fn feed(&mut self, mut bytes: &[u8], emit: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
        while !bytes.is_empty() {
            let end = next_one(bytes);
            let run = &bytes[..end];
            let keep = run.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            self.append(&run[..keep])?;
            self.zeros += end - keep;
            if self.zeros > MAX_SAMPLE {
                return Err(enc("excess H.264 padding"));
            }
            if end == bytes.len() {
                break;
            }
            if self.zeros >= 2 {
                self.prefix(emit)?;
            } else {
                self.append(&[1])?;
            }
            bytes = &bytes[end + 1..];
        }
        Ok(())
    }
}

fn next_one(bytes: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let mut offset = 0;
    for &word in bytes.as_chunks::<8>().0 {
        let x = u64::from_ne_bytes(word) ^ ONES;
        if x.wrapping_sub(ONES) & !x & (ONES << 7) != 0 {
            break;
        }
        offset += 8;
    }
    bytes[offset..].iter().position(|&b| b == 1).map_or(bytes.len(), |i| offset + i)
}

fn parse(mut input: impl Read, mut emit: impl FnMut(Packet) -> Result<()>) -> Result<Sets> {
    let mut parser = AnnexB::default();
    let mut buf = [0u8; 32768];
    loop {
        match input.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => parser.feed(&buf[..n], &mut emit)?,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(enc(e)),
        }
    }
    let start = parser.start.ok_or_else(|| enc("missing H.264 start code"))?;
    parser.stream.nal(start, &mut emit)?;
    parser.stream.finish(&mut emit)?;
    Ok(parser.stream.sets)
}
#[cfg(test)]
mod tests {
    use super::*;

    const IDR: &[u8] = &[0, 0, 0, 1, 9, 0x10, 0, 0, 1, 0x27, 100, 0, 20, 0xac, 0, 0, 0, 1, 0x28, 0xee, 0, 0, 1, 0x25, 0xb8];

    #[test]
    fn split_prefixes_multiple_slices_and_last_frame() -> Result<()> {
        struct Bytes<'a>(&'a [u8]);
        impl Read for Bytes<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(&mut buf[..1])
            }
        }
        let mut data = IDR.to_vec();
        data.extend_from_slice(&[0, 0, 1, 0x25, 0x42, 0, 0, 0, 1, 9, 0x30, 0, 0, 1, 6, 0, 0, 3, 1, 0, 0, 1, 0x21, 0xe1, 0, 0]);
        let mut packets = Vec::new();
        let sets = parse(Bytes(&data), |p| {
            packets.push(p);
            Ok(())
        })?;
        assert_eq!(sets.sps, [0x27, 100, 0, 20, 0xac]);
        assert_eq!(sets.pps, [0x28, 0xee]);
        assert_eq!(packets.len(), 2);
        assert!(packets[0].key && !packets[1].key);
        assert!(packets.iter().all(|p| p.cto == 0));
        assert_eq!(packets[0].data, [0, 0, 0, 2, 0x25, 0xb8, 0, 0, 0, 2, 0x25, 0x42]);
        assert_eq!(packets[1].data, [0, 0, 0, 5, 6, 0, 0, 3, 1, 0, 0, 0, 2, 0x21, 0xe1]);
        Ok(())
    }

    #[test]
    fn rejects_invalid_streams() {
        let invalid = |input: &[u8]| parse(input, |_| Ok(())).is_err();
        assert!(invalid(&[]));
        assert!(invalid(&IDR[6..]));
        assert!(invalid(&IDR[..IDR.len() - 1]));
        assert!(invalid(&[0, 0, 1, 9, 0x10, 0, 0, 1, 0x25, 0xb8]));
        assert!(!invalid(&[IDR, IDR].concat()));
        let mut changed = [IDR, IDR].concat();
        changed[IDR.len() + 10] = 77;
        assert!(invalid(&changed));
        for suffix in [&[0, 0, 1, 9, 0x50, 0, 0, 1, 0x21, 0xaa][..], &[0, 0, 1, 9, 0x30], &[0, 0, 1], &[0, 0, 1, 0x21, 0xe1]] {
            assert!(invalid(&[IDR, suffix].concat()));
        }
    }

    #[test]
    fn limits_and_frame_counts() {
        assert!(check_counts(2, 1, false).is_ok());
        assert!(check_counts(2, 1, true).is_err());
        assert!(check_counts(2, 3, false).is_err());
        assert!(check_counts(0, 0, true).is_err());
        assert!(check_counts(2, 2, true).is_ok());
        assert!(check_counts(MAX_PENDING + 1, 0, false).is_err());
        let mut batch = Batch { bytes: MAX_BATCH, ..Batch::default() };
        assert!(batch.push(Packet { data: vec![1], key: true, cto: 0 }).is_err());
        let mut stream = Stream { started: true, ..Stream::default() };
        stream.data.resize(4 + 65536, 7);
        assert!(stream.nal(0, &mut |_| Ok(())).is_err());
    }

    #[test]
    fn every_split_preserves_escaped_payload_and_padding() -> Result<()> {
        let mut data = IDR.to_vec();
        let payload = [0x25, 1, 1, 0, 1, 0, 0, 3, 1, 0, 0, 3, 0, 2, 0xff, 0x80];
        data.extend_from_slice(&[0, 0, 0, 0, 0, 1]);
        data.extend_from_slice(&payload);
        data.extend_from_slice(&[0, 0, 0, 0, 1, 9, 0x30, 0, 0, 1, 0x21, 0xe1, 0, 0]);
        for split in 0..=data.len() {
            let (a, b) = data.split_at(split);
            let mut packets = Vec::new();
            parse(a.chain(b), |packet| {
                packets.push(packet);
                Ok(())
            })?;
            assert_eq!(packets.len(), 2);
            assert_eq!(&packets[0].data[6..10], &(payload.len() as u32).to_be_bytes());
            assert_eq!(&packets[0].data[10..], payload);
            assert_eq!(packets[1].data, [0, 0, 0, 2, 0x21, 0xe1]);
        }
        Ok(())
    }

    #[test]
    fn large_slice_survives_interrupted_reads() -> Result<()> {
        struct InterruptedOnce<'a>(bool, &'a [u8]);
        impl Read for InterruptedOnce<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if std::mem::take(&mut self.0) {
                    return Err(std::io::ErrorKind::Interrupted.into());
                }
                self.1.read(buf)
            }
        }
        let mut data = IDR.to_vec();
        data.extend((0..100_000).map(|i| (i % 255 + 1) as u8));
        let payload = &data[IDR.len() - 2..];
        let mut packets = Vec::new();
        parse(InterruptedOnce(true, &data), |p| {
            packets.push(p);
            Ok(())
        })?;
        assert_eq!(packets.len(), 1);
        assert_eq!(&packets[0].data[..4], &(payload.len() as u32).to_be_bytes());
        assert_eq!(&packets[0].data[4..], payload);
        Ok(())
    }

    #[test]
    fn full_queue_stops_parsing_before_another_read() {
        struct OneRead<'a>(&'a [u8]);
        impl Read for OneRead<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert!(!self.0.is_empty());
                self.0.read(buf)
            }
        }
        let mut queue = Batch { bytes: MAX_BATCH - 1, ..Batch::default() };
        assert!(parse(OneRead(&[IDR, IDR].concat()), |p| queue.push(p)).is_err());
        assert!(queue.packets.is_empty());
    }
}
