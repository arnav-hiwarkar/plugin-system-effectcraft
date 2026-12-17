//! Hardware-required VideoToolbox sessions. GPU frames arrive as packed Y, U, V.
//! CPU renders can pass RGBA straight to Apple's colour converter.
use super::{Codes, FrameRate, Packet, Result, SampleEntry, VideoEncoder, Yuv420, enc, tag_nclx_limited};
use crate::ExportError;
use craft_media::isobmff::{AvcConfig, HevcConfig};
use craft_videotoolbox::{VtConfig, VtEncoder, VtInput, VtPacket, VtProfile, VtRate};
#[cfg(test)]
use effectcraft_project::render_queue::CodecProfile;
use effectcraft_project::render_queue::{OutputFormat, OutputModule, RateControlMode};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) fn new(w: u32, h: u32, rate: FrameRate, om: &OutputModule, codes: Codes, gpu: bool) -> Result<Box<dyn VideoEncoder>> {
    let hdr = matches!(codes, Codes { primaries: 9, transfer: 16 | 18, matrix: 9 }) && om.format == OutputFormat::Hevc;
    if !hdr && codes != (Codes { primaries: 1, transfer: 1, matrix: 1 }) {
        if om.format == OutputFormat::H264 && std::env::var_os("CRAFT_VIDEOTOOLBOX").as_deref() == Some(std::ffi::OsStr::new("1")) {
            return super::hardware::new(w, h, rate, om.bitrate_kbps, codes);
        }
        return Err(ExportError::Unsupported("Native VideoToolbox requires Rec.709 or sRGB output. Choose Built-in for this colour space.".into()));
    }
    if w > 8192 || h > 4320 || !(1..=i32::MAX as i64).contains(&rate.num) || !(1..=i32::MAX as i64).contains(&rate.den) || rate.as_f64() > 240.0 {
        return Err(enc("VideoToolbox needs a valid frame rate up to 240 fps and at most 8192×4320"));
    }
    let profile = match om.format {
        OutputFormat::H264 => VtProfile::High,
        OutputFormat::Hevc if om.videotoolbox_for_output(hdr) => {
            if hdr {
                VtProfile::HevcMain10
            } else {
                VtProfile::HevcMain
            }
        }
        _ => {
            return Err(ExportError::Unsupported("Use Level Auto and HEVC Main for SDR or Main 10 for Rec. 2100 PQ or HLG.".into()));
        }
    };
    let target_kbps = om.bitrate_kbps;
    let control = if om.format == OutputFormat::Hevc && om.codec.rate_control == RateControlMode::Quality {
        VtRate::Quality { percent: om.codec.quality }
    } else if (100..=1_000_000).contains(&target_kbps) {
        VtRate::Vbr { target_kbps, max_kbps: 2 * target_kbps }
    } else {
        return Err(enc("VideoToolbox needs 100–1000000 kbps"));
    };
    let config = VtConfig {
        width: w,
        height: h,
        timescale: rate.num as u32,
        frame_duration: rate.den as u32,
        keyframe_interval: om.keyint(rate.as_f64()),
        profile,
        rate: control,
    };
    let session = if hdr {
        VtEncoder::with_p010_input(config, codes.transfer)
    } else if gpu {
        VtEncoder::new(config)
    } else {
        VtEncoder::with_rgba_input(config.clone()).or_else(|_| VtEncoder::new(config))
    }
    .map_err(enc)?;
    let mut entry = SampleEntry::avc(AvcConfig::new(Vec::new(), Vec::new(), 4), w as u16, h as u16);
    tag_nclx_limited(&mut entry, codes);
    Ok(Box::new(Native { session, entry, codes, stop: None }))
}

struct Native {
    session: VtEncoder,
    entry: SampleEntry,
    codes: Codes,
    stop: Option<Arc<AtomicBool>>,
}

impl Native {
    fn check(&self) -> Result<()> {
        if self.stop.as_ref().is_some_and(|stop| stop.load(Ordering::Acquire)) {
            return Err(ExportError::Cancelled);
        }
        Ok(())
    }
    fn packets(&mut self, packets: Vec<VtPacket>) -> Result<Vec<Packet>> {
        self.check()?;
        if self.session.submitted() == 1 {
            let p = self.session.parameter_sets().ok_or_else(|| enc("VideoToolbox returned no codec configuration"))?;
            let c = self.session.config();
            let (w, h) = (c.width as u16, c.height as u16);
            self.entry = if matches!(c.profile, VtProfile::HevcMain | VtProfile::HevcMain10) {
                let cfg = HevcConfig::parse(p.hvcc.as_deref().ok_or_else(|| enc("missing hvcC"))?).map_err(enc)?;
                if cfg.vps().is_empty() || cfg.sps().is_empty() || cfg.pps().is_empty() || cfg.length_size != 4 {
                    return Err(enc("incomplete HEVC parameter sets"));
                }
                SampleEntry::hevc(cfg, w, h)
            } else {
                if p.sps.is_empty() || p.pps.is_empty() {
                    return Err(enc("incomplete AVC parameter sets"));
                }
                SampleEntry::avc(AvcConfig::new(p.sps, p.pps, 4), w, h)
            };
            tag_nclx_limited(&mut self.entry, self.codes);
        }
        Ok(packets.into_iter().map(|p| Packet { data: p.data, key: p.key, cto: 0 }).collect())
    }
}

