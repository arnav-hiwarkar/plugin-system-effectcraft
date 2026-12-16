use super::{Codes, FrameRate, Packet, Result, SampleEntry, VideoEncoder, Yuv420, enc, tag_nclx_limited};
use craft_media::isobmff::{Av1Config, CodecConfig, FourCc};
use effectcraft_project::render_queue::{OutputModule, RateControlMode};

pub(super) struct Software {
    encoder: craft_encode::Svt,
    w: u32,
    h: u32,
    codes: Codes,
    planes: [Vec<u16>; 3],
    packed: Vec<u8>,
    depth: u8,
}

impl Software {
    pub(super) fn new(w: u32, h: u32, fps: FrameRate, om: &OutputModule, codes: Codes) -> Result<Self> {
        use craft_encode::{Config, Rate, Svt};
        let rate = match om.codec.rate_control {
            RateControlMode::Bitrate => Rate::Kbps(om.bitrate_kbps),
            RateControlMode::Quality => Rate::Crf(om.codec.av1_qindex().div_ceil(4).clamp(1, 63)),
        };
        let depth = om.codec.profile.bit_depth();
        let encoder = Svt::new(Config {
            width: w,
            height: h,
            fps_num: fps.num.try_into().map_err(enc)?,
            fps_den: fps.den.try_into().map_err(enc)?,
            depth,
            rate,
            keyint: om.keyint(fps.as_f64()),
            color: [codes.primaries, codes.transfer, codes.matrix],
            level: om.codec.level,
        })
        .map_err(enc)?;
        Ok(Self { encoder, w, h, codes, planes: Default::default(), packed: vec![], depth })
    }
}

fn packets(batch: std::io::Result<Vec<craft_encode::Packet>>) -> Result<Vec<Packet>> {
    Ok(batch.map_err(super::pipe_error)?.into_iter().map(|p| Packet { data: p.data, key: p.key, cto: 0 }).collect())
}

impl VideoEncoder for Software {
    fn set_cancel(&mut self, cancel: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        self.encoder.set_cancel(cancel)
    }
    fn sample_entry(&self) -> SampleEntry {
        let cfg = Av1Config::parse(self.encoder.av1c()).unwrap_or_default();
        let mut entry = SampleEntry::video(FourCc(*b"av01"), CodecConfig::Av1(cfg), self.w as u16, self.h as u16);
        tag_nclx_limited(&mut entry, self.codes);
        entry
    }
    fn takes_yuv420(&self) -> bool {
        self.depth == 8
    }
    fn encode_yuv420(&mut self, frame: &Yuv420, _: u64) -> Result<Vec<Packet>> {
        match frame {
            Yuv420::Packed(bytes) => packets(self.encoder.planes(&[bytes])),
            Yuv420::Planes { y, u, v } => packets(self.encoder.planes(&[y, u, v])),
        }
    }
    fn encode(&mut self, rgba: &[u8], _: u64) -> Result<Vec<Packet>> {
        if self.depth != 10 || rgba.len() != self.w as usize * self.h as usize * 4 {
            return Err(enc("invalid Main 10 input"));
        }
        let [y, u, v] = &mut self.planes;
        crate::hevc_av1::rgba_to_yuv420_bits(rgba, self.w as usize, self.h as usize, self.depth, y, u, v);
        self.packed.clear();
        self.packed.reserve(self.w as usize * self.h as usize * 3);
        self.packed.extend(self.planes.iter().flatten().flat_map(|p| p.to_le_bytes()));
        packets(self.encoder.planes(&[&self.packed]))
    }
    fn flush(&mut self) -> Result<Vec<Packet>> {
        packets(self.encoder.finish())
    }
}
