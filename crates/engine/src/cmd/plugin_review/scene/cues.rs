//! File choice is a separate read consent. The immutable Scene in Permission
//! binds that file's bytes and role to the SDK grant and its latest ticket.
mod beats;
pub use beats::{BeatEdit, BeatOptions, BeatSpeed};
mod wave;
use super::{Command, Frame, LayerSource, LayerTarget, PreviewTask, Project, Scene, Session, Tick, Value};
use craft_plugin_review::field::cues::{Captions, CueError, MAX_SRT_BYTES};
use effectcraft_keyframe::{Justify, TextDoc};
use effectcraft_project::{Marker, build};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CueKind {
    Subtitles,
    Audio,
}

impl CueKind {
    pub(super) fn of(command: &Command) -> Option<Self> {
        match command {
            Command::Captions { .. } => Some(Self::Subtitles),
            Command::Markers(_) | Command::Beats(_) => Some(Self::Audio),
            _ => None,
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::Subtitles => "srt",
            Self::Audio => "wav",
        }
    }
    pub fn choose_label(self) -> &'static str {
        match self {
            Self::Subtitles => "Choose and Read SRT",
            Self::Audio => "Choose and Read WAV",
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Subtitles => "Add Caption Layers",
            Self::Audio => "Add Composition Markers",
        }
    }
    fn read(self, path: &Path, stop: &dyn Fn() -> bool) -> Result<(Vec<u8>, String), String> {
        if stop() {
            return Err("Cancelled.".into());
        }
        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(self.extension())) || !path.is_file() {
            return Err(format!("Choose one regular .{} file.", self.extension()));
        }
        let limit = match self {
            Self::Subtitles => MAX_SRT_BYTES,
            Self::Audio => 16 * 1024 * 1024,
        };
        let mut file = std::fs::File::open(path).map_err(|_| "Cannot open cue source.")?.take(limit as u64 + 1);
        let mut bytes = Vec::new();
        let mut block = [0; 16384];
        let mut hash = Sha256::new();
        loop {
            if stop() {
                return Err("Cancelled.".into());
            }
            let n = file.read(&mut block).map_err(|_| "Cannot read cue source.")?;
            if n == 0 {
                break;
            }
            if bytes.len() + n > limit {
                return Err(format!("Choose a source within {limit} bytes."));
            }
            hash.update(&block[..n]);
            bytes.extend_from_slice(&block[..n]);
        }
        Ok((bytes, format!("{:x}", hash.finalize())))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Source {
    kind: CueKind,
    path: PathBuf,
    digest: String,
}

impl Source {
    pub(super) fn checked_bytes(&self, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
        let (bytes, digest) = self.kind.read(&self.path, stop)?;
        if digest != self.digest {
            return Err("Cue source changed. Review again.".into());
        }
        Ok(bytes)
    }
}

/// Only a successful worker can pair a preview with its freshly verified source.
pub struct VerifiedCue {
    source: Source,
    preview: super::Preview,
}

impl Scene {
    pub fn is_beats(&self) -> bool {
        matches!(self.offer.tool.command, Command::Beats(_))
    }
}

impl Session {
    pub fn choose_scene_cue(&self, mut scene: Scene, path: PathBuf, wake: impl FnOnce() + Send + 'static) -> Result<PreviewTask<Scene>, String> {
        self.check_scene(&scene, None)?;
        if self.command_gate.is_some() {
            return Err("Choose the cue source on the desktop.".into());
        }
        let kind = scene.needs_cue().ok_or("Review a fresh cue tool.")?;
        PreviewTask::start_interruptible(
            move |stop| {
                let (bytes, digest) = kind.read(&path, &|| stop.load(Ordering::Acquire))?;
                scene.description.push_str(&format!("\n{} · {} bytes · SHA-256 {digest}", path.display(), bytes.len()));
                scene.cue = Some(Source { kind, path, digest });
                Ok(scene)
            },
            wake,
        )
    }