impl VideoEncoder for Native {
    fn pool(&self) -> Option<craft_videotoolbox::metal::SurfacePool> {
        self.session.surface_pool().or_else(|| self.session.p010_surface_pool())
    }
    fn encode_surface(&mut self, surface: &craft_videotoolbox::metal::Surface, index: u64) -> Result<Vec<Packet>> {
        self.check()?;
        let packets = self.session.encode_surface(index, surface).map_err(enc)?;
        self.packets(packets)
    }
    fn set_cancel(&mut self, stop: Arc<AtomicBool>) {
        self.stop = Some(stop);
    }
    fn input_description(&self) -> Option<&'static str> {
        Some(if self.session.input() == VtInput::P010 {
            "native P010 input"
        } else if self.takes_yuv420() {
            "native NV12 input"
        } else {
            "native BGRA input"
        })
    }
    fn sample_entry(&self) -> SampleEntry {
        self.entry.clone()
    }
    fn takes_yuv420(&self) -> bool {
        self.session.input() == VtInput::Nv12
    }
    fn encode_main10(&mut self, planes: &super::main10::Planes, index: u64) -> Result<Vec<Packet>> {
        self.check()?;
        if self.session.submitted() != index {
            return Err(enc("Main 10 frames must arrive in order"));
        }
        let p = self.session.encode_p010(&planes.y, &planes.u, &planes.v).map_err(enc)?;
        self.packets(p)
    }
    fn encode(&mut self, rgba: &[u8], index: u64) -> Result<Vec<Packet>> {
        if self.session.input() == VtInput::P010 {
            return Err(enc("Main 10 requires 10-bit planes"));
        }
        self.check()?;
        let (w, h) = (self.session.config().width as usize, self.session.config().height as usize);
        if rgba.len() != w * h * 4 {
            return Err(enc("invalid RGBA frame size"));
        }
        if !self.takes_yuv420() {
            match self.session.encode_rgba(index, rgba) {
                Ok((p, _)) => return self.packets(p),
                Err(_) if index == 0 => self.session = VtEncoder::new(self.session.config().clone()).map_err(enc)?,
                Err(e) => return Err(enc(e)),
            }
        }
        self.encode_yuv420(&Yuv420::from_rgba(rgba, w, h), index)
    }
    fn encode_yuv420(&mut self, frame: &Yuv420, index: u64) -> Result<Vec<Packet>> {
        self.check()?;
        let (w, h) = (self.session.config().width as usize, self.session.config().height as usize);
        if matches!(frame,Yuv420::Packed(p) if p.len()!=w*h*3/2) {
            return Err(enc("invalid packed 4:2:0 length"));
        }
        let (y, u, v) = frame.slices(w, h);
        let p = self.session.encode(index, y, u, v).map_err(enc)?;
        self.packets(p)
    }
    fn flush(&mut self) -> Result<Vec<Packet>> {
        self.check()?;
        let p = self.session.flush().map_err(enc)?;
        self.packets(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDR: Codes = Codes { primaries: 1, transfer: 1, matrix: 1 };

    #[test]
    fn never_silently_downgrades_hevc() {
        let mut om = OutputModule::for_format(OutputFormat::Hevc);
        let open = |om: &OutputModule, codes| new(320, 180, FrameRate::new(24, 1), om, codes, true);
        om.codec.profile = CodecProfile::Main10;
        assert!(matches!(open(&om, SDR), Err(ExportError::Unsupported(_))));
        om.codec.profile = CodecProfile::Main;
        om.codec.level = Some(41);
        assert!(matches!(open(&om, SDR), Err(ExportError::Unsupported(_))));
        om.codec.level = None;
        assert!(matches!(open(&om, Codes { primaries: 9, transfer: 16, matrix: 9 }), Err(ExportError::Unsupported(_))));
    }

    #[test]
    fn native_encoder_checks_lengths_and_cancellation_before_submit() {
        let om = OutputModule::for_format(OutputFormat::H264);
        let Ok(mut encoder) = new(320, 180, FrameRate::new(24, 1), &om, SDR, true) else { return };
        assert!(encoder.encode_yuv420(&Yuv420::Packed(vec![17; 12]), 0).is_err());
        encoder.set_cancel(Arc::new(AtomicBool::new(true)));
        assert!(matches!(encoder.encode_yuv420(&Yuv420::Packed(vec![]), 0), Err(ExportError::Cancelled)));
        assert!(matches!(encoder.flush(), Err(ExportError::Cancelled)));
    }
}
