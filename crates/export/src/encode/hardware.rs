use super::{Codes, FrameRate, Packet, Result, SampleEntry, VideoEncoder, Yuv420, enc, tag_nclx_limited};
use craft_media::isobmff::AvcConfig;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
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
    let child = Command::new("/opt/homebrew/bin/ffmpeg")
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
    let mut vt = Hardware { w, h, codes, child, input: None, reader: None, queue: Arc::default(), sets: None, sent: 0, received: 0 };
    vt.input = vt.child.stdin.take();
    let output = vt.child.stdout.take().ok_or_else(|| enc("missing encoder output"))?;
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
    child: Child,
    input: Option<ChildStdin>,
    reader: Option<JoinHandle<Result<Sets>>>,
    queue: Arc<Mutex<Batch>>,
    sets: Option<Sets>,
    sent: u64,
    received: u64,
}

impl Drop for Hardware {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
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
        let input = self.input.as_mut().ok_or_else(|| enc("encoder already closed"))?;
        let (y, u, v) = frame.slices(self.w as usize, self.h as usize);
        for plane in [y, u, v] {
            input.write_all(plane).map_err(|e| enc(format!("writing VideoToolbox input: {e}")))?;
        }
        self.sent += 1;
        self.drain(false)
    }
    fn flush(&mut self) -> Result<Vec<Packet>> {
        drop(self.input.take());
        let reader = self.reader.take().ok_or_else(|| enc("encoder already closed"))?;
        let sets = reader.join().map_err(|_| enc("VideoToolbox reader failed"))??;
        let status = self.child.wait().map_err(enc)?;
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

    fn nal(&mut self, nal: &[u8], emit: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
        if nal.len() < 2 || nal[0] & 0x80 != 0 {
            return Err(enc("invalid H.264 NAL"));
        }
        let kind = nal[0] & 31;
        match kind {
            9 => {
                if !matches!(nal, [9, 0x10] | [9, 0x30]) {
                    return Err(enc("expected I/P access unit"));
                }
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
        if self.data.len() + 4 + nal.len() > MAX_SAMPLE {
            return Err(enc("oversized H.264 sample"));
        }
        self.data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        self.data.extend_from_slice(nal);
        Ok(())
    }
}

fn parse(mut input: impl Read, mut emit: impl FnMut(Packet) -> Result<()>) -> Result<Sets> {
    let mut stream = Stream::default();
    let mut buf = [0u8; 32768];
    let mut nal = Vec::new();
    let mut zeros = 0;
    let mut prefix = false;
    loop {
        let n = match input.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(enc(e)),
        };
        for &byte in &buf[..n] {
            if byte == 0 {
                zeros += 1;
                if zeros > MAX_SAMPLE {
                    return Err(enc("excess H.264 padding"));
                }
                continue;
            }
            if byte == 1 && zeros >= 2 {
                if prefix {
                    stream.nal(&nal, &mut emit)?;
                    nal.clear()
                }
                prefix = true;
            } else {
                if !prefix || nal.len() + zeros >= MAX_SAMPLE {
                    return Err(enc("invalid or oversized H.264 NAL"));
                }
                if zeros != 0 {
                    nal.resize(nal.len() + zeros, 0)
                }
                nal.push(byte);
            }
            zeros = 0;
        }
    }
    stream.nal(&nal, &mut emit)?;
    stream.finish(&mut emit)?;
    Ok(stream.sets)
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
        assert!(stream.nal(&vec![7; 65536], &mut |_| Ok(())).is_err());
    }
}
