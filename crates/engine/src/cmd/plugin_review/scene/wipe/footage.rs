//! File approvals belong to one desktop permission. No decoder receives a
//! request until both files have been approved and checked against their hashes.
use super::super::{Command, Permission, Preview, PreviewTask, Scene, Session};
use super::{Comp, Frame, Image, ItemKind, Layer, LayerSource, LayerTarget, PLAIN, Sources, Staged, Tick, Wipe, native, pair, plain_layer};
use effectcraft_project::{FieldOrder, Footage, FootageKind, ItemId, VIDEO_EXTENSIONS};
use effectcraft_raster::Image as Pixels;
use effectcraft_render::{
    Backend, FootageSource, RenderOpts, Renderer,
    reads::{FileStamp, ReadLog},
};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::Path,
    sync::{Arc, OnceLock, atomic::Ordering},
};

const CHANGED: &str = "Wipe source changed or unavailable. Reload footage and review again.";
const BOTH: &str = "Approve the outgoing and incoming files separately before preview.";
const CANCEL: &str = "Wipe cancelled.";
const LIMIT: u64 = 2 << 30;

#[derive(Clone, Copy)]
pub(super) struct Input<'a> {
    item: ItemId,
    file: &'a Footage,
    layer: &'a Layer,
}

pub(super) fn inputs<'a>(t: &'a LayerTarget, c: &'a Comp, top: &'a Layer, bottom: &'a Layer, first: i64, last: i64) -> Result<[Input<'a>; 2], String> {
    if last.saturating_sub(first) >= 120 || u64::from(c.width) * u64::from(c.height) > 8_847_360 {
        return Err("Use at most 120 overlap frames and 8,847,360 pixels per frame.".into());
    }
    let settings = &t.project.settings;
    if settings.working_space.is_some() && settings.output_space.is_some_and(|space| space != effectcraft_color::ColorSpace::Srgb)
        || settings.working_space.is_none() && settings.working_gamma_24()
    {
        return Err("Use sRGB output or unmanaged gamma 2.2 for wipe previews.".into());
    }
    let input = |layer: &'a Layer| -> Result<Input<'a>, String> {
        let LayerSource::Footage { item } = layer.source else { return Err(PLAIN.into()) };
        let src = t.project.item(item).ok_or(PLAIN)?;
        let ItemKind::Footage(f) = &src.kind else { return Err(PLAIN.into()) };
        let path = Path::new(&f.path);
        let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
        let valid = match f.kind {
            FootageKind::Still => matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp"),
            FootageKind::Video => VIDEO_EXTENSIONS.contains(&ext.as_str()) && f.frame_rate == c.frame_rate && f.native_rate.is_none_or(|r| r == c.frame_rate),
            _ => false,
        };
        if !valid
            || !path.is_absolute()
            || f.path.chars().any(char::is_control)
            || src.proxy.is_some()
            || f.missing
            || !f.has_video
            || f.layer.is_some()
            || !f.sequence.is_empty()
            || f.pixel_aspect != 1.
            || (f.width, f.height) != (c.width, c.height)
            || f.invert_alpha
            || f.fields != FieldOrder::Off
            || f.loop_count != 1
            || f.data.is_some()
        {
            return Err("Choose original composition-sized PNG, JPEG, BMP or progressive movies at composition rate, without proxies, loops or layers.".into());
        }
        plain_layer(c, layer, 100., f.has_audio)?;
        for index in first..=last {
            let at = c.frame_rate.tick_of(index);
            at.0.checked_sub(layer.start_time.0).ok_or(PLAIN)?;
            let time = layer.layer_time(at);
            if !layer.is_active_at(at) || (f.kind == FootageKind::Video && (time < Tick::ZERO || time >= f.duration || c.frame_rate.snap(time) != time)) {
                return Err("Align both movies to frames and cover the complete overlap with available media.".into());
            }
        }
        Ok(Input { item, file: f, layer })
    };
    let files = [input(top)?, input(bottom)?];
    if files[0].item == files[1].item
        || files[0].file.path == files[1].file.path
        || t.project.items.values().any(|i| matches!(&i.kind,ItemKind::Comp(parent) if parent.layers.iter().any(|l|l.source.item()==Some(t.comp))))
    {
        return Err("Use two distinct files in a composition that is not nested elsewhere.".into());
    }
    Ok(files)
}