    pub fn verify_scene_cue(
        &self,
        p: &super::Permission,
        preview: super::Preview,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<PreviewTask<VerifiedCue>, String> {
        if self.command_gate.is_some() {
            return Err("Apply from the desktop dialog.".into());
        }
        self.check_scene(&p.scene, Some(p))?;
        let source = p.scene.cue.clone().ok_or("Choose a cue source first.")?;
        PreviewTask::start_interruptible(
            move |stop| {
                source.checked_bytes(&|| stop.load(Ordering::Acquire) || preview.ticket.is_cancelled())?;
                Ok(VerifiedCue { source, preview })
            },
            wake,
        )
    }

    pub fn apply_verified_cue(&mut self, p: super::Permission, verified: VerifiedCue) -> Result<(), String> {
        if p.scene.cue.as_ref() != Some(&verified.source) {
            return Err("Cue source changed. Review again.".into());
        }
        self.commit_scene(p, verified.preview)
    }
}

pub(super) fn describe(t: &LayerTarget, command: &Command) -> Result<String, String> {
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    if t.time < Tick::ZERO || t.time >= comp.duration {
        return Err("Place the playhead inside the composition.".into());
    }
    let action = match command {
        Command::Captions { max_lines, offset_ms } => {
            format!("UTF-8 SRT up to 2 MiB · at most {max_lines} cues · offset {offset_ms:+} ms. Add one editable text layer per cue above existing layers.")
        }
        Command::Beats(b) => format!(
            "Mono or stereo PCM16 WAV up to 16 MiB · 8–192 kHz · stereo averaged. Search {}–{} BPM at threshold {} with {} ms minimum spacing. Add up to 512 beat markers across the file, including silence. No audio layer is added.",
            b.min_bpm, b.max_bpm, b.onset.threshold, b.onset.spacing_ms
        ),
        Command::Markers(m) => format!(
            "Mono or stereo PCM16 WAV up to 16 MiB · 8–192 kHz · stereo averaged. Add up to 512 composition markers at threshold {} with {} ms minimum spacing. No audio layer is added.",
            m.threshold, m.spacing_ms
        ),
        _ => return Err("Choose a cue tool.".into()),
    };
    let name = &t.project.item(t.comp).ok_or("Missing composition.")?.name;
    Ok(format!("{name} (#{}), file zero at playhead {:.6} s. No trims or retiming.\n{action}", t.comp.0, t.time.seconds()))
}

fn failure(error: CueError) -> String {
    match error {
        CueError::Capacity => "Cue source exceeds the SDK limits.",
        CueError::Encoding => "Choose UTF-8 subtitles.",
        CueError::Number => "Use increasing positive cue numbers.",
        CueError::Timing => "Check SRT times and durations.",
        CueError::Overlap => "Subtitle intervals must be ordered and separate.",
        CueError::Text => "Use one or two literal lines of at most 256 bytes each.",
        CueError::Controls => "Check the threshold and spacing.",
        CueError::Pcm => "Invalid audio samples.",
        CueError::Cancelled => "Cancelled.",
    }
    .into()
}

fn at(origin: Tick, units: i64, rate: i64) -> Result<Tick, String> {
    let time = origin.0.checked_add(Tick::from_units(units, rate).0).ok_or("Cue time overflow.")?;
    if time < 0 || time > Tick::MAX.0 {
        return Err("Cue outside composition.".into());
    }
    Ok(Tick(time))
}

fn sample(time: Tick, detail: String) -> Frame {
    Frame { seconds: time.seconds(), detail, particles: vec![], lines: vec![] }
}

pub(super) fn stage(scene: &Scene, source: &Source, options: &BeatOptions, stop: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    let bytes = source.checked_bytes(stop)?;
    let t = &scene.target;
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let mut project = (*t.project).clone();
    let mut frames = Vec::new();
    let summary = match (&scene.offer.tool.command, source.kind) {
        (Command::Captions { max_lines, offset_ms }, CueKind::Subtitles) => {
            let cues = Captions::parse_srt(&bytes).map_err(failure)?;
            if cues.entries().len() > usize::from(*max_lines) {
                return Err(format!("This package allows {max_lines} caption entries."));
            }
            for (index, cue) in cues.entries().iter().enumerate() {
                if stop() {
                    return Err("Cancelled.".into());
                }
                let map = |ms: u32| at(t.time, i64::from(ms) + i64::from(*offset_ms), 1000);
                let start = map(cue.start_ms())?;
                let end = map(cue.end_ms())?;
                if end <= start
                    || end > comp.duration
                    || comp.frame_rate.tick_of(comp.frame_rate.frame_at(start)) < start
                        && comp.frame_rate.tick_of(comp.frame_rate.frame_at(start).saturating_add(1)) >= end
                {
                    return Err(format!("Caption {} must include a visible frame and fit in the composition.", index + 1));
                }
                let name = project.comp(t.comp).ok_or("Missing composition.")?.unique_layer_name(&format!("Caption {}", index + 1));
                let mut layer = build::layer(&mut project, comp, &name, LayerSource::Text, (comp.width, comp.height), None);
                if comp.renderer == effectcraft_project::Renderer::Advanced3D {
                    crate::cmd::model3d::add_geometry_options(&mut project.next_id, &mut layer);
                }
                layer.in_point = start;
                layer.start_time = start;
                layer.out_point = end;
                layer.name_follows_text = Some(false);
                let h = f64::from(comp.height);
                let doc = TextDoc { text: cue.text().into(), size: (h / 20.).max(1.), justify: Justify::Center, ..Default::default() };
                layer.props.prop_mut("text/sourceText").ok_or("Missing Source Text.")?.value = Value::Text(Box::new(doc));
                layer.props.prop_mut("transform/position").ok_or("Missing Position.")?.value = Value::Vec3([f64::from(comp.width) * 0.5, h * 0.82, 0.]);
                project.comp_mut(t.comp).ok_or("Missing composition.")?.layers.insert(index, layer);
                frames.push(sample(start, format!("to {:.6} s · {name}\n{}", end.seconds(), cue.text())));
            }
            format!("{} timed text layers · centered at 82% height · check long lines after applying", frames.len())
        }
        (Command::Beats(controls), CueKind::Audio) => {
            let (grid, summary) = beats::review(&bytes, *controls, options, stop)?;
            add_markers(t, &mut project, &mut frames, grid.samples(), grid.sample_rate(), "Beat", stop)?;
            summary
        }
        (Command::Markers(controls), CueKind::Audio) => {
            let markers = wave::detect(&bytes, *controls, stop)?;
            if markers.samples().is_empty() {
                return Err("No transients detected. No markers to add.".into());
            }
            if markers.samples().len() > 512 {
                return Err("Choose audio with at most 512 detected transients.".into());
            }
            add_markers(t, &mut project, &mut frames, markers.samples(), markers.sample_rate(), "Transient", stop)?;
            format!("{} composition markers · {} Hz · sample timing", frames.len(), markers.sample_rate())
        }
        _ => return Err("Review the matching cue source.".into()),
    };
    if stop() {
        return Err("Cancelled.".into());
    }
    Ok((project, frames, summary))
}

fn add_markers(
    t: &LayerTarget,
    project: &mut Project,
    frames: &mut Vec<Frame>,
    samples: &[u64],
    rate: u32,
    label: &str,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    let comp = t.project.comp(t.comp).ok_or("Missing composition.")?;
    let dest = project.comp_mut(t.comp).ok_or("Missing composition.")?;
    let mut occupied = std::collections::BTreeSet::new();
    for m in &dest.markers {
        occupied.insert(comp.frame_rate.frame_at(m.time));
    }
    for (index, &offset) in samples.iter().enumerate() {
        if stop() {
            return Err("Cancelled.".into());
        }
        let time = at(t.time, i64::try_from(offset).map_err(|_| "Sample overflow.")?, i64::from(rate))?;
        if time >= comp.duration || !occupied.insert(comp.frame_rate.frame_at(time)) {
            return Err(format!("{label} {} lies outside the composition or shares a marker frame.", index + 1));
        }
        let comment = format!("{label} {}", index + 1);
        frames.push(sample(time, format!("{comment} · sample {offset}")));
        dest.markers.push(Marker { time, comment, ..Default::default() });
    }
    dest.markers.sort_by_key(|m| m.time);
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