pub(super) fn description([a, b]: &[Input<'_>; 2]) -> String {
    format!(
        "Outgoing footage #{} · {}\nIncoming footage #{} · {}\nApprove each whole file separately (up to 2 GiB each). Check opacity across the overlap and preview up to nine CPU frames. Audio stays unchanged.",
        a.item.0, a.file.path, b.item.0, b.file.path
    )
}

#[derive(Clone, PartialEq, Eq)]
struct Frozen {
    stamp: FileStamp,
    digest: [u8; 32],
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn metadata(path: &str) -> Result<std::fs::Metadata, String> {
    let p = Path::new(path);
    if p.components().any(|v| matches!(v, std::path::Component::ParentDir))
        || p.ancestors().any(|a| std::fs::symlink_metadata(a).map_or(true, |m| m.file_type().is_symlink()))
    {
        return Err("Use a direct file path without symbolic links.".into());
    }
    let md = std::fs::symlink_metadata(p).map_err(|_| CHANGED)?;
    if !md.is_file() || !(1..=LIMIT).contains(&md.len()) {
        return Err("Use regular files of at most 2 GiB each.".into());
    }
    Ok(md)
}

impl Frozen {
    fn from_metadata(md: &std::fs::Metadata, digest: [u8; 32]) -> Self {
        Self {
            stamp: FileStamp::of_metadata(md),
            digest,
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (md.dev(), md.ino(), md.ctime(), md.ctime_nsec())
            },
        }
    }
    fn current(&self, path: &str) -> Result<(), String> {
        if Self::from_metadata(&metadata(path)?, self.digest) != *self {
            return Err(CHANGED.into());
        }
        Ok(())
    }
    fn read(path: &str, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        if stop() {
            return Err(CANCEL.into());
        }
        let md = metadata(path)?;
        let mut frozen = Self::from_metadata(&md, [0; 32]);
        let mut file = std::fs::File::open(path).map_err(|_| CHANGED)?;
        if Self::from_metadata(&file.metadata().map_err(|_| CHANGED)?, [0; 32]) != frozen {
            return Err(CHANGED.into());
        }
        let mut hash = Sha256::new();
        let mut buf = vec![0; 64 * 1024];
        let mut size = 0;
        loop {
            if stop() {
                return Err(CANCEL.into());
            }
            let n = file.read(&mut buf).map_err(|_| CHANGED)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > md.len() {
                return Err(CHANGED.into());
            }
            hash.update(&buf[..n]);
        }
        if size != md.len() {
            return Err(CHANGED.into());
        }
        frozen.digest = hash.finalize().into();
        frozen.current(path)?;
        Ok(frozen)
    }
}

#[derive(Clone)]
pub(in super::super) struct Approvals(Arc<[(String, OnceLock<Frozen>); 2]>);

impl Approvals {
    pub(in super::super) fn for_scene(scene: &Scene) -> Result<Option<Self>, String> {
        let Command::Wipe(w) = scene.offer.tool.command else { return Ok(None) };
        let Sources::Files(inputs) = pair(&scene.target, w)?.sources else { return Ok(None) };
        Ok(Some(Self(Arc::new(inputs.map(|i| (i.file.path.clone(), OnceLock::new()))))))
    }
    fn verify(&self, stop: &dyn Fn() -> bool) -> Result<(), String> {
        if self.0.iter().any(|(_, slot)| slot.get().is_none()) {
            return Err(BOTH.into());
        }
        #[cfg(unix)]
        {
            let a = self.0[0].1.get().ok_or(BOTH)?.identity;
            let b = self.0[1].1.get().ok_or(BOTH)?.identity;
            if (a.0, a.1) == (b.0, b.1) {
                return Err("Choose two distinct source files.".into());
            }
        }
        for (path, slot) in self.0.iter() {
            if slot.get() != Some(&Frozen::read(path, stop)?) {
                return Err(CHANGED.into());
            }
        }
        Ok(())
    }
    fn current(&self) -> Result<(), String> {
        for (path, slot) in self.0.iter() {
            slot.get().ok_or(BOTH)?.current(path)?;
        }
        Ok(())
    }
}

impl Permission {
    pub fn wipe_approvals(&self) -> Option<[bool; 2]> {
        self.wipe_files.as_ref().map(|a| std::array::from_fn(|i| a.0[i].1.get().is_some()))
    }
}

pub struct VerifiedWipe {
    files: Approvals,
    preview: Preview,
}

impl Session {
    pub fn approve_wipe_input(&self, p: &Permission, index: usize, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<()>, String> {
        if self.command_gate.is_some() {
            return Err("Approve files from the desktop dialog.".into());
        }
        self.check_scene(&p.scene, Some(p))?;
        let files = p.wipe_files.clone().ok_or(BOTH)?;
        let cancellation = p.grant.cancellation();
        PreviewTask::start_interruptible(
            move |stop| {
                let request = cancellation.for_request(stop.clone())?;
                let (path, slot) = files.0.get(index).ok_or(BOTH)?;
                if slot.get().is_some() {
                    return Err("Already approved.".into());
                }
                let cancelled = || request.is_cancelled() || stop.load(Ordering::Acquire);
                let frozen = Frozen::read(path, &cancelled)?;
                if cancelled() {
                    return Err(CANCEL.into());
                }
                slot.set(frozen).map_err(|_| "Already approved.".to_owned())
            },
            wake,
        )
    }

    pub fn verify_wipe(&self, p: &Permission, preview: Preview, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<VerifiedWipe>, String> {
        if self.command_gate.is_some() {
            return Err("Apply from the desktop dialog.".into());
        }
        self.check_scene(&p.scene, Some(p))?;
        let files = p.wipe_files.clone().ok_or(BOTH)?;
        PreviewTask::start_interruptible(
            move |stop| {
                files.verify(&|| stop.load(Ordering::Acquire) || preview.ticket.is_cancelled())?;
                Ok(VerifiedWipe { files, preview })
            },
            wake,
        )
    }

    pub fn apply_verified_wipe(&mut self, p: Permission, verified: VerifiedWipe) -> Result<(), String> {
        if self.command_gate.is_some() || !p.wipe_files.as_ref().is_some_and(|a| Arc::ptr_eq(&a.0, &verified.files.0)) {
            return Err(BOTH.into());
        }
        self.check_scene(&p.scene, Some(&p))?;
        verified.files.current()?;
        self.commit_scene(p, verified.preview)
    }
}

impl Input<'_> {
    fn decode(&self, reader: &dyn FootageSource, at: Tick, approved: &(String, OnceLock<Frozen>), stop: &dyn Fn() -> bool) -> Result<Arc<Pixels>, String> {
        let frozen = approved.1.get().ok_or(BOTH)?;
        if self.file.path != approved.0 {
            return Err(CHANGED.into());
        }
        if stop() {
            return Err(CANCEL.into());
        }
        frozen.current(&self.file.path)?;
        let log = ReadLog::new();
        let mut image = None;
        reader.recording(&log, &mut || image = reader.frame(self.item, self.file, self.layer.layer_time(at)));
        if stop() {
            return Err(CANCEL.into());
        }
        let reads = log.into_files();
        if !reads.is_complete() || reads.len() != 1 || reads.get(&self.file.path) != Some(frozen.stamp) {
            return Err(CHANGED.into());
        }
        let image = image.ok_or("Unable to decode an approved wipe input.")?;
        if (image.width, image.height) != (self.file.width, self.file.height) || image.data.len() != (image.width * image.height) as usize {
            return Err(CHANGED.into());
        }
        for pixels in image.data.chunks(4096) {
            if stop() {
                return Err(CANCEL.into());
            }
            if pixels.iter().any(|p| p[3] != 1. || !p.iter().all(|v| v.is_finite())) {
                return Err("Both inputs must be opaque throughout the overlap.".into());
            }
        }
        Ok(image)
    }
}

// The compositor can only obtain the two already checked images, at the
// requested layer times. It has no route to another file or a fallback frame.
struct Sample<'a> {
    inputs: [Input<'a>; 2],
    at: Tick,
    pixels: [Arc<Pixels>; 2],
}

impl FootageSource for Sample<'_> {
    fn frame(&self, item: ItemId, file: &Footage, time: Tick) -> Option<Arc<Pixels>> {
        let i = self.inputs.iter().position(|s| s.item == item && s.file == file && s.layer.layer_time(self.at) == time)?;
        Some(self.pixels[i].clone())
    }
}

fn thumbnail(image: &Pixels, stop: &dyn Fn() -> bool) -> Result<Image, String> {
    let w = image.width as usize;
    let h = image.height as usize;
    let scale = (288. / w as f64).min(162. / h as f64).min(1.);
    let size = [w, h].map(|n| (n as f64 * scale).round().max(1.) as usize);
    let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
    for y in 0..size[1] {
        if stop() {
            return Err(CANCEL.into());
        }
        let row = (2 * y + 1) * h / (2 * size[1]);
        for x in 0..size[0] {
            let pixel = image.data[row * w + (2 * x + 1) * w / (2 * size[0])];
            if !pixel.iter().all(|v| v.is_finite()) || pixel[3] < 0.99999 {
                return Err("Invalid wipe output.".into());
            }
            rgba.extend(pixel.map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
        }
    }
    Ok(Image { size, rgba })
}

pub(in super::super) fn stage_files(
    t: &LayerTarget,
    w: Wipe,
    files: &Approvals,
    reader: &effectcraft_render::CancellableFootage<'_>,
    stop: &dyn Fn() -> bool,
) -> Result<Staged, String> {
    let p = pair(t, w)?;
    let Sources::Files(inputs) = &p.sources else { return Err(BOTH.into()) };
    files.verify(stop)?;
    // A previous cache entry can share the file size and modification time
    // despite a replacement. Reopen only the two approved inputs.
    for input in inputs {
        if stop() {
            return Err(CANCEL.into());
        }
        reader.inner.forget(&input.file.path);
    }
    let project = native(t, w, &p)?;
    let mut frames = Vec::new();
    let mut images = Vec::new();
    let span = p.last - p.first;
    let steps = span.min(8);
    let rate = p.comp.frame_rate;
    // Validate even the frames between thumbnails. A transparent frame there
    // would make the live upper-layer effect diverge from a two-source wipe.
    for index in p.first..=p.last {
        let at = rate.tick_of(index);
        let pixels = [inputs[0].decode(reader, at, &files.0[0], stop)?, inputs[1].decode(reader, at, &files.0[1], stop)?];
        if index != p.first + span * frames.len() as i64 / steps {
            continue;
        }
        if stop() {
            return Err(CANCEL.into());
        }
        let sample = Sample { inputs: *inputs, at, pixels };
        let renderer = Renderer::new(&project, &sample, RenderOpts { scale: 1., backend: Backend::Cpu, ..Default::default() });
        let image = renderer.comp_frame_checked(t.comp, at)?;
        if (image.width, image.height) != (p.comp.width, p.comp.height) {
            return Err(CHANGED.into());
        }
        images.push(thumbnail(&image, stop)?);
        let times = inputs.map(|i| i.layer.layer_time(at).seconds());
        let progress = (at - rate.tick_of(p.first)).seconds() / (rate.tick_of(p.last) - rate.tick_of(p.first)).seconds();
        frames.push(Frame {
            seconds: at.seconds(),
            particles: vec![],
            lines: vec![],
            detail: format!("Frame {index} · {:.2}% · outgoing {:.4} s → incoming {:.4} s", 100. * progress, times[0], times[1]),
        });
    }
    files.verify(stop)?;
    let summary = format!("{} CPU samples · {} overlap frames checked · two editable Progress keys", frames.len(), span + 1);
    Ok(Staged { project, frames, images, summary })
}
